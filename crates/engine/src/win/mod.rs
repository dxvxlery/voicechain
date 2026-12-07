pub(crate) mod asio;
pub(crate) mod capture;
pub(crate) mod devices;
pub(crate) mod notify;
pub(crate) mod pipeline;
pub(crate) mod render;
pub(crate) mod stream;

use std::sync::mpsc::Sender;

use windows::core::{w, HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED,
    AUDCLNT_E_UNSUPPORTED_FORMAT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority, CreateEventW, SetEvent,
    WaitForMultipleObjects, AVRT_PRIORITY, AVRT_PRIORITY_CRITICAL, AVRT_PRIORITY_HIGH,
};

use crate::engine::Shared;
use crate::error::EngineError;
use crate::types::{DeviceRole, EngineEvent};

pub(crate) const MAX_BLOCK: usize = 512;

pub(crate) struct ComScope(bool);

impl ComScope {
    pub fn mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        ComScope(hr.is_ok())
    }

    /// Драйверы ASIO — STA-объекты: создавать и вызывать их нужно из одного потока.
    pub fn sta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        ComScope(hr.is_ok())
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) struct Event(pub HANDLE);

// Хэндл события ядра можно ждать и сигналить из любого потока.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    pub fn new(manual_reset: bool) -> windows::core::Result<Self> {
        unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }.map(Event)
    }

    pub fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) enum Wake {
    Stop,
    Ready,
    Timeout,
    /// Устройство молчит ~2 с подряд: поток завис.
    Stalled,
    Failed,
}

const WAIT_MS: u32 = 500;
const STALL_WAITS: u32 = 4;

/// Ждёт остановки или события потока. `misses` — счётчик пустых ожиданий подряд между вызовами.
pub(crate) fn wait(stop: &Event, ready: &Event, misses: &mut u32) -> Wake {
    let handles = [stop.0, ready.0];
    let r = unsafe { WaitForMultipleObjects(&handles, false, WAIT_MS) };
    match r.0 {
        0 => Wake::Stop,
        1 => {
            *misses = 0;
            Wake::Ready
        }
        0x102 => {
            *misses += 1;
            if *misses >= STALL_WAITS {
                Wake::Stalled
            } else {
                Wake::Timeout
            }
        }
        _ => Wake::Failed,
    }
}

/// MMCSS "Pro Audio" registration of the current thread; reverted when dropped (thread exit).
pub(crate) struct Mmcss(Option<HANDLE>);

impl Mmcss {
    /// Capture and monitor: a late wake-up is an audible click on the user's own ears.
    pub fn critical() -> Self {
        Self::pro_audio(AVRT_PRIORITY_CRITICAL)
    }

    /// Cable: buffered more deeply, so it yields to capture and monitor.
    pub fn high() -> Self {
        Self::pro_audio(AVRT_PRIORITY_HIGH)
    }

    fn pro_audio(priority: AVRT_PRIORITY) -> Self {
        let mut index = 0u32;
        let h = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) }.ok();
        if let Some(h) = h {
            // Failure leaves the task's default (normal) priority, which still beats non-MMCSS threads.
            let _ = unsafe { AvSetMmThreadPriority(h, priority) };
        }
        Mmcss(h)
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        if let Some(h) = self.0 {
            let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
        }
    }
}

pub(crate) fn map_hr(hr: HRESULT, name: &str, context: &'static str) -> EngineError {
    let name = name.to_string();
    if hr == AUDCLNT_E_DEVICE_IN_USE {
        EngineError::DeviceBusy(name)
    } else if hr == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
        EngineError::ExclusiveNotAllowed(name)
    } else if hr == AUDCLNT_E_UNSUPPORTED_FORMAT {
        EngineError::FormatUnsupported(name)
    } else if hr == AUDCLNT_E_DEVICE_INVALIDATED {
        EngineError::Disconnected(name)
    } else {
        EngineError::Os { context, code: hr.0 }
    }
}

pub(crate) fn audio_err<'a>(
    name: &'a str,
    context: &'static str,
) -> impl Fn(windows::core::Error) -> EngineError + 'a {
    move |e| map_hr(e.code(), name, context)
}

pub(crate) fn os_err(context: &'static str) -> impl Fn(windows::core::Error) -> EngineError {
    move |e| EngineError::Os { context, code: e.code().0 }
}

pub(crate) fn report_stream_failure(
    shared: &Shared,
    events: &Sender<EngineEvent>,
    role: DeviceRole,
    name: &str,
    e: windows::core::Error,
    context: &'static str,
) {
    if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
        shared.report_lost(role, name, events);
    } else {
        shared.report(role, map_hr(e.code(), name, context), events);
    }
}
