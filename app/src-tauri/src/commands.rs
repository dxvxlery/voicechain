use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use voicechain_engine::{find_virtual_cable, list_asio_drivers, list_inputs, list_outputs, AsioInfo, DeviceInfo};

use crate::audio::EngineStatus;
use voicechain_chainstate::ChainState;

use crate::presets::{self, PresetInfo};
use crate::settings::{Hotkeys, Mode, Settings};
use crate::{tray, AppState};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDto {
    id: String,
    name: String,
    is_default: bool,
    channels: u16,
    sample_rate: u32,
}

impl From<DeviceInfo> for DeviceDto {
    fn from(d: DeviceInfo) -> Self {
        Self { id: d.id, name: d.name, is_default: d.is_default, channels: d.channels, sample_rate: d.sample_rate }
    }
}

#[derive(Serialize)]
pub struct DeviceList {
    inputs: Vec<DeviceDto>,
    outputs: Vec<DeviceDto>,
    cable: Option<DeviceDto>,
    asio: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioConfig {
    input_id: Option<String>,
    input_channel: Option<u16>,
    monitor_id: Option<String>,
    cable_id: Option<String>,
    mode: Mode,
    buffer_frames: u32,
    #[serde(default)]
    asio_driver: Option<String>,
    #[serde(default)]
    asio_input: u16,
    #[serde(default)]
    asio_output: u16,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AsioInfoDto {
    driver: String,
    inputs: Vec<String>,
    outputs: Vec<String>,
    buffer_frames: u32,
    min_buffer: u32,
    max_buffer: u32,
    sample_rate: u32,
}

impl From<AsioInfo> for AsioInfoDto {
    fn from(i: AsioInfo) -> Self {
        Self {
            driver: i.driver,
            inputs: i.inputs,
            outputs: i.outputs,
            buffer_frames: i.buffer_frames,
            min_buffer: i.min_buffer,
            max_buffer: i.max_buffer,
            sample_rate: i.sample_rate,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlsState {
    bypass: bool,
    cable_muted: bool,
}

fn emit_controls(app: &AppHandle) {
    let c = &app.state::<AppState>().audio.controls;
    let _ = app.emit("controls", ControlsState { bypass: c.bypass(), cable_muted: c.cable_muted() });
    tray::sync(app);
}

pub fn set_bypass(app: &AppHandle, on: bool) {
    app.state::<AppState>().audio.controls.set_bypass(on);
    emit_controls(app);
}

pub fn set_cable_muted(app: &AppHandle, on: bool) {
    app.state::<AppState>().audio.controls.set_cable_muted(on);
    emit_controls(app);
}

fn edit_chain(
    state: &AppState,
    preset: Option<String>,
    f: impl FnOnce(&mut ChainState) -> Result<(), String>,
) -> Result<ChainState, String> {
    let chain = state.settings.update(|s| {
        let mut next = s.chain.clone();
        f(&mut next)?;
        s.chain = next.clone();
        s.chain_preset = preset;
        Ok::<_, String>(next)
    })?;
    state.audio.push_chain(&chain);
    Ok(chain)
}

pub fn load_chain_preset(app: &AppHandle, name: &str) -> Result<ChainState, String> {
    let state = app.state::<AppState>();
    state.audio.clear_solo();
    let chain = edit_chain(&state, Some(name.to_string()), |c| presets::load("chain", name, c))?;
    let _ = app.emit("state", &chain);
    Ok(chain)
}

fn as_bool(v: &Value, what: &str) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{what}: ожидается true/false"))
}

fn as_db(v: &Value, what: &str, lo: f32, hi: f32) -> Result<f32, String> {
    v.as_f64()
        .map(|x| x as f32)
        .filter(|x| x.is_finite())
        .map(|x| x.clamp(lo, hi))
        .ok_or_else(|| format!("{what}: ожидается число"))
}

#[tauri::command]
pub fn list_devices() -> Result<DeviceList, String> {
    Ok(DeviceList {
        inputs: list_inputs().map_err(|e| e.to_string())?.into_iter().map(Into::into).collect(),
        outputs: list_outputs().map_err(|e| e.to_string())?.into_iter().map(Into::into).collect(),
        cable: find_virtual_cable().map(Into::into),
        asio: list_asio_drivers(),
    })
}

#[tauri::command]
pub fn get_asio_info(state: State<'_, AppState>) -> Option<AsioInfoDto> {
    state.audio.asio_info().map(Into::into)
}

#[tauri::command]
pub fn open_asio_panel(state: State<'_, AppState>) -> Result<(), String> {
    if state.audio.open_asio_panel() {
        Ok(())
    } else {
        Err("Панель доступна, когда звук идёт через ASIO".into())
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.get()
}

/// Problems found while starting (settings partly reset, a busy shortcut…) that the user has
/// not seen yet. Each is returned once.
#[tauri::command]
pub fn take_issues(state: State<'_, AppState>) -> Vec<String> {
    state.settings.take_issues()
}

#[tauri::command]
pub fn get_engine_status(state: State<'_, AppState>) -> EngineStatus {
    state.audio.status()
}

#[tauri::command]
pub fn set_audio(app: AppHandle, state: State<'_, AppState>, cfg: AudioConfig) -> Result<(), String> {
    let s = state.settings.update(|s| {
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
    state.audio.start(&app, &s)
}

#[tauri::command]
pub fn set_control(app: AppHandle, state: State<'_, AppState>, name: String, value: Value) -> Result<(), String> {
    let c = &state.audio.controls;
    match name.as_str() {
        "input_gain_db" => {
            let v = as_db(&value, &name, -12.0, 24.0)?;
            c.set_input_gain_db(v);
            state.settings.update(|s| s.input_gain_db = v);
        }
        "monitor_enabled" => {
            let v = as_bool(&value, &name)?;
            c.set_monitor_enabled(v);
            state.settings.update(|s| s.monitor_enabled = v);
        }
        "monitor_raw" => {
            let v = as_bool(&value, &name)?;
            c.set_monitor_raw(v);
            state.settings.update(|s| s.monitor_raw = v);
        }
        // Временное сравнение («пока держишь»): только наушники, кабель не трогаем и ничего не сохраняем.
        "monitor_audition" => {
            let held = as_bool(&value, &name)?;
            let saved = state.settings.get().monitor_raw;
            c.set_monitor_raw(saved != held);
        }
        "monitor_gain_db" => {
            let v = as_db(&value, &name, -60.0, 24.0)?;
            c.set_monitor_gain_db(v);
            state.settings.update(|s| s.monitor_gain_db = v);
        }
        "cable_enabled" => {
            let v = as_bool(&value, &name)?;
            c.set_cable_enabled(v);
            state.settings.update(|s| s.cable_enabled = v);
        }
        "cable_gain_db" => {
            let v = as_db(&value, &name, -60.0, 12.0)?;
            c.set_cable_gain_db(v);
            state.settings.update(|s| s.cable_gain_db = v);
        }
        "cable_muted" => set_cable_muted(&app, as_bool(&value, &name)?),
        "bypass" => set_bypass(&app, as_bool(&value, &name)?),
        _ => return Err(format!("Неизвестная настройка «{name}»")),
    }
    Ok(())
}

#[tauri::command]
pub fn set_module(state: State<'_, AppState>, id: String, enabled: bool) -> Result<(), String> {
    edit_chain(&state, None, |c| c.set_enabled(&id, enabled)).map(|_| ())
}

#[tauri::command]
pub fn set_param(state: State<'_, AppState>, id: String, key: String, value: Value) -> Result<(), String> {
    // Solo only changes what is heard: it is not saved and does not mark the preset as edited.
    if key == "solo" {
        state.audio.set_solo(&id, &value)?;
        state.audio.push_chain(&state.settings.get().chain);
        return Ok(());
    }
    edit_chain(&state, None, |c| c.set_param(&id, &key, &value)).map(|_| ())
}

#[tauri::command]
pub fn set_eq_band(state: State<'_, AppState>, index: usize, freq: f32, gain: f32, q: f32) -> Result<(), String> {
    edit_chain(&state, None, |c| c.set_eq_band(index, freq, gain, q)).map(|_| ())
}

#[tauri::command]
pub fn get_state(state: State<'_, AppState>) -> ChainState {
    state.settings.get().chain
}

#[tauri::command]
pub fn list_presets(scope: String) -> Result<Vec<PresetInfo>, String> {
    presets::list(&scope)
}

#[tauri::command]
pub fn save_preset(app: AppHandle, state: State<'_, AppState>, scope: String, name: String) -> Result<Vec<PresetInfo>, String> {
    let chain = state.settings.get().chain;
    let list = presets::save(&scope, &name, &chain)?;
    if scope == "chain" {
        state.settings.update(|s| s.chain_preset = Some(name.trim().to_string()));
        tray::refresh_menu(&app);
    }
    Ok(list)
}

#[tauri::command]
pub fn load_preset(app: AppHandle, state: State<'_, AppState>, scope: String, name: String) -> Result<ChainState, String> {
    if scope == "chain" {
        return load_chain_preset(&app, &name);
    }
    edit_chain(&state, None, |c| presets::load(&scope, &name, c))
}

/// EQ и де-эссер до компрессии (false) или после неё (true).
#[tauri::command]
pub fn set_post_tone(app: AppHandle, state: State<'_, AppState>, on: bool) -> Result<ChainState, String> {
    let chain = edit_chain(&state, None, |c| {
        c.post_tone = on;
        Ok(())
    })?;
    let _ = app.emit("state", &chain);
    Ok(chain)
}

/// Replaces the whole chain at once (wizard «Применить», A/B) — validated like single edits.
#[tauri::command]
pub fn set_chain(app: AppHandle, state: State<'_, AppState>, chain: ChainState) -> Result<ChainState, String> {
    let (clean, rejected) = chain.sanitize();
    if !rejected.is_empty() {
        return Err(format!("Цепочка не прошла проверку: {}", rejected.join("; ")));
    }
    state.audio.clear_solo();
    let chain = edit_chain(&state, None, |c| {
        *c = clean;
        Ok(())
    })?;
    let _ = app.emit("state", &chain);
    Ok(chain)
}

#[tauri::command]
pub fn set_app_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    autostart: bool,
    start_minimized: bool,
    hotkeys: Hotkeys,
) -> Result<(), String> {
    crate::hotkeys::validate(&hotkeys)?;
    // Nothing is saved until both the shortcuts and autostart took: a busy shortcut must not
    // leave autostart switched and settings written with keys that do not work.
    let old = state.settings.get().hotkeys;
    if let Err(e) = crate::hotkeys::apply(&app, &hotkeys) {
        let _ = crate::hotkeys::apply(&app, &old);
        return Err(e);
    }
    let launcher = app.autolaunch();
    let toggled = if autostart { launcher.enable() } else { launcher.disable() };
    if let Err(e) = toggled {
        let _ = crate::hotkeys::apply(&app, &old);
        return Err(format!("Не удалось изменить автозапуск: {e}"));
    }
    state.settings.update(|s| {
        s.autostart = autostart;
        s.start_minimized = start_minimized;
        s.hotkeys = hotkeys;
    });
    Ok(())
}

/// The first-run setup is done (or skipped): it does not open by itself again.
#[tauri::command]
pub fn finish_setup(state: State<'_, AppState>) {
    state.settings.update(|s| s.setup_done = true);
}

/// Writes a preset file to Downloads and shows it in Explorer. `current` names the chain as it
/// is now; without it the file holds every user preset.
#[tauri::command]
pub fn export_presets(state: State<'_, AppState>, current: Option<String>) -> Result<String, String> {
    let (stem, entries) = match current {
        Some(name) => {
            let entries = presets::export_chain(&name, &state.settings.get().chain)?;
            (format!("VoiceChain — {}", entries[0].name), entries)
        }
        None => ("VoiceChain — мои пресеты".to_string(), presets::export_all()),
    };
    let path = presets::write_file(&stem, entries)?;
    presets::reveal(&path);
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn import_presets(app: AppHandle, text: String) -> Result<presets::ImportReport, String> {
    let report = presets::import(&text)?;
    if report.scopes.iter().any(|s| s == "chain") {
        tray::refresh_menu(&app);
    }
    Ok(report)
}

#[tauri::command]
pub fn get_controls(state: State<'_, AppState>) -> ControlsState {
    let c = &state.audio.controls;
    ControlsState { bypass: c.bypass(), cable_muted: c.cable_muted() }
}
