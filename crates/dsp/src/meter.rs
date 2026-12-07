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
    pub gain_reduction_db: [AtomicF32; STAGES],
    /// Per band of the multiband compressor; zero for bands not in use or when it is bypassed.
    pub mb_gain_reduction_db: [AtomicF32; MB_MAX_BANDS],
    /// Per band of the resonance suppressor; zero for bands that are off or when it is bypassed.
    pub res_gain_reduction_db: [AtomicF32; RES_BANDS],
}

