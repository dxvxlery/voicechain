use std::sync::atomic::{AtomicU32, Ordering};

use crate::multiband::MB_MAX_BANDS;
use crate::resonance::RES_BANDS;
use crate::STAGES;

#[derive(Debug)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }

    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

impl Default for AtomicF32 {
    fn default() -> Self {
        Self::new(0.0)
    }
}

#[derive(Debug, Default)]
pub struct Meters {
    pub input_peak: AtomicF32,
    pub input_rms: AtomicF32,
    pub output_peak: AtomicF32,
    pub output_rms: AtomicF32,
    pub gain_reduction_db: [AtomicF32; STAGES],
    /// Per band of the multiband compressor; zero for bands not in use or when it is bypassed.
    pub mb_gain_reduction_db: [AtomicF32; MB_MAX_BANDS],
    /// Per band of the resonance suppressor; zero for bands that are off or when it is bypassed.
    pub res_gain_reduction_db: [AtomicF32; RES_BANDS],
}

const RMS_WINDOW_S: f32 = 0.3;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LevelMeter {
    mean_square: f32,
}

impl LevelMeter {
    pub fn reset(&mut self) {
        self.mean_square = 0.0;
    }

    pub fn measure(&mut self, buf: &[f32], sample_rate: f32, peak: &AtomicF32, rms: &AtomicF32) {
        if buf.is_empty() {
            return;
        }
        let mut pk = 0.0f32;
        let mut sum = 0.0f32;
        for &x in buf {
            pk = pk.max(x.abs());
            sum += x * x;
        }
        let ms = sum / buf.len() as f32;
        let coef = 1.0 - (-(buf.len() as f32) / (RMS_WINDOW_S * sample_rate)).exp();
        self.mean_square += (ms - self.mean_square) * coef;
        if self.mean_square < 1e-20 {
            self.mean_square = 0.0;
        }
        peak.store(pk);
        rms.store(self.mean_square.sqrt());
    }
}
