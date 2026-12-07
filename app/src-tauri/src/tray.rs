use std::sync::Mutex;

use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::commands::{load_chain_preset, set_bypass, set_cable_muted};
use crate::{lk, presets, show_main_window, AppState, MAIN};

const TRAY_ID: &str = "main";
const PRESET_PREFIX: &str = "preset:";

#[derive(Default)]
pub struct TrayHandles {
    items: Mutex<Option<(CheckMenuItem<Wry>, CheckMenuItem<Wry>)>>,
}

fn make_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let state = app.state::<AppState>();
    let controls = &state.audio.controls;
    let open = MenuItem::with_id(app, "open", "Открыть VoiceChain", true, None::<&str>)?;
    let processing = CheckMenuItem::with_id(app, "processing", "Обработка", true, !controls.bypass(), None::<&str>)?;
    let mute = CheckMenuItem::with_id(app, "mute", "Заглушить для Discord", true, controls.cable_muted(), None::<&str>)?;
    let preset_items = presets::list("chain")
        .unwrap_or_default()
        .into_iter()
        .map(|p| MenuItem::with_id(app, format!("{PRESET_PREFIX}{}", p.name), &p.name, true, None::<&str>))
        .collect::<tauri::Result<Vec<_>>>()?;
    let preset_refs: Vec<&dyn IsMenuItem<Wry>> = preset_items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    let preset_menu = Submenu::with_items(app, "Пресет", true, &preset_refs)?;
    let quit = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &PredefinedMenuItem::separator(app)?,
            &processing,
            &mute,
            &preset_menu,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    *lk(&state.tray.items) = Some((processing, mute));
    Ok(menu)
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    let state = app.state::<AppState>();
    match id {
        "open" => show_main_window(app),
        "processing" => set_bypass(app, !state.audio.controls.bypass()),
        "mute" => set_cable_muted(app, !state.audio.controls.cable_muted()),
        "quit" => app.exit(0),
        _ => {
            if let Some(name) = id.strip_prefix(PRESET_PREFIX) {
                if let Err(e) = load_chain_preset(app, name) {
                    let msg = format!("Не удалось загрузить пресет «{name}»: {e}");
                    // An open window shows it now; otherwise the UI shows it when it opens.
                    if app.get_webview_window(MAIN).is_some() {
                        crate::settings::log(&msg);
                        let _ = app.emit("warning", &msg);
                    } else {
                        state.settings.report(msg);
                    }
                }
            }
        }
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let menu = make_menu(app)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("VoiceChain")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

pub fn refresh_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    match make_menu(app) {
        Ok(menu) => {
            let _ = tray.set_menu(Some(menu));
        }
        Err(e) => eprintln!("tray menu: {e}"),
    }
}

pub fn sync(app: &AppHandle) {
    let state = app.state::<AppState>();
    let items = lk(&state.tray.items);
    if let Some((processing, mute)) = items.as_ref() {
        let _ = processing.set_checked(!state.audio.controls.bypass());
        let _ = mute.set_checked(state.audio.controls.cable_muted());
    }
}
