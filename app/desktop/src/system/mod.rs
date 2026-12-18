//! Windows around the window: tray icon, global hotkeys, start with Windows, one instance.
//! Everything here is created on the UI thread (it owns the message loop the tray and the
//! hotkeys need) and is polled from the UI loop.

pub mod autostart;
pub mod hotkeys;
pub mod single;
pub mod tray;

/// What the tray or a hotkey asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    ShowWindow,
    ToggleBypass,
    ToggleMute,
    LoadPreset(String),
    Quit,
}
