use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use voicechain_chainstate::presets::builtin_chain;
use voicechain_chainstate::ChainState;

use super::lk;

const DEBOUNCE: Duration = Duration::from_millis(600);
/// settings.json format. A file without `version` (older builds) reads as this one.
pub const VERSION: u32 = 1;
const LOG_MAX: u64 = 1 << 20;

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
        .join("VoiceChain")
}

/// Appends a line to VoiceChain.log in the app data folder; past 1 MB the file starts over.
pub fn log(msg: &str) {
    use std::io::Write;
    eprintln!("{msg}");
    let path = data_dir().join("VoiceChain.log");
    let fresh = fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX);
    let file = fs::create_dir_all(data_dir())
        .and_then(|_| fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path));
    if let Ok(mut f) = file {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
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
    /// File format, see [`VERSION`]; 0 = written before it existed.
    #[serde(default)]
    pub version: u32,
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
    /// Started by Windows at sign-in: stay in the tray instead of opening the window.
    pub start_minimized: bool,
    /// The first-run setup was finished or skipped.
    pub setup_done: bool,
    pub hotkeys: Hotkeys,
    pub chain: ChainState,
    pub chain_preset: Option<String>,
    /// Modules the user took out of the rack (off and hidden until added back). None until the
    /// first start has filled it with the modules that were off.
    pub rack_removed: Option<Vec<String>>,
    /// What «Выкл. все» turned off, for «Вернуть».
    pub all_off: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let preset = "Стрим";
        Self {
            version: VERSION,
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
            start_minimized: true,
            setup_done: false,
            hotkeys: Hotkeys::default(),
            chain: builtin_chain(preset).unwrap_or_default(),
            chain_preset: Some(preset.into()),
            rack_removed: None,
            all_off: Vec::new(),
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
    /// Problems the user has not seen yet (settings reset, a busy shortcut…), shown by the UI as it opens.
    issues: Mutex<Vec<String>>,
}

impl SettingsStore {
    pub fn load() -> Self {
        let path = data_dir().join("settings.json");
        let (settings, issues) = read(&path);
        issues.iter().for_each(|m| log(m));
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
            log(&format!("settings writer: {e}"));
        }
        Self { inner, tx: Mutex::new(tx), issues: Mutex::new(issues) }
    }

    /// Logs a problem and keeps it for the UI (see [`Self::take_issues`]).
    pub fn report(&self, msg: String) {
        log(&msg);
        lk(&self.issues).push(msg);
    }

    pub fn take_issues(&self) -> Vec<String> {
        std::mem::take(&mut *lk(&self.issues))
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

/// Reads settings.json and says what had to be reset. A value that does not parse falls back to
/// its default alone (one bad module does not cost the devices or the hotkeys); only a file that
/// is not JSON at all is put aside as `.broken`.
fn read(path: &Path) -> (Settings, Vec<String>) {
    let Ok(text) = fs::read_to_string(path) else {
        return (Settings::default(), Vec::new());
    };
    match parse(&text) {
        Ok((s, reset)) if reset.is_empty() => (s, Vec::new()),
        Ok((s, reset)) => (s, vec![format!("Часть настроек не прочиталась и сброшена: {}", reset.join("; "))]),
        Err(e) => {
            let _ = fs::rename(path, path.with_extension("json.broken"));
            (Settings::default(), vec![format!("Файл настроек повреждён ({e}) — начинаю с настроек по умолчанию, копия: settings.json.broken")])
        }
    }
}

fn parse(text: &str) -> Result<(Settings, Vec<String>), String> {
    let Value::Object(mut obj) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())? else {
        return Err("внутри не объект".into());
    };
    let chain = obj.remove("chain");
    let mut reset = Vec::new();
    // Each field on its own first: the ones that fail are left out and keep their defaults.
    let good: Map<String, Value> = obj
        .into_iter()
        .filter(|(k, v)| {
            let one = Value::Object(Map::from_iter([(k.clone(), v.clone())]));
            let ok = serde_json::from_value::<Settings>(one).is_ok();
            if !ok {
                reset.push(k.clone());
            }
            ok
        })
        .collect();
    let mut s: Settings = serde_json::from_value(Value::Object(good)).map_err(|e| e.to_string())?;
    let mut chain_reset = Vec::new();
    match chain {
        None => {}
        Some(Value::Object(m)) => {
            let (c, bad) = ChainState::from_map_lenient(&m);
            s.chain = c;
            chain_reset = bad;
        }
        Some(_) => chain_reset.push("chain".into()),
    }
    let (chain, rejected) = s.chain.sanitize();
    s.chain = chain;
    chain_reset.extend(rejected);
    if !chain_reset.is_empty() {
        // What is playing is no longer that preset.
        s.chain_preset = None;
        reset.extend(chain_reset);
    }
    s.buffer_frames = s.buffer_frames.clamp(16, 2048);
    s.version = VERSION;
    Ok((s, reset))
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
        log(&format!("settings write failed: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_module_keeps_devices_hotkeys_and_the_other_modules() {
        let text = r#"{
            "inputId": "mic-1",
            "bufferFrames": "много",
            "hotkeys": { "muteCable": "Ctrl+Shift+M", "bypass": "" },
            "chainPreset": "Стрим",
            "chain": { "sat": { "enabled": true, "mode": "laser" }, "comp": { "enabled": true, "thr": -30.0 } }
        }"#;
        let (s, reset) = parse(text).unwrap();
        assert_eq!(s.input_id.as_deref(), Some("mic-1"));
        assert_eq!(s.hotkeys.mute_cable, "Ctrl+Shift+M");
        assert_eq!(s.buffer_frames, Settings::default().buffer_frames);
        assert_eq!(s.chain.comp.thr, -30.0);
        assert_eq!(s.chain.sat, ChainState::default().sat);
        assert_eq!(s.chain_preset, None);
        assert_eq!(s.version, VERSION);
        assert!(reset.iter().any(|r| r == "bufferFrames"), "{reset:?}");
        assert!(reset.iter().any(|r| r.starts_with("sat:")), "{reset:?}");
    }

    #[test]
    fn a_clean_old_file_reads_without_resets() {
        let (s, reset) = parse(r#"{ "inputId": "mic-1", "chainPreset": "Стрим" }"#).unwrap();
        assert!(reset.is_empty(), "{reset:?}");
        assert_eq!(s.chain, Settings::default().chain);
        assert_eq!(s.chain_preset.as_deref(), Some("Стрим"));
    }

    #[test]
    fn only_a_file_that_is_not_json_is_broken() {
        assert!(parse("{ not json").is_err());
    }
}
