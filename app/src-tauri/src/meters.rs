use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use voicechain_analysis::{LiveResonances, LoudnessMeter, SpectrumAnalyzer};
use voicechain_bridge::Consumer;
use voicechain_dsp::{MB_MAX_BANDS, RES_BANDS, STAGES};
use voicechain_engine::{EngineEvent, MetersSnapshot};

use crate::audio::role_name;
use crate::{lk, AppState, MAIN};

const FRAME: Duration = Duration::from_millis(33);
const FFT_SIZE: usize = 4096;
use voicechain_chainstate::schema::{SPECTRUM_BINS as BINS, SPECTRUM_F_MAX as F_MAX, SPECTRUM_F_MIN as F_MIN};
const LIVE_RES_WINDOW_S: f32 = 4.0;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Payload<'a> {
    input_peak_db: f32,
    input_rms_db: f32,
    input_clip: bool,
    monitor_peak_db: f32,
    cable_peak_db: f32,
    xruns: u32,
    latency_in_ms: f32,
    latency_out_ms: f32,
    latency_process_ms: f32,
    cable_latency_ms: f32,
    sample_rate: u32,
    period_frames: u32,
    callback_load: f32,
    callback_load_peak: f32,
    gain_reduction: [f32; STAGES],
    mb_gain_reduction: [f32; MB_MAX_BANDS],
    res_gain_reduction: [f32; RES_BANDS],
    spectrum_before: &'a [f32],
    spectrum_after: &'a [f32],
    res_heat: &'a [f32],
    live_res: Vec<LiveRes>,
    lufs: f32,
}

#[derive(Serialize)]
struct LiveRes {
    f: f32,
    prom: f32,
    persist: f32,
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

pub fn spawn(app: AppHandle) {
    let started = std::thread::Builder::new().name("vc-meters".into()).spawn(move || run(app));
    if let Err(e) = started {
        eprintln!("meters thread: {e}");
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

fn run(app: AppHandle) {
    let mut buf = vec![0.0f32; 4096];
    let mut taps: Option<(Consumer, Consumer)> = None;
    let mut analysis: Option<Analysis> = None;
    loop {
        let t0 = Instant::now();
        let state = app.state::<AppState>();
        if let Some(t) = state.audio.take_taps() {
            taps = Some(t);
        }

        let snapshot = match state.audio.poll() {
            Some((m, events)) => {
                handle_events(&app, events);
                state.audio.is_running().then_some(m)
            }
            None => None,
        };
        if snapshot.is_none() {
            taps = None;
            if state.audio.should_retry() {
                let s = state.settings.get();
                let _ = state.audio.start(&app, &s);
            }
        }

        let visible = app.get_webview_window(MAIN).is_some();
        if let (Some(m), Some((raw, processed))) = (snapshot.as_ref(), taps.as_mut()) {
            if visible && analysis.as_ref().map_or(true, |a| a.sample_rate != m.sample_rate) && m.sample_rate > 0 {
                analysis = Some(Analysis::new(m.sample_rate));
            }
            let mut profiler = lk(&state.audio.profiler);
            let a = if visible { analysis.as_mut() } else { None };
            match a {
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

        if visible {
            if let Some(m) = snapshot {
                let gr = (state.audio.gain_reduction(), state.audio.mb_gain_reduction(), state.audio.res_gain_reduction());
                emit_meters(&app, &m, gr, analysis.as_mut());
            }
        }

        if let Some(rest) = FRAME.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

fn handle_events(app: &AppHandle, events: Vec<EngineEvent>) {
    let state = app.state::<AppState>();
    for ev in events {
        match ev {
            EngineEvent::DevicesChanged => {
                let _ = app.emit("devices", ());
            }
            EngineEvent::DeviceLost(role) => {
                state.audio.fail(app, format!("{} отключён — жду, когда он вернётся", role_name(&role)));
                let _ = app.emit("devices", ());
            }
            EngineEvent::Error(e) => state.audio.fail(app, e.to_string()),
            EngineEvent::Warning(e) => {
                let _ = app.emit("warning", format!("Виртуальный кабель не работает, звук в наушники идёт дальше. {e}"));
            }
            EngineEvent::Reset => {
                let s = state.settings.get();
                let _ = state.audio.start(app, &s);
                let _ = app.emit("devices", ());
            }
        }
    }
}

fn emit_meters(
    app: &AppHandle,
    m: &MetersSnapshot,
    (gr, mb_gr, res_gr): ([f32; STAGES], [f32; MB_MAX_BANDS], [f32; RES_BANDS]),
    analysis: Option<&mut Analysis>,
) {
    let (before, after, lufs, heat, live_res): (Vec<f32>, Vec<f32>, f32, Vec<f32>, Vec<LiveRes>) = match analysis {
        Some(a) => (
            a.before.bins_db().to_vec(),
            a.after.bins_db().to_vec(),
            a.loudness.momentary_lufs(),
            a.live.heat().to_vec(),
            a.live
                .peaks(RES_BANDS)
                .into_iter()
                .map(|p| LiveRes { f: p.freq_hz, prom: p.prominence_db, persist: p.persistence })
                .collect(),
        ),
        None => (Vec::new(), Vec::new(), f32::NEG_INFINITY, Vec::new(), Vec::new()),
    };
    let payload = Payload {
        input_peak_db: m.input_peak_db,
        input_rms_db: m.input_rms_db,
        input_clip: m.input_clip,
        monitor_peak_db: m.monitor_peak_db,
        cable_peak_db: m.cable_peak_db,
        xruns: m.xruns,
        latency_in_ms: m.latency_in_ms,
        latency_out_ms: m.latency_out_ms,
        latency_process_ms: m.latency_process_ms,
        cable_latency_ms: m.cable_latency_ms,
        sample_rate: m.sample_rate,
        period_frames: m.period_frames,
        callback_load: m.callback_load,
        callback_load_peak: m.callback_load_peak,
        gain_reduction: gr,
        mb_gain_reduction: mb_gr,
        res_gain_reduction: res_gr,
        spectrum_before: &before,
        spectrum_after: &after,
        res_heat: &heat,
        live_res,
        lufs: if lufs.is_finite() { lufs } else { -70.0 },
    };
    let _ = app.emit("meters", &payload);
}
