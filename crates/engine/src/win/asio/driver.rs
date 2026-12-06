use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::CLSIDFromString;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

use super::sys::*;
use crate::error::EngineError;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open_root() -> Option<Key> {
    let path = wide("SOFTWARE\\ASIO");
    let mut key = HKEY::default();
    let r = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(path.as_ptr()), 0, KEY_READ, &mut key) };
    (r == ERROR_SUCCESS).then_some(Key(key))
}

fn read_string(root: &Key, sub: &str, value: &str) -> Option<String> {
    let (sub, value) = (wide(sub), wide(value));
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            root.0,
            PCWSTR(sub.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Имена драйверов ASIO из реестра (HKLM\SOFTWARE\ASIO), как их показывают все DAW.
pub fn list_drivers() -> Vec<String> {
    let Some(root) = open_root() else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0.. {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(root.0, i, PWSTR(name.as_mut_ptr()), &mut len, None, PWSTR::null(), None, None)
        };
        if r != ERROR_SUCCESS {
            break;
        }
        let name = String::from_utf16_lossy(&name[..len as usize]);
        if read_string(&root, &name, "CLSID").is_some() {
            out.push(name);
        }
    }
    out.sort_by_key(|n| n.to_lowercase());
    out
}

fn c_string(buf: &[u8]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..len]).trim().to_string()
}

/// Загруженный драйвер. Живёт и вызывается только в потоке, который его создал (STA).
pub(crate) struct Driver {
    ptr: NonNull<IAsio>,
    pub name: String,
}

pub(crate) struct ChannelInfo {
    pub name: String,
    pub sample_type: i32,
}

pub(crate) struct BufferSizes {
    pub min: i32,
    pub max: i32,
    pub preferred: i32,
    pub granularity: i32,
}

impl Driver {
    pub fn load(name: &str) -> Result<Driver, EngineError> {
        let not_found = || EngineError::Asio(format!("драйвер «{name}» не найден — переустанови драйвер звуковой карты"));
        let root = open_root().ok_or_else(not_found)?;
        let clsid_text = read_string(&root, name, "CLSID").ok_or_else(not_found)?;
        let clsid_w = wide(&clsid_text);
        let clsid: GUID = unsafe { CLSIDFromString(PCWSTR(clsid_w.as_ptr())) }.map_err(|_| not_found())?;
        let mut raw: *mut c_void = null_mut();
        let hr = unsafe { CoCreateInstance(&clsid, null_mut(), CLSCTX_INPROC_SERVER, &clsid, &mut raw) };
        let ptr = NonNull::new(raw as *mut IAsio)
            .filter(|_| hr.is_ok())
            .ok_or_else(|| EngineError::Asio(format!("не удалось загрузить драйвер «{name}» (код 0x{:08X})", hr.0 as u32)))?;
        Ok(Driver { ptr, name: name.to_string() })
    }

    pub fn raw(&self) -> *mut IAsio {
        self.ptr.as_ptr()
    }

    fn vt(&self) -> &IAsioVtbl {
        unsafe { &*(*self.ptr.as_ptr()).vtbl }
    }

    pub fn init(&self) -> Result<(), EngineError> {
        let hwnd = unsafe { GetDesktopWindow() };
        if unsafe { (self.vt().init)(self.raw(), hwnd.0) } != 0 {
            return Ok(());
        }
        let msg = self.error_message();
        Err(EngineError::Asio(if msg.is_empty() {
            format!("«{}» не запустился — проверь, что карта подключена и не занята другой программой", self.name)
        } else {
            format!("«{}» не запустился: {msg}", self.name)
        }))
    }

    pub fn error_message(&self) -> String {
        let mut buf = [0u8; 256];
        unsafe { (self.vt().get_error_message)(self.raw(), buf.as_mut_ptr()) };
        c_string(&buf)
    }

    fn check(&self, e: AsioError, what: &str) -> Result<(), EngineError> {
        if ok(e) {
            Ok(())
        } else {
            let msg = self.error_message();
            Err(EngineError::Asio(format!("«{}»: {what} — ошибка {e}{}", self.name, if msg.is_empty() { String::new() } else { format!(" ({msg})") })))
        }
    }

    pub fn channels(&self) -> Result<(i32, i32), EngineError> {
        let (mut i, mut o) = (0, 0);
        self.check(unsafe { (self.vt().get_channels)(self.raw(), &mut i, &mut o) }, "каналы")?;
        Ok((i, o))
    }

    pub fn buffer_sizes(&self) -> Result<BufferSizes, EngineError> {
        let mut b = BufferSizes { min: 0, max: 0, preferred: 0, granularity: 0 };
        let e = unsafe {
            (self.vt().get_buffer_size)(self.raw(), &mut b.min, &mut b.max, &mut b.preferred, &mut b.granularity)
        };
        self.check(e, "размер буфера")?;
        Ok(b)
    }

    pub fn sample_rate(&self) -> Result<f64, EngineError> {
        let mut r = 0.0;
        self.check(unsafe { (self.vt().get_sample_rate)(self.raw(), &mut r) }, "частота")?;
        Ok(r)
    }

    pub fn set_sample_rate(&self, r: f64) -> bool {
        unsafe { ok((self.vt().can_sample_rate)(self.raw(), r)) && ok((self.vt().set_sample_rate)(self.raw(), r)) }
    }

    pub fn channel_info(&self, channel: i32, input: bool) -> Option<ChannelInfo> {
        let mut info = AsioChannelInfo {
            channel,
            is_input: input as i32,
            is_active: 0,
            channel_group: 0,
            sample_type: -1,
            name: [0; 32],
        };
        let e = unsafe { (self.vt().get_channel_info)(self.raw(), &mut info) };
        ok(e).then(|| ChannelInfo { name: c_string(&info.name), sample_type: info.sample_type })
    }

    pub fn create_buffers(&self, infos: &mut [AsioBufferInfo], frames: i32, cb: &'static AsioCallbacks) -> Result<(), EngineError> {
        let e = unsafe { (self.vt().create_buffers)(self.raw(), infos.as_mut_ptr(), infos.len() as i32, frames, cb) };
        self.check(e, "создание буферов")
    }

    pub fn dispose_buffers(&self) {
        unsafe { (self.vt().dispose_buffers)(self.raw()) };
    }

    pub fn latencies(&self) -> Option<(i32, i32)> {
        let (mut i, mut o) = (0, 0);
        ok(unsafe { (self.vt().get_latencies)(self.raw(), &mut i, &mut o) }).then_some((i, o))
    }

    pub fn output_ready(&self) -> bool {
        ok(unsafe { (self.vt().output_ready)(self.raw()) })
    }

    pub fn start(&self) -> Result<(), EngineError> {
        self.check(unsafe { (self.vt().start)(self.raw()) }, "запуск")
    }

    pub fn stop(&self) {
        unsafe { (self.vt().stop)(self.raw()) };
    }

    pub fn control_panel(&self) {
        unsafe { (self.vt().control_panel)(self.raw()) };
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        unsafe { (self.vt().release)(self.raw()) };
    }
}
