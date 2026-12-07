pub(crate) mod driver;
mod sys;

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use voicechain_bridge::Producer;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT,
};

use self::driver::Driver;
use self::sys::*;
use super::pipeline::{FrontEnd, Outputs};
use super::{os_err, ComScope, Event};
use crate::asio_sample::{self, AsioSample};
use crate::controls::Controls;
use crate::convert::{db_to_lin, peak, soft_clip, GainRamp};
use crate::engine::{panic_text, Shared};
use crate::error::EngineError;
use crate::types::{AsioConfig, AsioInfo, EngineEvent, Processor};

/// Команды потоку драйвера: всё, что трогает драйвер, выполняется в его потоке.
pub(crate) struct AsioCmd {
    event: Event,
    panel: AtomicBool,
    reset: AtomicBool,
    /// Счётчик колбэков bufferSwitch: по нему поток драйвера замечает, что драйвер замолчал.
    callbacks: AtomicU32,
    /// Текст паники в колбэке; не null — обработка остановлена, колбэки выдают тишину.
    poisoned: AtomicPtr<String>,
    shared: Arc<Shared>,
}

impl AsioCmd {
    pub fn new(shared: Arc<Shared>) -> Result<Self, EngineError> {
        Ok(Self {
            event: Event::new(false).map_err(os_err("CreateEventW(asio)"))?,
            panel: AtomicBool::new(false),
            reset: AtomicBool::new(false),
            callbacks: AtomicU32::new(0),
            poisoned: AtomicPtr::new(null_mut()),
            shared,
        })
    }

    pub fn open_panel(&self) {
        self.panel.store(true, Release);
        self.event.set();
    }

    fn request_reset(&self) {
        self.reset.store(true, Release);
        self.event.set();
    }

    /// Вызывается из колбэка один раз, после паники: выделение памяти здесь уже не важно.
    fn poison(&self, msg: &str) {
        let b = Box::into_raw(Box::new(msg.to_string()));
        if self.poisoned.compare_exchange(null_mut(), b, AcqRel, Acquire).is_err() {
            drop(unsafe { Box::from_raw(b) });
        }
        self.event.set();
    }

    fn take_poison(&self) -> Option<String> {
        let p = self.poisoned.swap(null_mut(), AcqRel);
        (!p.is_null()).then(|| *unsafe { Box::from_raw(p) })
    }
}

impl Drop for AsioCmd {
    fn drop(&mut self) {
        drop(self.take_poison());
    }
}

pub(crate) struct AsioWiring {
    pub cable: Option<Producer>,
    pub tap_raw: Producer,
    pub tap_processed: Producer,
}

pub(crate) struct AsioStarted {
    pub rate: u32,
    pub period: u32,
    pub lat_in: u32,
    pub lat_out: u32,
    pub info: AsioInfo,
}

pub(crate) struct AsioSetup {
    pub cfg: AsioConfig,
    pub buffer_frames: u32,
    pub processor: Box<dyn Processor>,
    pub controls: Arc<Controls>,
    pub shared: Arc<Shared>,
    pub events: Sender<EngineEvent>,
    pub stop: Arc<Event>,
    pub cmd: Arc<AsioCmd>,
    pub init: SyncSender<Result<AsioStarted, EngineError>>,
    pub wiring: Receiver<Option<AsioWiring>>,
}

struct Port {
    bufs: [*mut u8; 2],
    kind: AsioSample,
}

/// Состояние колбэка. Колбэки ASIO не получают контекст, поэтому оно лежит в глобальном указателе;
/// драйвер в процессе может быть только один, а bufferSwitch вызывается последовательно.
struct Ctx {
    input: Port,
    outputs: Vec<Port>,
    frames: usize,
    front: FrontEnd,
    block: Vec<f32>,
    mon: Vec<f32>,
    mon_gain: GainRamp,
    controls: Arc<Controls>,
    shared: Arc<Shared>,
    driver: *mut IAsio,
    post_output: bool,
    period_s: f32,
    load: f32,
    cmd: Arc<AsioCmd>,
    /// Обработка упала с паникой: дальше только тишина до остановки.
    poisoned: bool,
}

