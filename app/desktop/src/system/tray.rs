//! The tray icon: left click opens the window, the menu toggles processing and the mute
//! and loads a preset without opening anything.

use super::Request;

#[cfg(windows)]
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

const PRESET_PREFIX: &str = "preset:";

pub struct Tray {
    #[cfg(windows)]
    icon: Option<TrayIcon>,
    #[cfg(windows)]
    checks: Option<(CheckMenuItem, CheckMenuItem)>,
}

#[cfg(windows)]
fn make_menu(bypass: bool, muted: bool, presets: &[String]) -> tray_icon::menu::Result<(Menu, CheckMenuItem, CheckMenuItem)> {
    let open = MenuItem::with_id("open", "Открыть VoiceChain", true, None);
    let processing = CheckMenuItem::with_id("processing", "Обработка", true, !bypass, None);
    let mute = CheckMenuItem::with_id("mute", "Заглушить для Discord", true, muted, None);
    let preset_menu = Submenu::new("Пресет", true);
    for name in presets {
        preset_menu.append(&MenuItem::with_id(format!("{PRESET_PREFIX}{name}"), name, true, None))?;
    }
    let quit = MenuItem::with_id("quit", "Выход", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &open,
        &PredefinedMenuItem::separator(),
        &processing,
        &mute,
        &preset_menu,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;
    Ok((menu, processing, mute))
}

impl Tray {
    pub fn new(bypass: bool, muted: bool, presets: &[String]) -> Self {
        #[cfg(windows)]
        {
            let mut tray = Self { icon: None, checks: None };
            let built = make_menu(bypass, muted, presets).ok().and_then(|(menu, p, m)| {
                let mut b = TrayIconBuilder::new()
                    .with_tooltip("VoiceChain")
                    .with_menu(Box::new(menu))
                    .with_menu_on_left_click(false);
                if let Ok(icon) = Icon::from_resource(1, None) {
                    b = b.with_icon(icon);
                }
                let icon = b.build().ok()?;
                Some((icon, p, m))
            });
            if let Some((icon, p, m)) = built {
                tray.icon = Some(icon);
                tray.checks = Some((p, m));
            }
            tray
        }
        #[cfg(not(windows))]
        {
            let _ = (bypass, muted, presets);
            Self {}
        }
    }

    /// The preset list changed: the submenu is rebuilt.
    pub fn set_presets(&mut self, bypass: bool, muted: bool, presets: &[String]) {
        #[cfg(windows)]
        if let Some(icon) = self.icon.as_ref() {
            if let Ok((menu, p, m)) = make_menu(bypass, muted, presets) {
                icon.set_menu(Some(Box::new(menu)));
                self.checks = Some((p, m));
            }
        }
        #[cfg(not(windows))]
        let _ = (bypass, muted, presets);
    }

    pub fn sync(&self, bypass: bool, muted: bool) {
        #[cfg(windows)]
        if let Some((p, m)) = self.checks.as_ref() {
            p.set_checked(!bypass);
            m.set_checked(muted);
        }
        #[cfg(not(windows))]
        let _ = (bypass, muted);
    }

    pub fn poll(&self, out: &mut Vec<Request>) {
        #[cfg(windows)]
        {
            while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                    out.push(Request::ShowWindow);
                }
            }
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                let id = ev.id().as_ref();
                out.push(match id {
                    "open" => Request::ShowWindow,
                    "processing" => Request::ToggleBypass,
                    "mute" => Request::ToggleMute,
                    "quit" => Request::Quit,
                    _ => match id.strip_prefix(PRESET_PREFIX) {
                        Some(name) => Request::LoadPreset(name.to_string()),
                        None => continue,
                    },
                });
            }
        }
        #[cfg(not(windows))]
        let _ = out;
    }
}
