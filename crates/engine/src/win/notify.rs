use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use windows::core::{implement, PCWSTR};
use windows::Win32::Media::Audio::{
    eConsole, EDataFlow, ERole, IMMNotificationClient, IMMNotificationClient_Impl, DEVICE_STATE,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

use super::devices::enumerator;
use super::{ComScope, Event};
use crate::engine::Shared;
use crate::types::{DeviceRole, EngineEvent};

#[implement(IMMNotificationClient)]
struct Notifier {
    ids: Vec<(DeviceRole, String)>,
    tx: Mutex<Sender<EngineEvent>>,
    shared: Arc<Shared>,
}

impl Notifier {
    fn role_of(&self, id: &PCWSTR) -> Option<DeviceRole> {
        let id = unsafe { id.to_string() }.ok()?;
        self.ids.iter().find(|(_, d)| d.eq_ignore_ascii_case(&id)).map(|(r, _)| *r)
    }

    fn lost(&self, role: DeviceRole) {
        if let Ok(tx) = self.tx.lock() {
            self.shared.report_lost(role, &tx);
        }
    }

    fn changed(&self) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(EngineEvent::DevicesChanged);
        }
    }
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        match self.role_of(id) {
            Some(role) if state != DEVICE_STATE_ACTIVE => self.lost(role),
            _ => self.changed(),
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        self.changed();
        Ok(())
    }

    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        match self.role_of(id) {
            Some(role) => self.lost(role),
            None => self.changed(),
        }
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, _flow: EDataFlow, role: ERole, _id: &PCWSTR) -> windows::core::Result<()> {
        if role == eConsole {
            self.changed();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

pub(crate) fn run(ids: Vec<(DeviceRole, String)>, tx: Sender<EngineEvent>, shared: Arc<Shared>, stop: Arc<Event>) {
    let _com = ComScope::mta();
    let Ok(en) = enumerator() else { return };
    let client: IMMNotificationClient = Notifier { ids, tx: Mutex::new(tx), shared }.into();
    if unsafe { en.RegisterEndpointNotificationCallback(&client) }.is_err() {
        return;
    }
    let _ = unsafe { WaitForSingleObject(stop.0, INFINITE) };
    let _ = unsafe { en.UnregisterEndpointNotificationCallback(&client) };
}