static CTX: AtomicPtr<Ctx> = AtomicPtr::new(null_mut());
static CMD: AtomicPtr<AsioCmd> = AtomicPtr::new(null_mut());

static CALLBACKS: AsioCallbacks = AsioCallbacks {
    buffer_switch: on_buffer_switch,
    sample_rate_did_change: on_rate_change,
    asio_message: on_message,
    buffer_switch_time_info: on_buffer_switch_time,
};

impl Ctx {
    fn process(&mut self, index: usize) {
        let started = Instant::now();
        let n = self.frames;
        let block = &mut self.block[..n];
        let mon = &mut self.mon[..n];
        let src = unsafe { std::slice::from_raw_parts(self.input.bufs[index], n * self.input.kind.bytes()) };
        asio_sample::read(self.input.kind, src, block);

        self.front.process(block, Some(&mut *mon));

        let target = if self.controls.monitor_enabled() { db_to_lin(self.controls.monitor_gain_db()) } else { 0.0 };
        self.mon_gain.apply(target, mon);
        soft_clip(mon);
        self.shared.meters.monitor(peak(mon));
        for port in &self.outputs {
            let dst = unsafe { std::slice::from_raw_parts_mut(port.bufs[index], n * port.kind.bytes()) };
            asio_sample::write(port.kind, mon, dst);
        }
        if self.post_output {
            unsafe { ((*(*self.driver).vtbl).output_ready)(self.driver) };
        }

        let l = started.elapsed().as_secs_f32() / self.period_s;
        self.load += (l - self.load) * 0.05;
        self.shared.meters.set_load(self.load, l);
    }

    fn silence(&self, index: usize) {
        for port in &self.outputs {
            unsafe { std::ptr::write_bytes(port.bufs[index], 0, self.frames * port.kind.bytes()) };
        }
        if self.post_output {
            unsafe { ((*(*self.driver).vtbl).output_ready)(self.driver) };
        }
    }
}

unsafe extern "C" fn on_buffer_switch(index: i32, _direct: i32) {
    let Some(ctx) = (unsafe { CTX.load(Acquire).as_mut() }) else { return };
    // The driver owns this thread (and may switch threads), so check every time; it is one
    // register read once set.
    crate::fpu::denormals_off();
    let index = (index & 1) as usize;
    ctx.cmd.callbacks.fetch_add(1, Relaxed);
    if !ctx.poisoned {
        // Паника не должна вылететь через extern "C" (это abort всего процесса).
        match catch_unwind(AssertUnwindSafe(|| ctx.process(index))) {
            Ok(()) => return,
            Err(p) => {
                ctx.poisoned = true;
                ctx.cmd.poison(panic_text(&*p));
            }
        }
    }
    ctx.silence(index);
}

unsafe extern "C" fn on_buffer_switch_time(params: *mut c_void, index: i32, direct: i32) -> *mut c_void {
    on_buffer_switch(index, direct);
    params
}

unsafe extern "C" fn on_rate_change(_rate: f64) {
    if let Some(c) = CMD.load(Acquire).as_ref() {
        c.request_reset();
    }
}

unsafe extern "C" fn on_message(selector: i32, value: i32, _msg: *mut c_void, _opt: *mut f64) -> i32 {
    let cmd = CMD.load(Acquire).as_ref();
    match selector {
        K_SELECTOR_SUPPORTED => matches!(
            value,
            K_ENGINE_VERSION | K_RESET_REQUEST | K_BUFFER_SIZE_CHANGE | K_RESYNC_REQUEST | K_LATENCIES_CHANGED | K_OVERLOAD
        ) as i32,
        K_ENGINE_VERSION => 2,
        K_RESET_REQUEST | K_BUFFER_SIZE_CHANGE | K_LATENCIES_CHANGED => {
            if let Some(c) = cmd {
                c.request_reset();
            }
            1
        }
        K_RESYNC_REQUEST => 1,
        K_OVERLOAD => {
            if let Some(c) = cmd {
                c.shared.meters.add_xrun();
            }
            1
        }
        K_SUPPORTS_TIME_INFO => 0,
        _ => 0,
    }
}

struct Prepared {
    input: Port,
    outputs: Vec<Port>,
    rate: u32,
    frames: u32,
    lat_in: u32,
    lat_out: u32,
    info: AsioInfo,
}

