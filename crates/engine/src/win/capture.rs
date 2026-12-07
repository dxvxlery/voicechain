use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::time::Instant;

use windows::Win32::Media::Audio::{
    eCapture, IAudioCaptureClient, AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
};

use super::devices::{enumerator, find_device, friendly_name};
use super::pipeline::{FrontEnd, Outputs};
use super::stream::{open, Stream};
use super::{audio_err, map_hr, report_stream_failure, wait, ComScope, Event, Mmcss, Wake};
use crate::controls::Controls;
use crate::convert::to_mono;
use crate::engine::{Shared, StreamInfo};
use crate::error::EngineError;
use crate::types::{DeviceRole, EngineEvent, Processor, ShareMode};

pub(crate) struct CaptureSetup {
    pub device_id: Option<String>,
    pub channel: Option<u16>,
    pub mode: ShareMode,
    pub buffer_frames: u32,
    pub processor: Box<dyn Processor>,
    pub controls: Arc<Controls>,
    pub shared: Arc<Shared>,
    pub events: Sender<EngineEvent>,
    pub stop: Arc<Event>,
    pub init: SyncSender<Result<StreamInfo, EngineError>>,
    pub wiring: Receiver<Option<Outputs>>,
}

fn open_capture(
    device_id: Option<&str>,
    mode: ShareMode,
    buffer_frames: u32,
) -> Result<(Stream, IAudioCaptureClient), EngineError> {
    let en = enumerator()?;
    let dev = find_device(&en, eCapture, device_id)?;
    let name = friendly_name(&dev);
    let st = open(&dev, &name, mode, buffer_frames)?;
    let cap = unsafe { st.client.GetService::<IAudioCaptureClient>() }.map_err(audio_err(&name, "GetService(capture)"))?;
    Ok((st, cap))
}

pub(crate) fn run(setup: CaptureSetup) {
    let _com = ComScope::mta();
    crate::fpu::denormals_off();
    let CaptureSetup {
        device_id,
        channel,
        mode,
        buffer_frames,
        processor,
        controls,
        shared,
        events,
        stop,
        init,
        wiring,
    } = setup;

    let (st, cap) = match open_capture(device_id.as_deref(), mode, buffer_frames) {
        Ok(v) => v,
        Err(e) => {
            let _ = init.send(Err(e));
            return;
        }
    };
    let rate = st.format.rate;
    let info = StreamInfo {
        id: st.id.clone(),
        name: st.name.clone(),
        rate,
        period: st.period_frames,
        latency: st.period_frames,
        target_fill: 0,
    };
    if init.send(Ok(info)).is_err() {
        return;
    }
    let Ok(Some(outputs)) = wiring.recv() else {
        return;
    };
    let mut front = FrontEnd::new(processor, controls, shared.clone(), rate, outputs);

    let align = st.format.block_align as usize;
    let mut mono = vec![0.0f32; (st.buffer_frames as usize).max(4096)];
    let period_s = st.period_frames.max(1) as f32 / rate as f32;
    let mut load = 0.0f32;
    let mut first_packet = true;
    let discontinuity = AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32;
    let silent = AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
    let mut misses = 0u32;

    let _mmcss = Mmcss::critical();
    if let Err(e) = unsafe { st.client.Start() } {
        shared.report(DeviceRole::Input, map_hr(e.code(), &st.name, "Start(capture)"), &events);
        return;
    }

    'run: loop {
        match wait(&stop, &st.event, &mut misses) {
            Wake::Stop => break,
            Wake::Timeout => continue,
            Wake::Stalled => {
                shared.report(DeviceRole::Input, EngineError::Stalled(st.name.clone()), &events);
                break;
            }
            Wake::Failed => {
                let e = EngineError::Os { context: "WaitForMultipleObjects", code: -1 };
                shared.report(DeviceRole::Input, e, &events);
                break;
            }
            Wake::Ready => {}
        }
        let started = Instant::now();
        loop {
            let packet = match unsafe { cap.GetNextPacketSize() } {
                Ok(n) => n,
                Err(e) => {
                    report_stream_failure(&shared, &events, DeviceRole::Input, &st.name, e, "GetNextPacketSize");
                    break 'run;
                }
            };
            if packet == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if let Err(e) = unsafe { cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None) } {
                report_stream_failure(&shared, &events, DeviceRole::Input, &st.name, e, "GetBuffer(capture)");
                break 'run;
            }
            let n = (frames as usize).min(mono.len());
            if flags & discontinuity != 0 && !first_packet {
                shared.meters.add_xrun();
            }
            first_packet = false;
            if flags & silent != 0 || data.is_null() {
                mono[..n].fill(0.0);
            } else {
                let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, n * align) };
                to_mono(&st.format, bytes, channel, &mut mono[..n]);
            }
            let _ = unsafe { cap.ReleaseBuffer(frames) };
            front.process(&mut mono[..n], None);
        }
        let l = started.elapsed().as_secs_f32() / period_s;
        load += (l - load) * 0.1;
        shared.meters.set_load(load, l);
    }

    let _ = unsafe { st.client.Stop() };
}
