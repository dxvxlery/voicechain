use std::ffi::c_void;

use windows::core::Interface;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioClient3, IMMDevice, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED,
    AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

use super::devices::device_id;
use super::{audio_err, os_err, Event};
use crate::convert::{extensible, parse_format, wave_format_len, SampleKind, StreamFormat};
use crate::error::EngineError;
use crate::types::ShareMode;

const HNS_PER_SEC: i64 = 10_000_000;

pub(crate) struct Stream {
    pub client: IAudioClient,
    pub format: StreamFormat,
    pub buffer_frames: u32,
    pub period_frames: u32,
    pub exclusive: bool,
    pub event: Event,
    pub name: String,
    pub id: String,
}

struct MixFormat(*mut WAVEFORMATEX);

impl MixFormat {
    fn get(client: &IAudioClient, name: &str) -> Result<Self, EngineError> {
        unsafe { client.GetMixFormat() }.map(MixFormat).map_err(audio_err(name, "GetMixFormat"))
    }

    fn ptr(&self) -> *const WAVEFORMATEX {
        self.0
    }

    fn parse(&self) -> Option<StreamFormat> {
        unsafe {
            let p = self.0 as *const u8;
            let tag = (p as *const u16).read_unaligned();
            parse_format(std::slice::from_raw_parts(p, wave_format_len(tag)))
        }
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as *const c_void)) };
    }
}

fn activate(dev: &IMMDevice, name: &str) -> Result<IAudioClient, EngineError> {
    unsafe { dev.Activate::<IAudioClient>(CLSCTX_ALL, None) }.map_err(audio_err(name, "Activate"))
}

pub(crate) fn mix_format_of(dev: &IMMDevice, name: &str) -> Option<StreamFormat> {
    let client = activate(dev, name).ok()?;
    MixFormat::get(&client, name).ok()?.parse()
}

pub(crate) fn open(
    dev: &IMMDevice,
    name: &str,
    mode: ShareMode,
    buffer_frames: u32,
) -> Result<Stream, EngineError> {
    let (client, format, period_frames, exclusive) = match mode {
        ShareMode::Shared => open_shared(dev, name)?,
        ShareMode::Exclusive => open_exclusive(dev, name, buffer_frames)?,
    };
    let event = Event::new(false).map_err(os_err("CreateEventW"))?;
    unsafe { client.SetEventHandle(event.0) }.map_err(audio_err(name, "SetEventHandle"))?;
    let buffer = unsafe { client.GetBufferSize() }.map_err(audio_err(name, "GetBufferSize"))?;
    Ok(Stream {
        client,
        format,
        buffer_frames: buffer,
        period_frames: if exclusive { buffer } else { period_frames.min(buffer).max(1) },
        exclusive,
        event,
        name: name.to_string(),
        id: device_id(dev).unwrap_or_default(),
    })
}

fn open_shared(dev: &IMMDevice, name: &str) -> Result<(IAudioClient, StreamFormat, u32, bool), EngineError> {
    let client = activate(dev, name)?;
    let mix = MixFormat::get(&client, name)?;
    let format = mix.parse().ok_or_else(|| EngineError::FormatUnsupported(name.to_string()))?;

    if let Ok(c3) = client.cast::<IAudioClient3>() {
        let (mut def, mut fund, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
        let got = unsafe { c3.GetSharedModeEnginePeriod(mix.ptr(), &mut def, &mut fund, &mut min, &mut max) };
        if got.is_ok() && min > 0 {
            let init = unsafe {
                c3.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, mix.ptr(), None)
            };
            if init.is_ok() {
                return Ok((client, format, min, false));
            }
        }
    }

    // После неудачного InitializeSharedAudioStream клиент нельзя инициализировать повторно — нужен новый.
    let client = activate(dev, name)?;
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            HNS_PER_SEC / 100,
            0,
            mix.ptr(),
            None,
        )
    }
    .map_err(audio_err(name, "Initialize(shared)"))?;
    let mut def = 0i64;
    let _ = unsafe { client.GetDevicePeriod(Some(&mut def as *mut i64), None) };
    let period = ((def.max(1) as f64 * format.rate as f64) / HNS_PER_SEC as f64).round() as u32;
    Ok((client, format, period.max(1), false))
}

fn open_exclusive(
    dev: &IMMDevice,
    name: &str,
    buffer_frames: u32,
) -> Result<(IAudioClient, StreamFormat, u32, bool), EngineError> {
    let probe = activate(dev, name)?;
    let mix = MixFormat::get(&probe, name)?
        .parse()
        .ok_or_else(|| EngineError::FormatUnsupported(name.to_string()))?;
    let rate = mix.rate;

    let candidates = [
        (SampleKind::F32, 32u16),
        (SampleKind::I32, 32),
        (SampleKind::I32, 24),
        (SampleKind::I16, 16),
    ];
    let mut chosen = None;
    let mut not_allowed = false;
    for (kind, valid) in candidates {
        let buf = extensible(kind, valid, mix.channels, rate);
        let hr = unsafe {
            probe.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, buf.0.as_ptr() as *const WAVEFORMATEX, None)
        };
        if hr == S_OK {
            chosen = Some(buf);
            break;
        }
        if hr == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
            not_allowed = true;
        }
    }
    let Some(wave) = chosen else {
        return Err(if not_allowed {
            EngineError::ExclusiveNotAllowed(name.to_string())
        } else {
            EngineError::FormatUnsupported(name.to_string())
        });
    };
    let format = parse_format(&wave.0).ok_or_else(|| EngineError::FormatUnsupported(name.to_string()))?;

    let (mut def, mut min) = (0i64, 0i64);
    unsafe { probe.GetDevicePeriod(Some(&mut def as *mut i64), Some(&mut min as *mut i64)) }
        .map_err(audio_err(name, "GetDevicePeriod"))?;
    drop(probe);
    let wanted = (buffer_frames.max(16) as i64 * HNS_PER_SEC + rate as i64 - 1) / rate as i64;
    let mut period = wanted.max(min);

    for attempt in 0..2 {
        let client = activate(dev, name)?;
        let init = unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                period,
                period,
                wave.0.as_ptr() as *const WAVEFORMATEX,
                None,
            )
        };
        match init {
            Ok(()) => {
                let frames = unsafe { client.GetBufferSize() }.map_err(audio_err(name, "GetBufferSize"))?;
                return Ok((client, format, frames, true));
            }
            Err(e) if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED && attempt == 0 => {
                let frames = unsafe { client.GetBufferSize() }.map_err(audio_err(name, "GetBufferSize"))?;
                period = (HNS_PER_SEC as f64 * frames as f64 / rate as f64 + 0.5) as i64;
            }
            Err(e) => return Err(audio_err(name, "Initialize(exclusive)")(e)),
        }
    }
    Err(EngineError::FormatUnsupported(name.to_string()))
}
