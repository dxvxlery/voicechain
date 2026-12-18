#![cfg_attr(windows, windows_subsystem = "windows")]

mod core;
mod system;
mod ui;

fn main() {
    if !system::single::acquire() {
        return;
    }
    ui::run(core::Core::start());
}
