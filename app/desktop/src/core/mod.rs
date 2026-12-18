//! Everything below the window: settings, the audio engine, presets, meters and voice analysis.
//! The window, the tray and the hotkeys all go through `Core`; it never calls back into them,
//! it only queues `Event`s that the UI loop picks up.

pub mod audio;
pub mod dsp_proc;
pub mod live;
pub mod presets;
pub mod settings;
pub mod voice;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;
use voicechain_chainstate::ChainState;
use voicechain_engine::{find_virtual_cable, list_asio_drivers, list_inputs, list_outputs, AsioInfo, DeviceInfo};

use audio::{Audio, EngineStatus};
use live::LiveData;
use presets::{ImportReport, PresetInfo};
use settings::{Mode, Settings, SettingsStore};

pub fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What changed below the UI since it last looked.
#[derive(Clone, Debug)]
pub enum Event {
    Engine(EngineStatus),
    Devices,
    Warning(String),
    /// The chain was replaced from outside the window (tray preset, voice match).
    State,
    /// Bypass or cable mute changed (hotkey, tray).
    Controls,
    /// The list of chain presets changed.
    Presets,
}

#[derive(Default)]
pub struct Events(Mutex<Vec<Event>>);

impl Events {
    pub fn push(&self, e: Event) {
        lk(&self.0).push(e);
    }

    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *lk(&self.0))
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeviceList {
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
    pub cable: Option<DeviceInfo>,
    pub asio: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct AudioConfig {
    pub input_id: Option<String>,
    pub input_channel: Option<u16>,
    pub monitor_id: Option<String>,
    pub cable_id: Option<String>,
    pub mode: Mode,
    pub buffer_frames: u32,
    pub asio_driver: Option<String>,
    pub asio_input: u16,
    pub asio_output: u16,
}

impl AudioConfig {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            input_id: s.input_id.clone(),
            input_channel: s.input_channel,
            monitor_id: s.monitor_id.clone(),
            cable_id: s.cable_id.clone(),
            mode: s.mode,
            buffer_frames: s.buffer_frames,
            asio_driver: s.asio_driver.clone(),
            asio_input: s.asio_input,
            asio_output: s.asio_output,
        }
    }
}

/// Live levels and controls the engine takes without a restart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    InputGainDb(f32),
    MonitorEnabled(bool),
    MonitorRaw(bool),
    /// «Пока держишь — оригинал»: headphones only, nothing saved.
    MonitorAudition(bool),
    MonitorGainDb(f32),
    CableEnabled(bool),
    CableGainDb(f32),
    CableMuted(bool),
    Bypass(bool),
}

pub struct Core {
    pub settings: SettingsStore,
    pub audio: Audio,
    pub voices: voice::Voices,
    pub live: Mutex<LiveData>,
    /// The window is open: the meters thread runs the spectrum analysis only then.
    pub visible: AtomicBool,
    pub events: Events,
}

impl Core {
    pub fn start() -> Arc<Self> {
        let settings = SettingsStore::load();
        let initial = settings.get();
        let core = Arc::new(Self {
            audio: Audio::new(&initial),
            settings,
            voices: voice::Voices::default(),
            live: Mutex::new(LiveData::default()),
            visible: AtomicBool::new(false),
            events: Events::default(),
        });
        if let Err(e) = core.audio.start(&core.events, &initial) {
            settings::log(&format!("audio: {e}"));
        }
        live::spawn(Arc::clone(&core));
        core
    }

    pub fn shutdown(&self) {
        self.settings.flush();
        self.audio.stop();
    }

    pub fn chain(&self) -> ChainState {
        self.settings.get().chain
    }

    /// Edits the chain, saves it and sends it to the audio thread. `preset` names the preset the
    /// result is (None: the chain is now the user's own).
    pub fn edit_chain(
        &self,
        preset: Option<String>,
        f: impl FnOnce(&mut ChainState) -> Result<(), String>,
    ) -> Result<ChainState, String> {
        let chain = self.settings.update(|s| {
            let mut next = s.chain.clone();
            f(&mut next)?;
            s.chain = next.clone();
            s.chain_preset = preset;
            Ok::<_, String>(next)
        })?;
        self.audio.push_chain(&chain);
        Ok(chain)
    }

    pub fn set_param(&self, id: &str, key: &str, value: &Value) -> Result<ChainState, String> {
        self.edit_chain(None, |c| c.set_param(id, key, value))
    }

    /// Solo only changes what is heard: it is not saved and does not mark the preset as edited.
    pub fn set_solo(&self, id: &str, value: &Value) -> Result<(), String> {
        self.audio.set_solo(id, value)?;
        self.audio.push_chain(&self.chain());
        Ok(())
    }

    pub fn clear_solo(&self) {
        self.audio.clear_solo();
        self.audio.push_chain(&self.chain());
    }

    /// Replaces the whole chain at once (wizard, A/B, undo), validated like single edits.
    pub fn set_chain(&self, chain: ChainState, preset: Option<String>) -> Result<ChainState, String> {
        let (clean, rejected) = chain.sanitize();
        if !rejected.is_empty() {
            return Err(format!("Цепочка не прошла проверку: {}", rejected.join("; ")));
        }
        self.audio.clear_solo();
        self.edit_chain(preset, |c| {
            *c = clean;
            Ok(())
        })
    }

