use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use voicechain_analysis::VoiceProfiler;
use voicechain_bridge::Consumer;
use serde_json::Value;
use voicechain_chainstate::{ChainState, Solo};
use voicechain_dsp::{Meters, STAGES};
use voicechain_engine::{
    find_virtual_cable, AsioConfig, AsioInfo, Controls, DeviceRole, Engine, EngineConfig, EngineEvent, MetersSnapshot,
    ShareMode,
};

use crate::dsp_proc::{DspProcessor, Inbox};
use crate::lk;
use crate::settings::{Mode, Settings};

const RETRY_AFTER: Duration = Duration::from_secs(3);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub running: bool,
    pub message: Option<String>,
}

pub struct Audio {
    engine: Mutex<Option<Engine>>,
    pub controls: Arc<Controls>,
    inbox: Inbox,
    dsp_meters: Mutex<Option<Arc<Meters>>>,
    taps: Mutex<Option<(Consumer, Consumer)>>,
    pub profiler: Mutex<Option<VoiceProfiler>>,
    /// Band solo of the EQ / multiband: heard, never saved.
    solo: Mutex<Solo>,
    last_status: Mutex<Option<EngineStatus>>,
    last_attempt: Mutex<Option<Instant>>,
}

pub fn role_name(r: &DeviceRole) -> &'static str {
    match r {
        DeviceRole::Input => "Микрофон",
        DeviceRole::Monitor => "Наушники",
        DeviceRole::Cable => "Виртуальный кабель",
    }
}

fn engine_config(s: &Settings) -> EngineConfig {
    let cable_id = s.cable_id.clone().or_else(|| find_virtual_cable().map(|d| d.id));
    let asio = match (s.mode, &s.asio_driver) {
        (Mode::Asio, Some(driver)) => Some(AsioConfig {
            driver: driver.clone(),
            input_channel: s.asio_input,
            output_channel: s.asio_output,
        }),
        _ => None,
    };
    EngineConfig {
        input_id: s.input_id.clone(),
        input_channel: s.input_channel,
        monitor_id: s.monitor_id.clone(),
        cable_id,
        mode: match s.mode {
            Mode::Exclusive => ShareMode::Exclusive,
            _ => ShareMode::Shared,
        },
        buffer_frames: s.buffer_frames,
        asio,
    }
}

impl Audio {
    pub fn new(s: &Settings) -> Self {
        let controls = Arc::new(Controls::new());
        controls.set_input_gain_db(s.input_gain_db);
        controls.set_monitor_enabled(s.monitor_enabled);
        controls.set_monitor_gain_db(s.monitor_gain_db);
        controls.set_monitor_raw(s.monitor_raw);
        controls.set_cable_enabled(s.cable_enabled);
        controls.set_cable_gain_db(s.cable_gain_db);
        Self {
            engine: Mutex::new(None),
            controls,
            inbox: Arc::new(Mutex::new(None)),
            dsp_meters: Mutex::new(None),
            taps: Mutex::new(None),
            profiler: Mutex::new(None),
            solo: Mutex::new(Solo::default()),
            last_status: Mutex::new(None),
            last_attempt: Mutex::new(None),
        }
    }

    pub fn start(&self, app: &AppHandle, s: &Settings) -> Result<(), String> {
        self.stop();
        *lk(&self.last_attempt) = Some(Instant::now());
        let processor = DspProcessor::new(s.chain.to_dsp(*lk(&self.solo)), Arc::clone(&self.inbox));
        let meters = processor.meters();
        match Engine::start(engine_config(s), Box::new(processor), Arc::clone(&self.controls)) {
            Ok(mut engine) => {
                *lk(&self.taps) = engine.take_taps();
                *lk(&self.dsp_meters) = Some(meters);
                *lk(&self.engine) = Some(engine);
                self.report(app, None);
                Ok(())
            }
            Err(e) => {
                let msg = e.to_string();
                self.report(app, Some(msg.clone()));
                Err(msg)
            }
        }
    }

    pub fn stop(&self) {
        let engine = lk(&self.engine).take();
        if let Some(e) = engine {
            e.stop();
        }
        *lk(&self.dsp_meters) = None;
        *lk(&self.taps) = None;
    }

    pub fn fail(&self, app: &AppHandle, message: String) {
        self.stop();
        self.report(app, Some(message));
    }

    /// Sends the chain to the audio thread, with the current solo.
    pub fn push_chain(&self, chain: &ChainState) {
        let p = chain.to_dsp(*lk(&self.solo));
        *lk(&self.inbox) = Some(p);
    }

    pub fn set_solo(&self, id: &str, v: &Value) -> Result<(), String> {
        lk(&self.solo).set(id, v)
    }

    pub fn clear_solo(&self) {
        *lk(&self.solo) = Solo::default();
    }

    pub fn is_running(&self) -> bool {
        lk(&self.engine).is_some()
    }

    pub fn should_retry(&self) -> bool {
        !self.is_running() && lk(&self.last_attempt).map_or(true, |t| t.elapsed() >= RETRY_AFTER)
    }

    pub fn poll(&self) -> Option<(MetersSnapshot, Vec<EngineEvent>)> {
        let guard = lk(&self.engine);
        let engine = guard.as_ref()?;
        let mut events = Vec::new();
        while let Ok(ev) = engine.events().try_recv() {
            events.push(ev);
        }
        Some((engine.meters(), events))
    }

    pub fn sample_rate(&self) -> Option<u32> {
        lk(&self.engine).as_ref().map(|e| e.meters().sample_rate).filter(|&sr| sr > 0)
    }

    pub fn take_taps(&self) -> Option<(Consumer, Consumer)> {
        lk(&self.taps).take()
    }

    pub fn mb_gain_reduction(&self) -> [f32; voicechain_dsp::MB_MAX_BANDS] {
        let mut out = [0.0; voicechain_dsp::MB_MAX_BANDS];
        if let Some(m) = lk(&self.dsp_meters).as_ref() {
            for (o, g) in out.iter_mut().zip(m.mb_gain_reduction_db.iter()) {
                *o = g.load();
            }
        }
        out
    }

    pub fn res_gain_reduction(&self) -> [f32; voicechain_dsp::RES_BANDS] {
        let mut out = [0.0; voicechain_dsp::RES_BANDS];
        if let Some(m) = lk(&self.dsp_meters).as_ref() {
            for (o, g) in out.iter_mut().zip(m.res_gain_reduction_db.iter()) {
                *o = g.load();
            }
        }
        out
    }

    pub fn asio_info(&self) -> Option<AsioInfo> {
        lk(&self.engine).as_ref().and_then(|e| e.asio_info())
    }

    pub fn open_asio_panel(&self) -> bool {
        lk(&self.engine).as_ref().is_some_and(|e| e.open_asio_panel())
    }

    pub fn gain_reduction(&self) -> [f32; STAGES] {
        let mut out = [0.0; STAGES];
        if let Some(m) = lk(&self.dsp_meters).as_ref() {
            for (o, g) in out.iter_mut().zip(m.gain_reduction_db.iter()) {
                *o = g.load();
            }
        }
        out
    }

    pub fn status(&self) -> EngineStatus {
        lk(&self.last_status).clone().unwrap_or(EngineStatus { running: false, message: None })
    }

    fn report(&self, app: &AppHandle, message: Option<String>) {
        let status = EngineStatus { running: message.is_none(), message };
        let mut last = lk(&self.last_status);
        let changed = last.as_ref().map_or(true, |l| l.running != status.running || l.message != status.message);
        if changed {
            let _ = app.emit("engine", &status);
            *last = Some(status);
        }
    }
}
