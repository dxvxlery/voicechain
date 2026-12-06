// Двоичный интерфейс драйвера ASIO (COM-объект IASIO) и структуры обмена.
// На x64 у методов C++ одна конвенция вызова, поэтому vtable описывается как extern "system".

use std::ffi::c_void;

use windows::core::{GUID, HRESULT};

pub type AsioError = i32;

pub const ASE_OK: AsioError = 0;
pub const ASE_SUCCESS: AsioError = 0x3f48_47a0;

pub const K_SELECTOR_SUPPORTED: i32 = 1;
pub const K_ENGINE_VERSION: i32 = 2;
pub const K_RESET_REQUEST: i32 = 3;
pub const K_BUFFER_SIZE_CHANGE: i32 = 4;
pub const K_RESYNC_REQUEST: i32 = 5;
pub const K_LATENCIES_CHANGED: i32 = 6;
pub const K_SUPPORTS_TIME_INFO: i32 = 7;
pub const K_OVERLOAD: i32 = 15;

pub fn ok(e: AsioError) -> bool {
    e == ASE_OK || e == ASE_SUCCESS
}

#[repr(C)]
pub struct IAsio {
    pub vtbl: *const IAsioVtbl,
}

type This = *mut IAsio;

#[repr(C)]
pub struct IAsioVtbl {
    pub query_interface: unsafe extern "system" fn(This, *const GUID, *mut *mut c_void) -> HRESULT,
    pub add_ref: unsafe extern "system" fn(This) -> u32,
    pub release: unsafe extern "system" fn(This) -> u32,
    pub init: unsafe extern "system" fn(This, *mut c_void) -> i32,
    pub get_driver_name: unsafe extern "system" fn(This, *mut u8),
    pub get_driver_version: unsafe extern "system" fn(This) -> i32,
    pub get_error_message: unsafe extern "system" fn(This, *mut u8),
    pub start: unsafe extern "system" fn(This) -> AsioError,
    pub stop: unsafe extern "system" fn(This) -> AsioError,
    pub get_channels: unsafe extern "system" fn(This, *mut i32, *mut i32) -> AsioError,
    pub get_latencies: unsafe extern "system" fn(This, *mut i32, *mut i32) -> AsioError,
    pub get_buffer_size: unsafe extern "system" fn(This, *mut i32, *mut i32, *mut i32, *mut i32) -> AsioError,
    pub can_sample_rate: unsafe extern "system" fn(This, f64) -> AsioError,
    pub get_sample_rate: unsafe extern "system" fn(This, *mut f64) -> AsioError,
    pub set_sample_rate: unsafe extern "system" fn(This, f64) -> AsioError,
    pub get_clock_sources: unsafe extern "system" fn(This, *mut c_void, *mut i32) -> AsioError,
    pub set_clock_source: unsafe extern "system" fn(This, i32) -> AsioError,
    pub get_sample_position: unsafe extern "system" fn(This, *mut c_void, *mut c_void) -> AsioError,
    pub get_channel_info: unsafe extern "system" fn(This, *mut AsioChannelInfo) -> AsioError,
    pub create_buffers:
        unsafe extern "system" fn(This, *mut AsioBufferInfo, i32, i32, *const AsioCallbacks) -> AsioError,
    pub dispose_buffers: unsafe extern "system" fn(This) -> AsioError,
    pub control_panel: unsafe extern "system" fn(This) -> AsioError,
    pub future: unsafe extern "system" fn(This, i32, *mut c_void) -> AsioError,
    pub output_ready: unsafe extern "system" fn(This) -> AsioError,
}

#[repr(C)]
pub struct AsioChannelInfo {
    pub channel: i32,
    pub is_input: i32,
    pub is_active: i32,
    pub channel_group: i32,
    pub sample_type: i32,
    pub name: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AsioBufferInfo {
    pub is_input: i32,
    pub channel_num: i32,
    pub buffers: [*mut c_void; 2],
}

#[repr(C)]
pub struct AsioCallbacks {
    pub buffer_switch: unsafe extern "C" fn(i32, i32),
    pub sample_rate_did_change: unsafe extern "C" fn(f64),
    pub asio_message: unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32,
    pub buffer_switch_time_info: unsafe extern "C" fn(*mut c_void, i32, i32) -> *mut c_void,
}

#[link(name = "ole32")]
extern "system" {
    // Своё объявление: у драйверов ASIO IID совпадает с CLSID, обёртка windows-rs так не умеет.
    pub fn CoCreateInstance(
        rclsid: *const GUID,
        outer: *mut c_void,
        context: u32,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT;
}

pub const CLSCTX_INPROC_SERVER: u32 = 1;
