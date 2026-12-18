//! Global hotkeys: mute the cable and bypass, even with the window closed.

use crate::core::settings::Hotkeys;

use super::Request;

#[cfg(windows)]
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[cfg(windows)]
fn parse(text: &str) -> Option<HotKey> {
    let t = text.trim();
    if t.is_empty() { None } else { t.parse::<HotKey>().ok() }
}

pub struct Hotkeyer {
    #[cfg(windows)]
    manager: Option<GlobalHotKeyManager>,
    #[cfg(windows)]
    active: Vec<(HotKey, Request)>,
}

impl Hotkeyer {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            manager: GlobalHotKeyManager::new().ok(),
            #[cfg(windows)]
            active: Vec::new(),
        }
    }

    /// Registers the shortcuts; one taken by another program is reported, the other still works.
    pub fn apply(&mut self, keys: &Hotkeys) -> Result<(), String> {
        #[cfg(windows)]
        {
            let Some(m) = self.manager.as_ref() else {
                return Err("Горячие клавиши недоступны".into());
            };
            for (k, _) in self.active.drain(..) {
                let _ = m.unregister(k);
            }
            let mut busy = Vec::new();
            for (text, req) in [(&keys.mute_cable, Request::ToggleMute), (&keys.bypass, Request::ToggleBypass)] {
                if let Some(k) = parse(text) {
                    if m.register(k).is_ok() {
                        self.active.push((k, req));
                    } else {
                        busy.push(text.trim().to_string());
                    }
                }
            }
            if !busy.is_empty() {
                return Err(format!("Сочетание уже занято другой программой: {}", busy.join(", ")));
            }
        }
        #[cfg(not(windows))]
        let _ = keys;
        Ok(())
    }

    pub fn poll(&self, out: &mut Vec<Request>) {
        #[cfg(windows)]
        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            if ev.state != HotKeyState::Pressed {
                continue;
            }
            if let Some((_, req)) = self.active.iter().find(|(k, _)| k.id() == ev.id) {
                out.push(req.clone());
            }
        }
        #[cfg(not(windows))]
        let _ = out;
    }
}

#[cfg(all(test, windows))]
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
    }
}
