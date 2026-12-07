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
    let mut parsed = [None, None];
    for (slot, text) in parsed.iter_mut().zip([&keys.mute_cable, &keys.bypass]) {
        let k = text.trim();
        if !k.is_empty() {
            *slot = Some(k.parse::<Shortcut>().map_err(|_| format!("Не понимаю сочетание «{k}». Пример: Ctrl+Alt+M"))?);
        }
    }
    // Parsed, so «Ctrl+Alt+M» and «alt+ctrl+m» are one shortcut.
    if parsed[0].is_some() && parsed[0] == parsed[1] {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(a: &str, b: &str) -> Hotkeys {
        Hotkeys { mute_cable: a.into(), bypass: b.into() }
    }

    #[test]
    fn same_shortcut_in_another_order_is_refused() {
        assert!(validate(&keys("Ctrl+Alt+M", "Alt+Ctrl+M")).is_err());
        assert!(validate(&keys("Ctrl+Alt+M", "ctrl+alt+m")).is_err());
        assert!(validate(&keys("Ctrl+Alt+M", "Ctrl+Alt+B")).is_ok());
        assert!(validate(&keys("", "")).is_ok());
        assert!(validate(&keys("Ctrl+Alt+Nope", "")).is_err());
    }
}
