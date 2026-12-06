use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use voicechain_chainstate::presets::builtin_chain;
use voicechain_chainstate::ChainState;

use crate::lk;

const DEBOUNCE: Duration = Duration::from_millis(600);

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
        .join("VoiceChain")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Shared,
    Exclusive,
    Asio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hotkeys {
    pub mute_cable: String,
    pub bypass: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self { mute_cable: "Ctrl+Alt+M".into(), bypass: "Ctrl+Alt+B".into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub input_id: Option<String>,
    pub input_channel: Option<u16>,
    pub monitor_id: Option<String>,
    pub cable_id: Option<String>,
    pub mode: Mode,
    pub buffer_frames: u32,
    pub asio_driver: Option<String>,
    pub asio_input: u16,
    pub asio_output: u16,
    pub input_gain_db: f32,
    pub monitor_enabled: bool,
    pub monitor_gain_db: f32,
    pub monitor_raw: bool,
    pub cable_enabled: bool,
    pub cable_gain_db: f32,
    pub autostart: bool,
    pub hotkeys: Hotkeys,
    pub chain: ChainState,
    pub chain_preset: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let preset = "Стрим";
        Self {
            input_id: None,
            input_channel: None,
            monitor_id: None,
            cable_id: None,
            mode: Mode::Shared,
            buffer_frames: 128,
            asio_driver: None,
            asio_input: 0,
            asio_output: 0,
            input_gain_db: 0.0,
            monitor_enabled: true,
            monitor_gain_db: -6.0,
            monitor_raw: false,
            cable_enabled: true,
            cable_gain_db: 0.0,
            autostart: false,
            hotkeys: Hotkeys::default(),
            chain: builtin_chain(preset).unwrap_or_default(),
            chain_preset: Some(preset.into()),
        }
    }
}

enum Msg {
    Dirty,
    Flush(Sender<()>),
}

pub struct SettingsStore {
    inner: Arc<Mutex<Settings>>,
    tx: Mutex<Sender<Msg>>,
}

impl SettingsStore {
    pub fn load() -> Self {
        let path = data_dir().join("settings.json");
        let settings = read(&path);
        let inner = Arc::new(Mutex::new(settings));
        let (tx, rx) = channel::<Msg>();
        let shared = Arc::clone(&inner);
        let spawned = std::thread::Builder::new().name("vc-settings".into()).spawn(move || {
            let mut dirty = false;
            loop {
                let msg = if dirty {
                    rx.recv_timeout(DEBOUNCE)
                } else {
                    rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                };
                match msg {
                    Ok(Msg::Dirty) => dirty = true,
                    Ok(Msg::Flush(done)) => {
                        if dirty {
                            let snap = lk(&shared).clone();
                            write(&path, &snap);
                            dirty = false;
                        }
                        let _ = done.send(());
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let snap = lk(&shared).clone();
                            write(&path, &snap);
                        dirty = false;
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        if dirty {
                            let snap = lk(&shared).clone();
                            write(&path, &snap);
                        }
                        break;
                    }
                }
            }
        });
        if let Err(e) = spawned {
            eprintln!("settings writer: {e}");
        }
        Self { inner, tx: Mutex::new(tx) }
    }

    pub fn get(&self) -> Settings {
        lk(&self.inner).clone()
    }

    pub fn update<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> R {
        let r = f(&mut lk(&self.inner));
        let _ = lk(&self.tx).send(Msg::Dirty);
        r
    }

    pub fn flush(&self) {
        let (done, wait) = channel();
        if lk(&self.tx).send(Msg::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn read(path: &Path) -> Settings {
    let Ok(text) = fs::read_to_string(path) else {
        return Settings::default();
    };
    match serde_json::from_str::<Settings>(&text) {
        Ok(mut s) => {
            let (chain, rejected) = s.chain.sanitize();
            if !rejected.is_empty() {
                // An old or hand-edited file: those values fall back to defaults.
                eprintln!("settings.json: reset to defaults: {}", rejected.join("; "));
            }
            s.chain = chain;
            s.buffer_frames = s.buffer_frames.clamp(16, 2048);
            s
        }
        Err(e) => {
            eprintln!("settings.json is broken ({e}), keeping a copy and starting from defaults");
            let _ = fs::rename(path, path.with_extension("json.broken"));
            Settings::default()
        }
    }
}

fn write(path: &Path, s: &Settings) {
    let result = (|| -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?)?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        eprintln!("settings write failed: {e}");
    }
}
