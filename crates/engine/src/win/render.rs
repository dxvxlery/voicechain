use std::sync::mpsc::{Sender, SyncSender};
use std::sync::Arc;

use voicechain_bridge::{Consumer, DriftResampler};
use windows::Win32::Media::Audio::{eRender, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT};

use super::devices::{enumerator, find_device, friendly_name};
use super::stream::{open, Stream};
use super::{audio_err, map_hr, report_stream_failure, wait, ComScope, Event, Mmcss, Wake};
use crate::controls::Controls;
use crate::convert::{db_to_lin, from_mono, peak, soft_clip, GainRamp};
use crate::engine::{Shared, StreamInfo};
use crate::error::EngineError;
use crate::types::{DeviceRole, EngineEvent, ShareMode};

pub(crate) struct RenderSetup {
    pub role: DeviceRole,
    pub device_id: Option<String>,
    pub mode: ShareMode,
    pub buffer_frames: u32,
    pub in_rate: u32,
    pub in_period: u32,
    pub consumer: Consumer,
    pub controls: Arc<Controls>,
    pub shared: Arc<Shared>,
    pub events: Sender<EngineEvent>,
    pub stop: Arc<Event>,
    pub init: SyncSender<Result<StreamInfo, EngineError>>,
}

fn open_render(
    device_id: Option<&str>,
    mode: ShareMode,
    buffer_frames: u32,
) -> Result<(Stream, IAudioRenderClient), EngineError> {
    let en = enumerator()?;
    let dev = find_device(&en, eRender, device_id)?;
    let name = friendly_name(&dev);
    let st = open(&dev, &name, mode, buffer_frames)?;
    let rc = unsafe { st.client.GetService::<IAudioRenderClient>() }.map_err(audio_err(&name, "GetService(render)"))?;
    Ok((st, rc))
}

fn target_fill(role: DeviceRole, in_rate: u32, in_period: u32, out_rate: u32, out_period: u32) -> usize {
    let pull = (out_period as u64 * in_rate as u64).div_ceil(out_rate.max(1) as u64) as usize;
    let base = (in_period as usize).max(pull);
    match role {
        DeviceRole::Cable => base.max(in_rate as usize / 100) + in_period as usize,
        _ => base + 32,
    }
}

pub(crate) fn run(setup: RenderSetup) {
    let _com = ComScope::mta();
    let RenderSetup {
        role,
        device_id,
        mode,
        buffer_frames,
        in_rate,
        in_period,
        mut consumer,
        controls,
        shared,
        events,
        stop,
        init,
    } = setup;

    let (st, rc) = match open_render(device_id.as_deref(), mode, buffer_frames) {
        Ok(v) => v,
        Err(e) => {
            let _ = init.send(Err(e));
            return;
        }
    };
    let out_rate = st.format.rate;
    let fill = target_fill(role, in_rate, in_period, out_rate, st.period_frames);
    let info = StreamInfo { id: st.id.clone(), rate: out_rate, period: st.period_frames, target_fill: fill };
    if init.send(Ok(info)).is_err() {
        return;
    }

    let mut resampler = DriftResampler::new(in_rate, out_rate, fill);
    let align = st.format.block_align as usize;
    let mut mono = vec![0.0f32; st.buffer_frames as usize];
    let mut gain = GainRamp::new(0.0);
    let mut primed = false;

    unsafe {
        if rc.GetBuffer(st.buffer_frames).is_ok() {
            let _ = rc.ReleaseBuffer(st.buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
        }
    }

    let _mmcss = Mmcss::pro_audio();
    if let Err(e) = unsafe { st.client.Start() } {
        let _ = events.send(EngineEvent::Error(map_hr(e.code(), &st.name, "Start(render)")));
        return;
    }

    loop {
        match wait(&stop, &st.event, 2000) {
            Wake::Stop => break,
            Wake::Timeout => continue,
            Wake::Failed => {
                let _ = events.send(EngineEvent::Error(EngineError::Os { context: "WaitForMultipleObjects", code: -1 }));
                break;
            }
            Wake::Ready => {}
        }

        let frames = if st.exclusive {
            st.buffer_frames
        } else {
            match unsafe { st.client.GetCurrentPadding() } {
                Ok(p) => st.buffer_frames.saturating_sub(p),
                Err(e) => {
                    report_stream_failure(&shared, &events, role, &st.name, e, "GetCurrentPadding");
                    break;
                }
            }
        };
        if frames == 0 {
            continue;
        }
        let data = match unsafe { rc.GetBuffer(frames) } {
            Ok(p) => p,
            Err(e) => {
                report_stream_failure(&shared, &events, role, &st.name, e, "GetBuffer(render)");
                break;
            }
        };

        let n = (frames as usize).min(mono.len());
        let out = &mut mono[..n];
        let stats = resampler.render(&mut consumer, out);
        if stats.underrun {
            if primed {
                shared.meters.add_xrun();
            }
        } else {
            primed = true;
        }

        let (enabled, gain_db) = match role {
            DeviceRole::Cable => (controls.cable_enabled() && !controls.cable_muted(), controls.cable_gain_db()),
            _ => (controls.monitor_enabled(), controls.monitor_gain_db()),
        };
        gain.apply(if enabled { db_to_lin(gain_db) } else { 0.0 }, out);
        if role == DeviceRole::Monitor {
            soft_clip(out);
        }
        let pk = peak(out);
        match role {
            DeviceRole::Cable => shared.meters.cable(pk),
            _ => shared.meters.monitor(pk),
        }

        if !data.is_null() {
            let bytes = unsafe { std::slice::from_raw_parts_mut(data, frames as usize * align) };
            from_mono(&st.format, out, bytes);
        }
        let _ = unsafe { rc.ReleaseBuffer(frames, 0) };
    }

    let _ = unsafe { st.client.Stop() };
}
