//! The meters thread: reads the engine every 33 ms, restarts it when it is gone, and keeps
//! `LiveData` for the window. The spectrum analysis runs only while the window is open.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use voicechain_analysis::{LiveResonances, LoudnessMeter, SpectrumAnalyzer};
use voicechain_bridge::Consumer;
use voicechain_chainstate::schema::{SPECTRUM_BINS as BINS, SPECTRUM_F_MAX as F_MAX, SPECTRUM_F_MIN as F_MIN};
use voicechain_dsp::{MB_MAX_BANDS, RES_BANDS, STAGES};
use voicechain_engine::{EngineEvent, MetersSnapshot};

use super::audio::role_name;
use super::{lk, Core, Event};

const FRAME: Duration = Duration::from_millis(33);
const FFT_SIZE: usize = 4096;
const LIVE_RES_WINDOW_S: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct LiveRes {
    pub f: f32,
    pub prom: f32,
    pub persist: f32,
}

/// What the window draws: the last engine snapshot and the analysis of the last frame.
#[derive(Clone, Debug)]
pub struct LiveData {
    /// Increments with every frame from a running engine.
    pub seq: u64,
    pub m: MetersSnapshot,
    pub gr: [f32; STAGES],
    pub mb_gr: [f32; MB_MAX_BANDS],
    pub res_gr: [f32; RES_BANDS],
    pub before: Vec<f32>,
    pub after: Vec<f32>,
    pub heat: Vec<f32>,
    pub live_res: Vec<LiveRes>,
    pub lufs: f32,
}

impl Default for LiveData {
    fn default() -> Self {
        Self {
            seq: 0,
            m: MetersSnapshot::default(),
            gr: [0.0; STAGES],
            mb_gr: [0.0; MB_MAX_BANDS],
            res_gr: [0.0; RES_BANDS],
            before: Vec::new(),
            after: Vec::new(),
            heat: Vec::new(),
            live_res: Vec::new(),
            lufs: -70.0,
        }
    }
}

struct Analysis {
    sample_rate: u32,
    before: SpectrumAnalyzer,
    after: SpectrumAnalyzer,
    loudness: LoudnessMeter,
    live: LiveResonances,
}

impl Analysis {
    fn new(sample_rate: u32) -> Self {
        let before = SpectrumAnalyzer::new(sample_rate, FFT_SIZE, BINS, F_MIN, F_MAX);
        let live = LiveResonances::new(before.bin_freqs(), 1.0 / FRAME.as_secs_f32(), LIVE_RES_WINDOW_S);
        Self {
            sample_rate,
            live,
            before,
            after: SpectrumAnalyzer::new(sample_rate, FFT_SIZE, BINS, F_MIN, F_MAX),
            loudness: LoudnessMeter::new(sample_rate),
        }
    }
}

pub fn spawn(core: Arc<Core>) {
    let started = std::thread::Builder::new().name("vc-meters".into()).spawn(move || run(&core));
    if let Err(e) = started {
        super::settings::log(&format!("meters thread: {e}"));
    }
}

fn drain(src: &mut Consumer, buf: &mut [f32], mut sink: impl FnMut(&[f32])) {
    loop {
        let n = src.pop(buf);
        if n == 0 {
            break;
        }
        sink(&buf[..n]);
    }
}

fn run(core: &Core) {
    let mut buf = vec![0.0f32; 4096];
    let mut taps: Option<(Consumer, Consumer)> = None;
    let mut analysis: Option<Analysis> = None;
    let mut seq = 0u64;
    loop {
        let t0 = Instant::now();
        if let Some(t) = core.audio.take_taps() {
            taps = Some(t);
        }

        let snapshot = match core.audio.poll() {
            Some((m, events)) => {
                handle_events(core, events);
                core.audio.is_running().then_some(m)
            }
            None => None,
        };
        if snapshot.is_none() {
            taps = None;
            if core.audio.should_retry() {
                let s = core.settings.get();
                let _ = core.audio.start(&core.events, &s);
            }
        }

        let visible = core.visible.load(Ordering::Relaxed);
        if !visible && analysis.is_some() {
            // The window is closed: give the analysis memory back.
            analysis = None;
        }
        if let (Some(m), Some((raw, processed))) = (snapshot.as_ref(), taps.as_mut()) {
            if visible && analysis.as_ref().is_none_or(|a| a.sample_rate != m.sample_rate) && m.sample_rate > 0 {
                analysis = Some(Analysis::new(m.sample_rate));
            }
            let mut profiler = lk(&core.audio.profiler);
            match analysis.as_mut() {
                Some(a) => {
                    drain(raw, &mut buf, |x| {
                        a.before.push(x);
                        if let Some(p) = profiler.as_mut() {
                            p.push(x);
                        }
                    });
                    a.live.update(a.before.bins_db());
                    drain(processed, &mut buf, |x| {
                        a.after.push(x);
                        a.loudness.push(x);
                    });
                }
                None => {
                    drain(raw, &mut buf, |x| {
                        if let Some(p) = profiler.as_mut() {
                            p.push(x);
                        }
                    });
                    drain(processed, &mut buf, |_| {});
                }
            }
        }

        if visible && let Some(m) = snapshot {
            seq += 1;
            let (gr, mb_gr, res_gr) = core.audio.reductions();
            let mut live = lk(&core.live);
            live.seq = seq;
            live.m = m;
            live.gr = gr;
            live.mb_gr = mb_gr;
            live.res_gr = res_gr;
            match analysis.as_mut() {
                Some(a) => {
                    live.before.clear();
                    live.before.extend_from_slice(a.before.bins_db());
                    live.after.clear();
                    live.after.extend_from_slice(a.after.bins_db());
                    live.heat.clear();
                    live.heat.extend_from_slice(a.live.heat());
                    live.live_res = a
                        .live
                        .peaks(RES_BANDS)
                        .into_iter()
                        .map(|p| LiveRes { f: p.freq_hz, prom: p.prominence_db, persist: p.persistence })
                        .collect();
                    let l = a.loudness.momentary_lufs();
                    live.lufs = if l.is_finite() { l } else { -70.0 };
                }
                None => {
                    live.before.clear();
                    live.after.clear();
                    live.heat.clear();
                    live.live_res.clear();
                    live.lufs = -70.0;
                }
            }
        }

        if let Some(rest) = FRAME.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

fn handle_events(core: &Core, events: Vec<EngineEvent>) {
    for ev in events {
        match ev {
            EngineEvent::DevicesChanged => core.events.push(Event::Devices),
            EngineEvent::DeviceLost(role) => {
                core.audio.fail(&core.events, format!("{} отключён — жду, когда он вернётся", role_name(&role)));
                core.events.push(Event::Devices);
            }
            EngineEvent::Error(e) => core.audio.fail(&core.events, e.to_string()),
            EngineEvent::Warning(e) => {
                core.events.push(Event::Warning(format!("Виртуальный кабель не работает, звук в наушники идёт дальше. {e}")))
            }
            EngineEvent::Reset => {
                let s = core.settings.get();
                let _ = core.audio.start(&core.events, &s);
                core.events.push(Event::Devices);
            }
        }
    }
}
