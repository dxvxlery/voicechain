use std::f32::consts::FRAC_1_SQRT_2;

use crate::util::{clamp_or, db_to_lin, flush, highpass, one_pole_coef, Angle, Biquad};
use crate::Module;

const DETECTOR_RELEASE_MS: f32 = 20.0;
/// The detector listens through this high-pass so rumble, hum and handling noise
/// cannot open the gate; the audio itself is never filtered.
const SIDECHAIN_HZ: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateParams {
    pub threshold_db: f32,
    pub range_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    pub hysteresis_db: f32,
}

impl Default for GateParams {
    fn default() -> Self {
        Self {
            threshold_db: -50.0,
            range_db: 40.0,
            attack_ms: 1.0,
            hold_ms: 50.0,
            release_ms: 120.0,
            hysteresis_db: 4.0,
        }
    }
}

pub struct Gate {
    params: GateParams,
    sample_rate: f32,
    env: f32,
    env_decay: f32,
    open_level: f32,
    close_level: f32,
    open: bool,
    hold_len: u32,
    hold_left: u32,
    attack: f32,
    release: f32,
    gain_db: f32,
    gain: f32,
    side: Biquad,
}

impl Gate {
    pub fn new(sample_rate: f32) -> Self {
        let mut g = Self {
            params: GateParams::default(),
            sample_rate,
            env: 0.0,
            env_decay: 0.0,
            open_level: 0.0,
            close_level: 0.0,
            open: false,
            hold_len: 0,
            hold_left: 0,
            attack: 1.0,
            release: 1.0,
            gain_db: 0.0,
            gain: 1.0,
            side: Biquad::default(),
        };
        g.set_sample_rate(sample_rate);
        g
    }

    fn update(&mut self) {
        let p = self.params;
        let sr = self.sample_rate;
        self.env_decay = (-1000.0 / (DETECTOR_RELEASE_MS * sr)).exp();
        self.open_level = db_to_lin(p.threshold_db);
        self.close_level = db_to_lin(p.threshold_db - p.hysteresis_db);
        self.hold_len = (p.hold_ms * 0.001 * sr) as u32;
        self.attack = one_pole_coef(p.attack_ms, sr);
        self.release = one_pole_coef(p.release_ms, sr);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Module for Gate {
    type Params = GateParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.side.set(highpass(Angle::new(sample_rate, SIDECHAIN_HZ), FRAC_1_SQRT_2));
        self.update();
        self.reset();
    }

    fn set_params(&mut self, p: &GateParams) {
        let d = GateParams::default();
        let p = GateParams {
            threshold_db: clamp_or(p.threshold_db, -90.0, 0.0, d.threshold_db),
            range_db: clamp_or(p.range_db, 0.0, 100.0, d.range_db),
            attack_ms: clamp_or(p.attack_ms, 0.05, 100.0, d.attack_ms),
            hold_ms: clamp_or(p.hold_ms, 0.0, 1000.0, d.hold_ms),
            release_ms: clamp_or(p.release_ms, 5.0, 2000.0, d.release_ms),
            hysteresis_db: clamp_or(p.hysteresis_db, 0.0, 20.0, d.hysteresis_db),
        };
        if p != self.params {
            self.params = p;
            self.update();
        }
    }

    fn params(&self) -> GateParams {
        self.params
    }

    fn reset(&mut self) {
        self.env = 0.0;
        self.side.reset();
        self.open = false;
        self.hold_left = 0;
        self.gain_db = -self.params.range_db;
        self.gain = db_to_lin(self.gain_db);
    }

    fn process(&mut self, buf: &mut [f32]) {
        let closed_db = -self.params.range_db;
        for x in buf.iter_mut() {
            let s = self.side.tick(*x);
            let a = if s.is_finite() {
                s.abs()
            } else {
                self.side.reset();
                0.0
            };
            self.env = if a > self.env { a } else { self.env * self.env_decay };
            if self.open {
                if self.env >= self.close_level {
                    self.hold_left = self.hold_len;
                } else if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.open = false;
                }
            } else if self.env >= self.open_level {
                self.open = true;
                self.hold_left = self.hold_len;
            }
            let target = if self.open { 0.0 } else { closed_db };
            if self.gain_db != target {
                let d = target - self.gain_db;
                let c = if d > 0.0 { self.attack } else { self.release };
                self.gain_db = if d.abs() < 1e-3 { target } else { self.gain_db + d * c };
                self.gain = db_to_lin(self.gain_db);
            }
            *x *= self.gain;
        }
        self.env = flush(self.env);
        self.side.flush();
    }

    fn gain_reduction_db(&self) -> f32 {
        -self.gain_db
    }
}
