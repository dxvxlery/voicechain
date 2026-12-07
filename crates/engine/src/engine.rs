use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use voicechain_bridge::{ring, Consumer, Producer};

use crate::controls::Controls;
use crate::error::EngineError;
use crate::meters::MeterCells;
use crate::types::{AsioConfig, AsioInfo, DeviceRole, EngineConfig, EngineEvent, MetersSnapshot, Processor, ShareMode};
use crate::win::asio::{self, AsioCmd, AsioSetup, AsioWiring};
use crate::win::capture::{self, CaptureSetup};
use crate::win::pipeline::Outputs;
use crate::win::render::{self, RenderSetup};
use crate::win::notify::{self, Watched};
use crate::win::{os_err, Event};

#[derive(Default)]
pub(crate) struct Shared {
    pub meters: MeterCells,
    /// Уже сообщили о пропаже/отказе: вход, наушники, кабель. Второй раз не шлём.
    lost: [AtomicBool; 3],
}

impl Shared {
    fn first_report(&self, role: DeviceRole) -> bool {
        let i = match role {
            DeviceRole::Input => 0,
            DeviceRole::Monitor => 1,
            DeviceRole::Cable => 2,
        };
        !self.lost[i].swap(true, Relaxed)
    }

    /// Устройство пропало. Кабель не обязателен: о нём только предупреждение, остальное работает.
    pub fn report_lost(&self, role: DeviceRole, name: &str, tx: &Sender<EngineEvent>) {
        match role {
            DeviceRole::Cable => self.report(role, EngineError::Disconnected(name.to_string()), tx),
            _ => {
                if self.first_report(role) {
                    let _ = tx.send(EngineEvent::DeviceLost(role));
                }
            }
        }
    }

    /// Поток устройства остановился с ошибкой. Для кабеля это предупреждение (один раз), для
    /// входа и наушников — ошибка движка, после которой приложение его перезапускает.
    pub fn report(&self, role: DeviceRole, e: EngineError, tx: &Sender<EngineEvent>) {
        match role {
            DeviceRole::Cable => {
                if self.first_report(role) {
                    let _ = tx.send(EngineEvent::Warning(e));
                }
            }
            _ => {
                let _ = tx.send(EngineEvent::Error(e));
            }
        }
    }
}

pub(crate) struct StreamInfo {
    pub id: String,
    pub name: String,
    pub rate: u32,
    pub period: u32,
    /// Device-side delay in frames at `rate`: the queued endpoint buffer for render (plus the
    /// cable limiter's lookahead), one period for capture.
    pub latency: u32,
    /// Ring fill the render side keeps, in input frames (0 for capture).
    pub target_fill: usize,
}

pub struct Engine {
    shared: Arc<Shared>,
    stop: Arc<Event>,
    threads: Vec<JoinHandle<()>>,
    events: Receiver<EngineEvent>,
    taps: Option<(Consumer, Consumer)>,
    asio: Option<(AsioInfo, Arc<AsioCmd>)>,
}

pub(crate) fn panic_text(p: &(dyn Any + Send)) -> &str {
    p.downcast_ref::<&str>()
        .copied()
        .or_else(|| p.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("неизвестная ошибка")
}

/// Запускает поток движка. Паника в нём не роняет приложение: она уходит событием `on_panic`
/// (ошибка — приложение перезапустит движок, предупреждение — для необязательного кабеля).
fn spawn(
    name: &'static str,
    events: &Sender<EngineEvent>,
    on_panic: fn(EngineError) -> EngineEvent,
    f: impl FnOnce() + Send + 'static,
) -> Result<JoinHandle<()>, EngineError> {
    let tx = events.clone();
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            if let Err(p) = catch_unwind(AssertUnwindSafe(f)) {
                let _ = tx.send(on_panic(EngineError::Internal(format!("{name}: {}", panic_text(&*p)))));
            }
        })
        .map_err(|_| EngineError::Os { context: "spawn thread", code: -1 })
}

fn dead_thread(context: &'static str) -> EngineError {
    EngineError::Os { context, code: -1 }
}

pub(crate) fn ms(frames: f32, rate: u32) -> f32 {
    frames * 1000.0 / rate.max(1) as f32
}

impl Engine {
    pub fn start(
        cfg: EngineConfig,
        processor: Box<dyn Processor>,
        controls: Arc<Controls>,
    ) -> Result<Engine, EngineError> {
        let stop = Arc::new(Event::new(true).map_err(os_err("CreateEventW(stop)"))?);
        let (ev_tx, ev_rx) = mpsc::channel();
        let mut engine = Engine {
            shared: Arc::new(Shared::default()),
            stop,
            threads: Vec::new(),
            events: ev_rx,
            taps: None,
            asio: None,
        };
        match cfg.asio.clone() {
            Some(a) => engine.start_asio(&cfg, a, processor, controls, ev_tx)?,
            None => engine.start_wasapi(&cfg, processor, controls, ev_tx)?,
        }
        Ok(engine)
    }

