use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::commands::{set_bypass, set_cable_muted};
use crate::settings::Hotkeys;
use crate::AppState;

fn parse(text: &str) -> Option<Shortcut> {
    let t = text.trim();
    if t.is_empty() {
        None
    } else {
        t.parse::<Shortcut>().ok()
    }
}

pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            let state = app.state::<AppState>();
            let keys = state.settings.get().hotkeys;
            if parse(&keys.mute_cable).as_ref() == Some(shortcut) {
                set_cable_muted(app, !state.audio.controls.cable_muted());
            } else if parse(&keys.bypass).as_ref() == Some(shortcut) {
                set_bypass(app, !state.audio.controls.bypass());
            }
        })
        .build()
}

pub fn validate(keys: &Hotkeys) -> Result<(), String> {
    let a = keys.mute_cable.trim();
    let b = keys.bypass.trim();
    for k in [a, b] {
        if !k.is_empty() && k.parse::<Shortcut>().is_err() {
            return Err(format!("Не понимаю сочетание «{k}». Пример: Ctrl+Alt+M"));
        }
    }
    if !a.is_empty() && a.eq_ignore_ascii_case(b) {
        return Err("Одно сочетание назначено на два действия".into());
    }
    Ok(())
}

pub fn apply(app: &AppHandle, keys: &Hotkeys) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut busy = Vec::new();
    for text in [&keys.mute_cable, &keys.bypass] {
        if let Some(sc) = parse(text) {
            if gs.register(sc).is_err() {
                busy.push(text.trim().to_string());
            }
        }
    }
    if busy.is_empty() {
        Ok(())
    } else {
        Err(format!("Сочетание уже занято другой программой: {}", busy.join(", ")))
    }
}
