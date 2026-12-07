#![cfg_attr(not(windows), allow(dead_code))]

mod asio_sample;
mod controls;
mod convert;
mod drift;
mod error;
mod fpu;
mod meters;
mod types;

#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod win;

pub use controls::Controls;
pub use error::EngineError;
pub use types::{
    AsioConfig, AsioInfo, DeviceInfo, DeviceRole, EngineConfig, EngineEvent, MetersSnapshot, Processor, ShareMode,
};

#[cfg(windows)]
pub use engine::Engine;
#[cfg(windows)]
pub use win::asio::driver::list_drivers as list_asio_drivers;
#[cfg(windows)]
pub use win::devices::{find_virtual_cable, list_inputs, list_outputs};
