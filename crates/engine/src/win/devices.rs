use windows::core::PCWSTR;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

use super::stream::mix_format_of;
use super::{os_err, ComScope};
use crate::error::EngineError;
use crate::types::DeviceInfo;

pub(crate) fn enumerator() -> Result<IMMDeviceEnumerator, EngineError> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(os_err("CoCreateInstance(MMDeviceEnumerator)"))
}

pub(crate) fn device_id(d: &IMMDevice) -> Option<String> {
    unsafe {
        let p = d.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub(crate) fn friendly_name(d: &IMMDevice) -> String {
    unsafe { d.OpenPropertyStore(STGM_READ) }
        .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) })
        .map(|v| v.to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Неизвестное устройство".to_string())
}

pub(crate) fn find_device(
    en: &IMMDeviceEnumerator,
    flow: EDataFlow,
    id: Option<&str>,
) -> Result<IMMDevice, EngineError> {
    match id {
        Some(id) => {
            let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
            let dev = unsafe { en.GetDevice(PCWSTR(wide.as_ptr())) }
                .map_err(|_| EngineError::DeviceNotFound("выбранное устройство".to_string()))?;
            let active = unsafe { dev.GetState() }.map(|s| s == DEVICE_STATE_ACTIVE).unwrap_or(false);
            if active {
                Ok(dev)
            } else {
                Err(EngineError::DeviceNotFound(friendly_name(&dev)))
            }
        }
        None => unsafe { en.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(|_| {
            EngineError::DeviceNotFound(
                if flow == eCapture { "микрофон по умолчанию" } else { "выход по умолчанию" }.to_string(),
            )
        }),
    }
}

fn list(flow: EDataFlow) -> Result<Vec<DeviceInfo>, EngineError> {
    let en = enumerator()?;
    let default_id = unsafe { en.GetDefaultAudioEndpoint(flow, eConsole) }
        .ok()
        .and_then(|d| device_id(&d));
    let col = unsafe { en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }
        .map_err(os_err("EnumAudioEndpoints"))?;
    let count = unsafe { col.GetCount() }.map_err(os_err("IMMDeviceCollection::GetCount"))?;
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Ok(dev) = (unsafe { col.Item(i) }) else { continue };
        let Some(id) = device_id(&dev) else { continue };
        let name = friendly_name(&dev);
        let (channels, sample_rate) = mix_format_of(&dev, &name)
            .map(|f| (f.channels, f.rate))
            .unwrap_or((2, 48_000));
        out.push(DeviceInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            id,
            name,
            channels,
            sample_rate,
        });
    }
    Ok(out)
}

fn in_mta<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, EngineError> + Send + 'static,
) -> Result<T, EngineError> {
    std::thread::spawn(move || {
        let _com = ComScope::mta();
        f()
    })
    .join()
    .unwrap_or(Err(EngineError::Os { context: "enumerate devices", code: -1 }))
}

pub fn list_inputs() -> Result<Vec<DeviceInfo>, EngineError> {
    in_mta(|| list(eCapture))
}

pub fn list_outputs() -> Result<Vec<DeviceInfo>, EngineError> {
    in_mta(|| list(eRender))
}

pub fn find_virtual_cable() -> Option<DeviceInfo> {
    list_outputs().ok()?.into_iter().find(|d| d.name.contains("CABLE Input"))
}
