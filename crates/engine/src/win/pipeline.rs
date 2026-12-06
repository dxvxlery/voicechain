use std::sync::Arc;

use voicechain_bridge::Producer;

use super::MAX_BLOCK;
use crate::controls::Controls;
use crate::convert::{db_to_lin, peak, GainRamp, MonitorBlend};
use crate::engine::Shared;
use crate::types::Processor;

/// Куда уходит обработанный звук. `monitor` — кольцо до потока наушников (WASAPI);
/// при ASIO наушники пишутся прямо в колбэке, и кольца нет.
pub(crate) struct Outputs {
    pub monitor: Option<Producer>,
    pub cable: Option<Producer>,
    pub tap_raw: Producer,
    pub tap_processed: Producer,
}

/// Общая часть обработки для WASAPI и ASIO: усиление входа, метры, цепочка с плавным bypass, раздача по кольцам.
pub(crate) struct FrontEnd {
    processor: Box<dyn Processor>,
    controls: Arc<Controls>,
    shared: Arc<Shared>,
    out: Outputs,
    dry: Vec<f32>,
    raw: Vec<f32>,
    mon: Vec<f32>,
    blend: MonitorBlend,
    gain: GainRamp,
    wet: f32,
    wet_step: f32,
    mean_sq: f32,
    rate: f32,
}

impl FrontEnd {
    pub fn new(mut processor: Box<dyn Processor>, controls: Arc<Controls>, shared: Arc<Shared>, rate: u32, out: Outputs) -> Self {
        processor.prepare(rate, MAX_BLOCK);
        let rate = rate.max(1) as f32;
        shared.meters.set_lat_proc(processor.latency_samples() as f32 * 1000.0 / rate);
        Self {
            gain: GainRamp::new(db_to_lin(controls.input_gain_db())),
            wet: if controls.bypass() { 0.0 } else { 1.0 },
            wet_step: 1.0 / (0.01 * rate),
            blend: MonitorBlend::new(rate, controls.monitor_raw()),
            raw: vec![0.0; MAX_BLOCK],
            mon: vec![0.0; MAX_BLOCK],
            processor,
            controls,
            shared,
            out,
            dry: vec![0.0; MAX_BLOCK],
            mean_sq: 0.0,
            rate,
        }
    }

    /// Обрабатывает блок на месте (в нём остаётся то, что уходит в кабель). Сигнал для наушников —
    /// обработанный или сырой, по `Controls::monitor_raw` — уходит в кольцо монитора и/или в `monitor_out`.
    pub fn process(&mut self, block: &mut [f32], mut monitor_out: Option<&mut [f32]>) {
        let mut off = 0;
        for chunk in block.chunks_mut(MAX_BLOCK) {
            let len = chunk.len();
            self.gain.apply(db_to_lin(self.controls.input_gain_db()), chunk);
            let sq = chunk.iter().map(|x| x * x).sum::<f32>() / len as f32;
            let a = 1.0 - (-(len as f32) / (0.3 * self.rate)).exp();
            self.mean_sq += (sq - self.mean_sq) * a;
            self.shared.meters.input(peak(chunk), self.mean_sq.max(0.0).sqrt());
            self.out.tap_raw.push(chunk);
            self.raw[..len].copy_from_slice(chunk);

            let target: f32 = if self.controls.bypass() { 0.0 } else { 1.0 };
            if self.wet > 0.0 || target > 0.0 {
                let d = &mut self.dry[..chunk.len()];
                d.copy_from_slice(chunk);
                self.processor.process(chunk);
                if self.wet < 1.0 || target < 1.0 {
                    for (o, &dv) in chunk.iter_mut().zip(d.iter()) {
                        self.wet = if target > self.wet {
                            (self.wet + self.wet_step).min(1.0)
                        } else {
                            (self.wet - self.wet_step).max(0.0)
                        };
                        *o = dv + (*o - dv) * self.wet;
                    }
                }
            }

            self.out.tap_processed.push(chunk);
            if let Some(c) = self.out.cable.as_mut() {
                c.push(chunk);
            }

            let mon = &mut self.mon[..len];
            self.blend.mix(&self.raw[..len], chunk, self.controls.monitor_raw(), mon);
            if let Some(m) = self.out.monitor.as_mut() {
                m.push(mon);
            }
            if let Some(out) = monitor_out.as_deref_mut() {
                out[off..off + len].copy_from_slice(mon);
            }
            off += len;
        }
        self.shared.meters.set_lat_proc(self.processor.latency_samples() as f32 * 1000.0 / self.rate);
    }
}
