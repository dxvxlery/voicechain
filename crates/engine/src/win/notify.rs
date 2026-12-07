use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, ERole, IMMNotificationClient, IMMNotificationClient_Impl, DEVICE_STATE,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};

use super::devices::enumerator;
use super::{ComScope, Event};
use crate::engine::{Shared, StreamInfo};
use crate::types::{DeviceRole, EngineEvent};

/// Устройство, на котором работает движок.
pub(crate) struct Watched {
    role: DeviceRole,
    id: String,
    name: String,
}

impl Watched {
    pub fn new(role: DeviceRole, info: StreamInfo) -> Self {
        Self { role, id: info.id, name: info.name }
    }
}

#[implement(IMMNotificationClient)]
struct Notifier {
    watched: Vec<Watched>,
    /// Роли, открытые как «устройство по умолчанию»: при смене умолчания движок перезапускается.
    follow: Vec<DeviceRole>,
    reset_sent: AtomicBool,
    tx: Mutex<Sender<EngineEvent>>,
    shared: Arc<Shared>,
}

impl Notifier {
    fn find(&self, id: &PCWSTR) -> Option<&Watched> {
        let id = unsafe { id.to_string() }.ok()?;
        self.watched.iter().find(|w| w.id.eq_ignore_ascii_case(&id))
    }

    fn send(&self, ev: EngineEvent) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(ev);
        }
    }

    fn lost(&self, w: &Watched) {
        if let Ok(tx) = self.tx.lock() {
            self.shared.report_lost(w.role, &w.name, &tx);
        }
    }

    fn changed(&self) {
        self.send(EngineEvent::DevicesChanged);
    }

    fn default_changed(&self, flow: EDataFlow, id: &PCWSTR) {
        let role = if flow == eCapture {
            DeviceRole::Input
        } else if flow == eRender {
            DeviceRole::Monitor
        } else {
            return;
        };
        if !self.follow.contains(&role) {
            return;
        }
        let new_id = if id.is_null() { String::new() } else { unsafe { id.to_string() }.unwrap_or_default() };
        let same = self.watched.iter().any(|w| w.role == role && w.id.eq_ignore_ascii_case(&new_id));
        if !same && !self.reset_sent.swap(true, Relaxed) {
            self.send(EngineEvent::Reset);
        }
    }
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        match self.find(id) {
            Some(w) if state != DEVICE_STATE_ACTIVE => self.lost(w),
            _ => self.changed(),
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        self.changed();
        Ok(())
    }

    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        match self.find(id) {
            Some(w) => self.lost(w),
            None => self.changed(),
        }
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, id: &PCWSTR) -> windows::core::Result<()> {
        if role == eConsole {
            self.default_changed(flow, id);
            self.changed();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

pub(crate) fn run(
    watched: Vec<Watched>,
    follow: Vec<DeviceRole>,
    tx: Sender<EngineEvent>,
    shared: Arc<Shared>,
    stop: Arc<Event>,
) {
    let _com = ComScope::mta();
    let Ok(en) = enumerator() else { return };
    let notifier = Notifier { watched, follow, reset_sent: AtomicBool::new(false), tx: Mutex::new(tx), shared };
    let client: IMMNotificationClient = notifier.into();
    if unsafe { en.RegisterEndpointNotificationCallback(&client) }.is_err() {
        return;
    }
    let _ = unsafe { WaitForSingleObject(stop.0, INFINITE) };
    let _ = unsafe { en.UnregisterEndpointNotificationCallback(&client) };
}