fn sample_kind(driver: &Driver, t: i32, what: &str) -> Result<AsioSample, EngineError> {
    AsioSample::from_raw(t)
        .ok_or_else(|| EngineError::Asio(format!("«{}»: {what} в неподдерживаемом формате ({t})", driver.name)))
}

/// Всё до createBuffers включительно. При ошибке после createBuffers буферы освобождает вызывающий.
fn prepare(driver: &Driver, cfg: &AsioConfig, wanted: u32, created: &mut bool) -> Result<Prepared, EngineError> {
    driver.init()?;
    let (nin, nout) = driver.channels()?;
    if nin < 1 || nout < 1 {
        return Err(EngineError::Asio(format!("«{}» не видит входов или выходов — карта подключена?", driver.name)));
    }

    let mut rate = driver.sample_rate()?;
    if !(8_000.0..=384_000.0).contains(&rate) {
        driver.set_sample_rate(48_000.0);
        rate = driver.sample_rate()?;
    }
    if !(8_000.0..=384_000.0).contains(&rate) {
        return Err(EngineError::Asio(format!("«{}» сообщает странную частоту {rate}", driver.name)));
    }
    let rate = rate.round() as u32;

    let sizes = driver.buffer_sizes()?;
    let frames = asio_sample::pick_buffer(wanted, sizes.min, sizes.max, sizes.preferred, sizes.granularity);

    let names = |count: i32, input: bool| -> Vec<String> {
        (0..count)
            .map(|c| {
                driver
                    .channel_info(c, input)
                    .map(|i| i.name)
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("{} {}", if input { "Вход" } else { "Выход" }, c + 1))
            })
            .collect()
    };
    let inputs = names(nin, true);
    let outputs = names(nout, false);

    let in_ch = (cfg.input_channel as i32).min(nin - 1);
    let out_first = (cfg.output_channel as i32).min(nout - 1);
    let out_chs: Vec<i32> = if out_first + 1 < nout { vec![out_first, out_first + 1] } else { vec![out_first] };

    let in_type = driver.channel_info(in_ch, true).map(|i| i.sample_type).unwrap_or(-1);
    let in_kind = sample_kind(driver, in_type, "вход")?;
    let mut out_kinds = Vec::new();
    for &c in &out_chs {
        let t = driver.channel_info(c, false).map(|i| i.sample_type).unwrap_or(-1);
        out_kinds.push(sample_kind(driver, t, "выход")?);
    }

    let mut infos: Vec<AsioBufferInfo> = std::iter::once((true, in_ch))
        .chain(out_chs.iter().map(|&c| (false, c)))
        .map(|(is_input, ch)| AsioBufferInfo { is_input: is_input as i32, channel_num: ch, buffers: [null_mut(); 2] })
        .collect();
    driver.create_buffers(&mut infos, frames as i32, &CALLBACKS)?;
    *created = true;

    let port = |b: &AsioBufferInfo, kind| Port { bufs: [b.buffers[0] as *mut u8, b.buffers[1] as *mut u8], kind };
    if infos.iter().any(|b| b.buffers.iter().any(|p| p.is_null())) {
        return Err(EngineError::Asio(format!("«{}» не выдал буферы", driver.name)));
    }
    let input = port(&infos[0], in_kind);
    let outputs_ports = infos[1..].iter().zip(out_kinds).map(|(b, k)| port(b, k)).collect();

    let (lat_in, lat_out) = driver
        .latencies()
        .filter(|&(i, o)| i > 0 && o > 0)
        .map(|(i, o)| (i as u32, o as u32))
        .unwrap_or((frames, frames));

    Ok(Prepared {
        input,
        outputs: outputs_ports,
        rate,
        frames,
        lat_in,
        lat_out,
        info: AsioInfo {
            driver: driver.name.clone(),
            inputs,
            outputs,
            buffer_frames: frames,
            min_buffer: sizes.min.max(1) as u32,
            max_buffer: sizes.max.max(sizes.min).max(1) as u32,
            sample_rate: rate,
        },
    })
}

