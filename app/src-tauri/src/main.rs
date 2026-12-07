#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod commands;
mod dsp_proc;
mod hotkeys;
mod meters;
mod presets;
mod settings;
mod tray;
mod voice_match;

use std::sync::{Mutex, MutexGuard};

use tauri::{AppHandle, Manager, RunEvent, WebviewWindowBuilder};

pub const MAIN: &str = "main";
const AUTOSTART_ARG: &str = "--autostart";

pub struct AppState {
    pub settings: settings::SettingsStore,
    pub audio: audio::Audio,
    pub tray: tray::TrayHandles,
}

pub fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let Some(cfg) = app.config().app.windows.iter().find(|w| w.label == MAIN).cloned() else {
        return;
    };
    match WebviewWindowBuilder::from_config(app, &cfg).and_then(|b| b.build()) {
        Ok(w) => {
            let _ = w.set_focus();
        }
        Err(e) => eprintln!("main window: {e}"),
    }
}

fn main() {
    // Windows starts us with this flag at sign-in; older installs registered "--minimized".
    let at_login = std::env::args().any(|a| a == AUTOSTART_ARG || a == "--minimized");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main_window(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .plugin(hotkeys::plugin())
        .setup(move |app| {
            let handle = app.handle().clone();
            let store = settings::SettingsStore::load();
            let initial = store.get();
            app.manage(AppState { settings: store, audio: audio::Audio::new(&initial), tray: tray::TrayHandles::default() });
            tray::build(&handle)?;
            let state = handle.state::<AppState>();
            if let Err(e) = hotkeys::apply(&handle, &initial.hotkeys) {
                state.settings.report(format!("Горячие клавиши не включились: {e}"));
            }
            if let Err(e) = state.audio.start(&handle, &initial) {
                settings::log(&format!("audio: {e}"));
            }
            meters::spawn(handle.clone());
            if initial.autostart {
                // Re-register: the entry keeps pointing at this exe even after it was moved.
                use tauri_plugin_autostart::ManagerExt;
                if let Err(e) = handle.autolaunch().enable() {
                    state.settings.report(format!("Не удалось обновить автозапуск: {e}"));
                }
            }
            if !(at_login && initial.start_minimized) {
                show_main_window(&handle);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_devices,
            commands::get_settings,
            commands::get_engine_status,
            commands::set_audio,
            commands::set_control,
            commands::get_controls,
            commands::set_module,
            commands::set_param,
            commands::set_eq_band,
            commands::get_state,
            commands::list_presets,
            commands::save_preset,
            commands::load_preset,
            commands::set_chain,
            commands::set_post_tone,
            voice_match::voice_capture_start,
            voice_match::voice_capture_status,
            voice_match::voice_capture_cancel,
            voice_match::voice_capture_finish,
            commands::set_app_settings,
            commands::finish_setup,
            commands::export_presets,
            commands::import_presets,
            commands::get_asio_info,
            commands::open_asio_panel,
            commands::take_issues,
        ])
        .build(tauri::generate_context!())
        .expect("VoiceChain failed to start");

    app.run(|app, event| match event {
        RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
        RunEvent::Exit => {
            let state = app.state::<AppState>();
            state.settings.flush();
            state.audio.stop();
        }
        _ => {}
    });
}