    fn start_wasapi(
        &mut self,
        cfg: &EngineConfig,
        processor: Box<dyn Processor>,
        controls: Arc<Controls>,
        ev_tx: Sender<EngineEvent>,
    ) -> Result<(), EngineError> {
        let (cap_init_tx, cap_init_rx) = mpsc::sync_channel(1);
        let (wire_tx, wire_rx) = mpsc::sync_channel::<Option<Outputs>>(1);
        let cap_setup = CaptureSetup {
            device_id: cfg.input_id.clone(),
            channel: cfg.input_channel,
            mode: cfg.mode,
            buffer_frames: cfg.buffer_frames,
            processor,
            controls: controls.clone(),
            shared: self.shared.clone(),
            events: ev_tx.clone(),
            stop: self.stop.clone(),
            init: cap_init_tx,
            wiring: wire_rx,
        };
        self.threads.push(spawn("vc-capture", &ev_tx, EngineEvent::Error, move || capture::run(cap_setup))?);

        let cap = match cap_init_rx.recv() {
            Ok(Ok(info)) => info,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err(dead_thread("capture thread")),
        };
        let rate = cap.rate;

        // Любая ошибка дальше должна отпустить поток захвата, который ждёт проводку.
        let fail = |e: EngineError| {
            let _ = wire_tx.send(None);
            e
        };

        let (mon_p, mon_c) = ring(ring_capacity(rate));
        let (mon_init_tx, mon_init_rx) = mpsc::sync_channel(1);
        let mon_setup = RenderSetup {
            role: DeviceRole::Monitor,
            device_id: cfg.monitor_id.clone(),
            mode: cfg.mode,
            buffer_frames: cfg.buffer_frames,
            in_rate: rate,
            in_period: cap.period,
            consumer: mon_c,
            controls: controls.clone(),
            shared: self.shared.clone(),
            events: ev_tx.clone(),
            stop: self.stop.clone(),
            init: mon_init_tx,
        };
        self.threads.push(spawn("vc-monitor", &ev_tx, EngineEvent::Error, move || render::run(mon_setup)).map_err(fail)?);
        let mon = match mon_init_rx.recv() {
            Ok(Ok(info)) => info,
            Ok(Err(e)) => return Err(fail(e)),
            Err(_) => return Err(fail(dead_thread("monitor thread"))),
        };

        let (cable, cable_info) = self.spawn_cable(cfg.cable_id.clone(), rate, cap.period, cfg.buffer_frames, &controls, &ev_tx);
        let (tap_raw, tap_processed) = self.make_taps(rate);

        let m = &self.shared.meters;
        m.set_format(rate, cap.period);
        m.set_lat_in(ms(cap.latency as f32, rate));
        m.set_lat_out(ms(mon.latency as f32, mon.rate) + ms(mon.target_fill as f32, rate));

        let wiring = Outputs { monitor: Some(mon_p), cable, tap_raw, tap_processed };
        if wire_tx.send(Some(wiring)).is_err() {
            return Err(dead_thread("capture thread"));
        }

        let mut watched = vec![Watched::new(DeviceRole::Input, cap), Watched::new(DeviceRole::Monitor, mon)];
        if let Some(c) = cable_info {
            watched.push(Watched::new(DeviceRole::Cable, c));
        }
        // Выбрано «по умолчанию» — идём за устройством Windows по умолчанию, когда его меняют.
        let follow = [(DeviceRole::Input, &cfg.input_id), (DeviceRole::Monitor, &cfg.monitor_id)]
            .into_iter()
            .filter(|(_, id)| id.is_none())
            .map(|(r, _)| r)
            .collect();
        self.spawn_notify(watched, follow, &ev_tx);
        Ok(())
    }

