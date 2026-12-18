//! Start with Windows: the same registry entry the Tauri build wrote, so an old install keeps it.

pub const ARG: &str = "--autostart";

#[cfg(windows)]
fn launcher() -> Result<auto_launch::AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("VoiceChain")
        .set_app_path(&exe.display().to_string())
        .set_args(&[ARG])
        .build()
        .map_err(|e| e.to_string())
}

/// Turns the entry on (with this exe's current path) or off.
#[cfg(windows)]
pub fn set(enabled: bool) -> Result<(), String> {
    let l = launcher()?;
    let r = if enabled { l.enable() } else { l.disable() };
    r.map_err(|e| format!("Не удалось изменить автозапуск: {e}"))
}

#[cfg(not(windows))]
pub fn set(_enabled: bool) -> Result<(), String> {
    Ok(())
}

/// Started by Windows at sign-in (older installs registered "--minimized").
pub fn started_at_login() -> bool {
    std::env::args().any(|a| a == ARG || a == "--minimized")
}