pub(crate) fn run(setup: AsioSetup) {
    let _com = ComScope::sta();
    let AsioSetup { cfg, buffer_frames, processor, controls, shared, events, stop, cmd, init, wiring } = setup;

    let driver = match Driver::load(&cfg.driver) {
        Ok(d) => d,
        Err(e) => {
            let _ = init.send(Err(e));
            return;
        }
    };
    let mut created = false;
    let prepared = match prepare(&driver, &cfg, buffer_frames, &mut created) {
        Ok(p) => p,
        Err(e) => {
            if created {
                driver.dispose_buffers();
            }
            let _ = init.send(Err(e));
            return;
        }
    };
    let post_output = driver.output_ready();

    let Prepared { input, outputs, rate, frames, lat_in, lat_out, info } = prepared;
    if init.send(Ok(AsioStarted { rate, period: frames, lat_in, lat_out, info })).is_err() {
        driver.dispose_buffers();
        return;
    }
    let Ok(Some(w)) = wiring.recv() else {
        driver.dispose_buffers();
        return;
    };

    let out = Outputs { monitor: None, cable: w.cable, tap_raw: w.tap_raw, tap_processed: w.tap_processed };
    let front = FrontEnd::new(processor, controls.clone(), shared.clone(), rate, out);
    let ctx = Box::into_raw(Box::new(Ctx {
        input,
        outputs,
        frames: frames as usize,
        front,
        block: vec![0.0; frames as usize],
        mon: vec![0.0; frames as usize],
        mon_gain: GainRamp::new(0.0),
        controls,
        shared,
        driver: driver.raw(),
        post_output,
        period_s: frames as f32 / rate as f32,
        load: 0.0,
        cmd: cmd.clone(),
        poisoned: false,
    }));
    CTX.store(ctx, Release);
    CMD.store(Arc::as_ptr(&cmd) as *mut AsioCmd, Release);

    if let Err(e) = driver.start() {
        let _ = events.send(EngineEvent::Error(e));
    } else {
        pump(&driver, &stop, &cmd, &events);
        driver.stop();
    }

    // stop() гарантирует, что колбэков больше не будет — теперь контекст можно освободить.
    CTX.store(null_mut(), Release);
    CMD.store(null_mut(), Release);
    driver.dispose_buffers();
    drop(unsafe { Box::from_raw(ctx) });
}

const PUMP_MS: u32 = 500;
const STALL: Duration = Duration::from_secs(2);

/// Ждёт остановки, выполняя команды и прокачивая оконные сообщения: драйверу в STA-потоке они бывают нужны.
/// Заодно следит, что драйвер жив: если колбэков нет ~2 с или обработка упала, сообщает об ошибке и выходит.
fn pump(driver: &Driver, stop: &Event, cmd: &AsioCmd, events: &Sender<EngineEvent>) {
    let handles = [stop.0, cmd.event.0];
    let mut reset_sent = false;
    let mut seen = cmd.callbacks.load(Relaxed);
    let mut alive_at = Instant::now();
    loop {
        let r = unsafe { MsgWaitForMultipleObjects(Some(&handles), false, PUMP_MS, QS_ALLINPUT) };
        match r.0 {
            0 => return,
            1 => {
                if let Some(msg) = cmd.take_poison() {
                    let e = EngineError::Internal(format!("ASIO «{}»: {msg}", driver.name));
                    let _ = events.send(EngineEvent::Error(e));
                    return;
                }
                if cmd.panel.swap(false, AcqRel) {
                    driver.control_panel();
                    // Панель модальная: пока она открыта, драйвер вправе молчать.
                    alive_at = Instant::now();
                }
                if cmd.reset.swap(false, AcqRel) && !reset_sent {
                    reset_sent = true;
                    let _ = events.send(EngineEvent::Reset);
                }
            }
            2 => unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            },
            0x102 => {}
            _ => {
                let _ = events.send(EngineEvent::Error(EngineError::Os { context: "MsgWaitForMultipleObjects", code: -1 }));
                return;
            }
        }

        let n = cmd.callbacks.load(Relaxed);
        if n != seen {
            seen = n;
            alive_at = Instant::now();
        } else if !reset_sent && alive_at.elapsed() >= STALL {
            // После запроса сброса драйвер может молчать законно: перезапуск уже идёт.
            let _ = events.send(EngineEvent::Error(EngineError::Stalled(driver.name.clone())));
            return;
        }
    }
}