    fn start_asio(
        &mut self,
        cfg: &EngineConfig,
        a: AsioConfig,
        processor: Box<dyn Processor>,
        controls: Arc<Controls>,
        ev_tx: Sender<EngineEvent>,
    ) -> Result<(), EngineError> {
        let cmd = Arc::new(AsioCmd::new(self.shared.clone())?);
        let (init_tx, init_rx) = mpsc::sync_channel(1);
        let (wire_tx, wire_rx) = mpsc::sync_channel::<Option<AsioWiring>>(1);
        let setup = AsioSetup {
            cfg: a,
            buffer_frames: cfg.buffer_frames,
            processor,
            controls: controls.clone(),
            shared: self.shared.clone(),
            events: ev_tx.clone(),
            stop: self.stop.clone(),
            cmd: cmd.clone(),
            init: init_tx,
            wiring: wire_rx,
        };
        self.threads.push(spawn("vc-asio", &ev_tx, EngineEvent::Error, move || asio::run(setup))?);

        let started = match init_rx.recv() {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err(dead_thread("asio thread")),
        };
        let rate = started.rate;

        let (cable, cable_info) = self.spawn_cable(cfg.cable_id.clone(), rate, started.period, cfg.buffer_frames, &controls, &ev_tx);
        let (tap_raw, tap_processed) = self.make_taps(rate);

        let m = &self.shared.meters;
        m.set_format(rate, started.period);
        m.set_lat_in(ms(started.lat_in as f32, rate));
        m.set_lat_out(ms(started.lat_out as f32, rate));

        if wire_tx.send(Some(AsioWiring { cable, tap_raw, tap_processed })).is_err() {
            return Err(dead_thread("asio thread"));
        }

        if let Some(c) = cable_info {
            self.spawn_notify(vec![Watched::new(DeviceRole::Cable, c)], Vec::new(), &ev_tx);
        }
        self.asio = Some((started.info, cmd));
        Ok(())
    }

    /// Кабель не обязателен: при ошибке звук в наушники идёт дальше, а ошибка уходит предупреждением.
    fn spawn_cable(
        &mut self,
        cable_id: Option<String>,
        rate: u32,
        period: u32,
        buffer_frames: u32,
        controls: &Arc<Controls>,
        ev_tx: &Sender<EngineEvent>,
    ) -> (Option<Producer>, Option<StreamInfo>) {
        let Some(id) = cable_id else { return (None, None) };
        let (p, c) = ring(ring_capacity(rate));
        let (init_tx, init_rx) = mpsc::sync_channel(1);
        let setup = RenderSetup {
            role: DeviceRole::Cable,
            device_id: Some(id),
            mode: ShareMode::Shared,
            buffer_frames,
            in_rate: rate,
            in_period: period,
            consumer: c,
            controls: controls.clone(),
            shared: self.shared.clone(),
            events: ev_tx.clone(),
            stop: self.stop.clone(),
            init: init_tx,
        };
        match spawn("vc-cable", ev_tx, EngineEvent::Warning, move || render::run(setup)) {
            Ok(h) => {
                self.threads.push(h);
                match init_rx.recv() {
                    Ok(Ok(info)) => {
                        // Starting value; the cable thread keeps it current as its target adapts.
                        self.shared.meters.set_lat_cable(ms(info.latency as f32, info.rate) + ms(info.target_fill as f32, rate));
                        (Some(p), Some(info))
                    }
                    Ok(Err(e)) => {
                        let _ = ev_tx.send(EngineEvent::Warning(e));
                        (None, None)
                    }
                    Err(_) => (None, None),
                }
            }
            Err(e) => {
                let _ = ev_tx.send(EngineEvent::Warning(e));
                (None, None)
            }
        }
    }

    fn make_taps(&mut self, rate: u32) -> (Producer, Producer) {
        let (raw_p, raw_c) = ring(rate as usize);
        let (proc_p, proc_c) = ring(rate as usize);
        self.taps = Some((raw_c, proc_c));
        (raw_p, proc_p)
    }

    fn spawn_notify(&mut self, watched: Vec<Watched>, follow: Vec<DeviceRole>, ev_tx: &Sender<EngineEvent>) {
        let (sh, tx, st) = (self.shared.clone(), ev_tx.clone(), self.stop.clone());
        if let Ok(h) = spawn("vc-devices", ev_tx, EngineEvent::Error, move || notify::run(watched, follow, tx, sh, st)) {
            self.threads.push(h);
        }
    }

    pub fn meters(&self) -> MetersSnapshot {
        self.shared.meters.snapshot()
    }

    pub fn events(&self) -> &Receiver<EngineEvent> {
        &self.events
    }

    pub fn take_taps(&mut self) -> Option<(Consumer, Consumer)> {
        self.taps.take()
    }

    pub fn asio_info(&self) -> Option<AsioInfo> {
        self.asio.as_ref().map(|(i, _)| i.clone())
    }

    /// Открывает панель настроек драйвера ASIO (буфер, частота). Возвращает false, если движок не на ASIO.
    pub fn open_asio_panel(&self) -> bool {
        match &self.asio {
            Some((_, cmd)) => {
                cmd.open_panel();
                true
            }
            None => false,
        }
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.set();
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

fn ring_capacity(rate: u32) -> usize {
    (rate as usize).max(16_384)
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}