    pub fn load_preset(&self, scope: &str, name: &str) -> Result<ChainState, String> {
        if scope == "chain" {
            self.audio.clear_solo();
            return self.edit_chain(Some(name.to_string()), |c| presets::load("chain", name, c));
        }
        // A module preset edits the chain: it is no longer the named chain preset.
        self.edit_chain(None, |c| presets::load(scope, name, c))
    }

    pub fn save_preset(&self, scope: &str, name: &str) -> Result<Vec<PresetInfo>, String> {
        let chain = self.chain();
        let list = presets::save(scope, name, &chain)?;
        if scope == "chain" {
            self.settings.update(|s| s.chain_preset = Some(name.trim().to_string()));
            self.events.push(Event::Presets);
        }
        Ok(list)
    }

    pub fn export_presets(&self, current: Option<String>) -> Result<String, String> {
        let (stem, entries) = match current {
            Some(name) => {
                let entries = presets::export_chain(&name, &self.chain())?;
                (format!("VoiceChain — {}", entries[0].name), entries)
            }
            None => ("VoiceChain — мои пресеты".to_string(), presets::export_all()),
        };
        let path = presets::write_file(&stem, entries)?;
        presets::reveal(&path);
        Ok(path.display().to_string())
    }

    pub fn import_presets(&self, text: &str) -> Result<ImportReport, String> {
        let report = presets::import(text)?;
        if report.scopes.iter().any(|s| s == "chain") {
            self.events.push(Event::Presets);
        }
        Ok(report)
    }

    pub fn list_devices(&self) -> Result<DeviceList, String> {
        Ok(DeviceList {
            inputs: list_inputs().map_err(|e| e.to_string())?,
            outputs: list_outputs().map_err(|e| e.to_string())?,
            cable: find_virtual_cable(),
            asio: list_asio_drivers(),
        })
    }

    pub fn asio_info(&self) -> Option<AsioInfo> {
        self.audio.asio_info()
    }

    pub fn open_asio_panel(&self) -> Result<(), String> {
        if self.audio.open_asio_panel() {
            Ok(())
        } else {
            Err("Панель доступна, когда звук идёт через ASIO".into())
        }
    }

    pub fn set_audio(&self, cfg: AudioConfig) -> Result<(), String> {
        let s = self.settings.update(|s| {
            s.input_id = cfg.input_id;
            s.input_channel = cfg.input_channel;
            s.monitor_id = cfg.monitor_id;
            s.cable_id = cfg.cable_id;
            s.mode = cfg.mode;
            s.buffer_frames = cfg.buffer_frames.clamp(16, 2048);
            s.asio_driver = cfg.asio_driver;
            s.asio_input = cfg.asio_input;
            s.asio_output = cfg.asio_output;
            s.clone()
        });
        self.audio.start(&self.events, &s)
    }

    pub fn set_control(&self, c: Control) {
        let ctl = &self.audio.controls;
        match c {
            Control::InputGainDb(v) => {
                let v = v.clamp(-12.0, 24.0);
                ctl.set_input_gain_db(v);
                self.settings.update(|s| s.input_gain_db = v);
            }
            Control::MonitorEnabled(v) => {
                ctl.set_monitor_enabled(v);
                self.settings.update(|s| s.monitor_enabled = v);
            }
            Control::MonitorRaw(v) => {
                ctl.set_monitor_raw(v);
                self.settings.update(|s| s.monitor_raw = v);
            }
            Control::MonitorAudition(held) => {
                let saved = self.settings.get().monitor_raw;
                ctl.set_monitor_raw(saved != held);
            }
            Control::MonitorGainDb(v) => {
                let v = v.clamp(-60.0, 24.0);
                ctl.set_monitor_gain_db(v);
                self.settings.update(|s| s.monitor_gain_db = v);
            }
            Control::CableEnabled(v) => {
                ctl.set_cable_enabled(v);
                self.settings.update(|s| s.cable_enabled = v);
            }
            Control::CableGainDb(v) => {
                let v = v.clamp(-60.0, 12.0);
                ctl.set_cable_gain_db(v);
                self.settings.update(|s| s.cable_gain_db = v);
            }
            Control::CableMuted(v) => {
                ctl.set_cable_muted(v);
                self.events.push(Event::Controls);
            }
            Control::Bypass(v) => {
                ctl.set_bypass(v);
                self.events.push(Event::Controls);
            }
        }
    }

    pub fn bypass(&self) -> bool {
        self.audio.controls.bypass()
    }

    pub fn cable_muted(&self) -> bool {
        self.audio.controls.cable_muted()
    }

    pub fn finish_setup(&self) {
        self.settings.update(|s| s.setup_done = true);
    }

    pub fn set_rack(&self, removed: Vec<String>, all_off: Vec<String>) {
        self.settings.update(|s| {
            s.rack_removed = Some(removed);
            s.all_off = all_off;
        });
    }
}
