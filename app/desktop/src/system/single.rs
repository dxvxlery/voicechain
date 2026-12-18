//! One running copy: a second start only brings the first one's window up and exits.

use std::sync::atomic::{AtomicBool, Ordering};

static SHOW: AtomicBool = AtomicBool::new(false);

/// True when another instance asked for its window since the last call.
pub fn take_show_request() -> bool {
    SHOW.swap(false, Ordering::Relaxed)
}

#[cfg(windows)]
mod imp {
    use super::{Ordering, SHOW};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const MUTEX: &str = "Local\\VoiceChain.Instance";
    const EVENT: &str = "Local\\VoiceChain.Show";

    /// Returns false when VoiceChain already runs (its window is asked to show).
    pub fn acquire() -> bool {
        let name = wide(MUTEX);
        // The handle stays open for the life of the process: that is the lock.
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if mutex.is_null() {
            return true;
        }
        let event_name = wide(EVENT);
        if exists {
            let ev = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr()) };
            if !ev.is_null() {
                unsafe { SetEvent(ev) };
            }
            return false;
        }
        let ev = unsafe { CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr()) };
        if !ev.is_null() {
            let ev = ev as usize;
            let _ = std::thread::Builder::new().name("vc-instance".into()).spawn(move || loop {
                if unsafe { WaitForSingleObject(ev as _, INFINITE) } != WAIT_OBJECT_0 {
                    break;
                }
                SHOW.store(true, Ordering::Relaxed);
            });
        }
        true
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn acquire() -> bool {
        true
    }
}

pub use imp::acquire;
