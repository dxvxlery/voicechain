//! Параллельная («нью-йоркская») компрессия: копию голоса сильно сжимаем, подкрашиваем
//! «улыбкой» (низ + верх) и подмешиваем к оригиналу. Тихие места и согласные подтягиваются,
//! атака слогов остаётся живой — плотность радиоэфира без «задавленного» звука.

use crate::compressor::{Compressor, CompressorParams};
use crate::util::{db_to_amp40, high_shelf_amp, low_shelf_amp, Angle, Biquad, Smoother};
use crate::Module;

const GLIDE_MS: f32 = 30.0;
const LOW_HZ: f32 = 120.0;
const HIGH_HZ: f32 = 6_000.0;
const SHELF_Q: f32 = 0.7;
/// Размер блока, которым идёт сжатая копия: буфер фиксированный, без выделений в process.
const CHUNK: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParallelParams {
    /// Насколько сильно давится копия, 0..100.
    pub drive: f32,
    /// Сколько сжатой копии подмешать, 0..100 (100 — поровну с оригиналом).
    pub blend: f32,
    /// «Улыбка» на сжатой копии: подъём низа и верха, 0..100.
    pub tone: f32,
    /// Скорость атаки/восстановления, 0..100 (больше — быстрее и агрессивнее).
    pub speed: f32,
}

impl Default for ParallelParams {
    fn default() -> Self {
        Self { drive: 50.0, blend: 30.0, tone: 40.0, speed: 50.0 }
    }
}

impl ParallelParams {
    fn sanitized(&self) -> Self {
        let c = |v: f32, d: f32| if v.is_finite() { v.clamp(0.0, 100.0) } else { d };
        let d = Self::default();
        Self { drive: c(self.drive, d.drive), blend: c(self.blend, d.blend), tone: c(self.tone, d.tone), speed: c(self.speed, d.speed) }
    }

    /// Параметры внутреннего компрессора: порог низкий, отношение высокое, атака быстрая.
    fn crusher(&self) -> CompressorParams {
        let d = self.drive / 100.0;
        let s = self.speed / 100.0;
        let threshold_db = -18.0 - 30.0 * d;
        let ratio = 6.0 + 14.0 * d;
        let slope = 1.0 - 1.0 / ratio;
        // Компенсируем примерно ту часть сжатия, что приходится на обычную речь (около −18 дБ),
        // чтобы ручка «drive» меняла плотность, а не громкость подмеса.
        let typical = ((-18.0 - threshold_db) * slope).max(0.0);
        CompressorParams {
            threshold_db,
            ratio,
            knee_db: 6.0,
            attack_ms: 8.0 - 7.5 * s,
            release_ms: 250.0 - 190.0 * s,
            makeup_db: (typical * 0.85).min(24.0),
            mix: 1.0,
        }
    }
}

pub struct Parallel {
    params: ParallelParams,
    sample_rate: f32,
    comp: Compressor,
    low: Biquad,
    high: Biquad,
    blend: Smoother,
    wet: [f32; CHUNK],
}

impl Parallel {
    pub fn new(sample_rate: f32) -> Self {
        let params = ParallelParams::default();
        let mut p = Self {
            params,
            sample_rate,
            comp: Compressor::new(sample_rate),
            low: Biquad::default(),
            high: Biquad::default(),
            blend: Smoother::new(params.blend / 100.0),
            wet: [0.0; CHUNK],
        };
        p.set_sample_rate(sample_rate);
        p
    }

    fn update_filters(&mut self) {
        let gain = self.params.tone / 100.0 * 6.0;
        let amp = db_to_amp40(gain);
        let lo = Angle::new(self.sample_rate, LOW_HZ);
        let hi = Angle::new(self.sample_rate, HIGH_HZ.min(self.sample_rate * 0.4));
        self.low.set(low_shelf_amp(lo.cos, lo.alpha(SHELF_Q), amp));
        self.high.set(high_shelf_amp(hi.cos, hi.alpha(SHELF_Q), amp));
    }
}

impl Module for Parallel {
    type Params = ParallelParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.comp.set_sample_rate(sample_rate);
        self.blend.set_time(GLIDE_MS, sample_rate);
        let p = self.params;
        self.set_params(&p);
        self.reset();
    }

    fn set_params(&mut self, params: &ParallelParams) {
        self.params = params.sanitized();
        self.comp.set_params(&self.params.crusher());
        self.blend.set_target(self.params.blend / 100.0);
        self.update_filters();
    }

    fn params(&self) -> ParallelParams {
        self.params
    }

    fn reset(&mut self) {
        self.comp.reset();
        self.low.reset();
        self.high.reset();
        self.blend.snap();
    }

    fn process(&mut self, buf: &mut [f32]) {
        for chunk in buf.chunks_mut(CHUNK) {
            let wet = &mut self.wet[..chunk.len()];
            wet.copy_from_slice(chunk);
            self.comp.process(wet);
            for (x, w) in chunk.iter_mut().zip(wet.iter()) {
                let b = self.blend.next();
                let y = self.high.tick(self.low.tick(*w));
                // Сумма громче оригинала; делим так, чтобы на типичной речи уровень почти не менялся.
                *x = (*x + y * b) / (1.0 + 0.5 * b);
            }
        }
        self.low.flush();
        self.high.flush();
    }

    fn gain_reduction_db(&self) -> f32 {
        self.comp.gain_reduction_db()
    }
}
