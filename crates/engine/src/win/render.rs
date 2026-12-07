use std::sync::mpsc::{Sender, SyncSender};
use std::sync::Arc;

use voicechain_bridge::{Consumer, DriftResampler, RenderStats, INTERP_DELAY};
use voicechain_dsp::{Limiter, LimiterParams, Lookahead, Module};
use windows::Win32::Media::Audio::{eRender, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT};

use super::devices::{enumerator, find_device, friendly_name};
use super::stream::{open, Stream};
use super::{audio_err, map_hr, report_stream_failure, wait, ComScope, Event, Mmcss, Wake};
use crate::controls::Controls;
use crate::convert::{db_to_lin, from_mono, peak, soft_clip, GainRamp};
use crate::drift::{CableDrift, JitterTarget};
use crate::engine::{ms, Shared, StreamInfo};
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

/// Input frames one render period consumes.
fn pull_frames(in_rate: u32, out_rate: u32, out_period: u32) -> usize {
    (out_period as u64 * in_rate as u64).div_ceil(out_rate.max(1) as u64) as usize
}

/// Allowance for wake-up jitter between two threads: ~0.7 ms of time, not a share of the period,
/// so it stays right when the period shrinks to 2-3 ms.
fn jitter_margin(in_rate: u32) -> usize {
    (in_rate as usize * 7 / 10_000).max(32)
}

/// Fixed monitor target: one period of the slower side (blocks arrive whole) plus jitter allowance.
fn monitor_fill(in_rate: u32, in_period: u32, out_rate: u32, out_period: u32) -> usize {
    (in_period as usize).max(pull_frames(in_rate, out_rate, out_period)) + jitter_margin(in_rate)
}

/// Range of the adaptive cable target. The floor is the monitor's margin; the ceiling is the old
/// fixed cable margin (>= 10 ms + one input period), which is also where it starts.
fn cable_fill_range(in_rate: u32, in_period: u32, out_rate: u32, out_period: u32) -> (usize, usize) {
    let base = (in_period as usize).max(pull_frames(in_rate, out_rate, out_period));
    let min = base + jitter_margin(in_rate);
    let max = (base.max(in_rate as usize / 100) + in_period as usize).max(min);
    (min, max)
}

/// Safety limiter for the cable only: Discord adds 50-150 ms anyway, so 5 ms of lookahead is
/// cheap there, while the monitor path stays without it. Built here, outside the loop.
fn cable_limiter(rate: u32) -> Limiter {
    let mut l = Limiter::new(rate as f32);
    l.set_params(&LimiterParams { ceiling_db: -1.0, lookahead: Lookahead::FiveMs, ..Default::default() });
    l
}

enum Drift {
    Fixed(DriftResampler, usize),
    Adaptive(CableDrift),
}

impl Drift {
    fn render(&mut self, src: &mut Consumer, out: &mut [f32]) -> RenderStats {
        match self {
            Drift::Fixed(r, _) => r.render(src, out),
            Drift::Adaptive(r) => r.render(src, out),
        }
    }

    fn target(&self) -> usize {
        match self {
            Drift::Fixed(_, t) => *t,
            Drift::Adaptive(r) => r.target(),
        }
    }
}

pub(crate) fn run(setup: RenderSetup) {
    let _com = ComScope::mta();
    crate::fpu::denormals_off();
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
    let mut limiter = (role == DeviceRole::Cable).then(|| cable_limiter(out_rate));
    let mut resampler = match role {
        DeviceRole::Cable => {
            let (min, max) = cable_fill_range(in_rate, in_period, out_rate, st.period_frames);
            let pull = pull_frames(in_rate, out_rate, st.period_frames);
            Drift::Adaptive(CableDrift::new(in_rate, out_rate, JitterTarget::new(in_rate, pull, min, max)))
        }
        _ => {
            let fill = monitor_fill(in_rate, in_period, out_rate, st.period_frames);
            Drift::Fixed(DriftResampler::new(in_rate, out_rate, fill), fill)
        }
    };
    // We keep the endpoint buffer full, so a new sample waits the whole buffer, not one period.
    let out_latency = st.buffer_frames + limiter.as_ref().map_or(0, |l| l.latency_samples() as u32);
    let info = StreamInfo {
        id: st.id.clone(),
        name: st.name.clone(),
        rate: out_rate,
        period: st.period_frames,
        latency: out_latency,
        target_fill: resampler.target(),
    };
    if init.send(Ok(info)).is_err() {
        return;
    }

    let align = st.format.block_align as usize;
    let mut mono = vec![0.0f32; st.buffer_frames as usize];
    let mut gain = GainRamp::new(0.0);
    let mut primed = false;
    let mut misses = 0u32;

    unsafe {
        if rc.GetBuffer(st.buffer_frames).is_ok() {
            let _ = rc.ReleaseBuffer(st.buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
        }
    }

    let _mmcss = if role == DeviceRole::Cable { Mmcss::high() } else { Mmcss::critical() };
    if let Err(e) = unsafe { st.client.Start() } {
        shared.report(role, map_hr(e.code(), &st.name, "Start(render)"), &events);
        return;
    }

    loop {
        match wait(&stop, &st.event, &mut misses) {
            Wake::Stop => break,
            Wake::Timeout => continue,
            Wake::Stalled => {
                shared.report(role, EngineError::Stalled(st.name.clone()), &events);
                break;
            }
            Wake::Failed => {
                shared.report(role, EngineError::Os { context: "WaitForMultipleObjects", code: -1 }, &events);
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
        match limiter.as_mut() {
            // After the cable gain, so a boost cannot push the cable past the ceiling either.
            Some(l) => l.process(out),
            None => soft_clip(out),
        }
        let pk = peak(out);
        match role {
            DeviceRole::Cable => {
                shared.meters.cable(pk);
                // The target moves on its own; keep the meter in step with it.
                // Plus the interpolator's centre (the limiter's lookahead is in `out_latency`).
                shared.meters.set_lat_cable(ms(out_latency as f32, out_rate) + ms(resampler.target() as f32 + INTERP_DELAY as f32, in_rate));
            }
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
