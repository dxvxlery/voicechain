use std::f32::consts::FRAC_1_SQRT_2;

use crate::util::{
    clamp_or,
    bandpass, db_to_amp40, flush, high_shelf_amp, highpass, lin_to_db, one_pole_coef, peaking_amp,
    Angle, Biquad, Smoother,
};
use crate::Module;

const CTRL: usize = 8;
const GLIDE_MS: f32 = 30.0;
/// The level detectors always rise this fast; `attack_ms` smooths the reduction itself.
const DETECT_ATTACK_MS: f32 = 0.5;
pub const DEESS_ATTACK_MS: (f32, f32) = (0.1, 300.0);
pub const DEESS_RELEASE_MS: (f32, f32) = (5.0, 500.0);
const SLOPE: f32 = 0.75;
/// The detector listens a little wider than the cut it drives.
const DETECT_WIDER: f32 = 1.5;
pub const DEESS_MIN_OCT: f32 = 0.3;
pub const DEESS_MAX_OCT: f32 = 3.0;
/// Below this share of the full-band level the sibilant band is not treated as an "s":
/// every dB it falls short lowers the detected level by `RELATIVE_SLOPE` dB, so bright
/// or loud vowels leave the cut alone while real sibilance, which dominates the
/// spectrum, still meets the absolute threshold as before.
const RELATIVE_FLOOR_DB: f32 = -10.0;
const RELATIVE_SLOPE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeEssShape {
    Bell,
    Shelf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeEsserParams {
    pub freq_hz: f32,
    pub threshold_db: f32,
    pub range_db: f32,
    /// Width of the bell in octaves (the shelf ignores it). 1 octave is a classic narrow
    /// de-esser; 2 octaves around ~5 kHz covers 2.5–10 kHz like a split-band one.
    pub width_oct: f32,
    pub shape: DeEssShape,
    /// How fast the reduction grows, smoothed in dB. 0.5 ms catches the very start of an "s";
    /// ~100 ms lets the onset through and presses its body, like Audition's DeEsser.
    pub attack_ms: f32,
    /// How fast the detector lets go once the "s" is over.
    pub release_ms: f32,
}

impl Default for DeEsserParams {
    fn default() -> Self {
        Self {
            freq_hz: 6500.0,
            threshold_db: -30.0,
            range_db: 10.0,
            width_oct: 1.0,
            shape: DeEssShape::Bell,
            attack_ms: 0.5,
            release_ms: 60.0,
        }
    }
}

/// Q of a bell whose -3 dB edges are `oct` octaves apart.
pub fn octaves_to_q(oct: f32) -> f32 {
    let r = oct.exp2();
    r.sqrt() / (r - 1.0)
}

pub struct DeEsser {
    params: DeEsserParams,
    sample_rate: f32,
    log_freq: Smoother,
    angle: Angle,
    detector: Biquad,
    cut: Biquad,
    env: f32,
    full_env: f32,
    attack: f32,
    release: f32,
    /// Per-control-block coefficient smoothing a growing reduction.
    gr_attack: f32,
    gr_db: f32,
}

impl DeEsser {
    pub fn new(sample_rate: f32) -> Self {
        let params = DeEsserParams::default();
        let mut d = Self {
            params,
            sample_rate,
            log_freq: Smoother::new(params.freq_hz.log2()),
            angle: Angle::new(sample_rate, params.freq_hz),
            detector: Biquad::default(),
            cut: Biquad::default(),
            env: 0.0,
            full_env: 0.0,
            attack: 1.0,
            release: 1.0,
            gr_attack: 1.0,
            gr_db: 0.0,
        };
        d.set_sample_rate(sample_rate);
        d
    }

    fn set_times(&mut self) {
        self.attack = one_pole_coef(DETECT_ATTACK_MS, self.sample_rate);
        self.release = one_pole_coef(self.params.release_ms, self.sample_rate);
        self.gr_attack = one_pole_coef(self.params.attack_ms, self.sample_rate / CTRL as f32);
    }

    fn design_detector(&mut self) {
        self.angle = Angle::new(self.sample_rate, self.log_freq.value().exp2());
        self.detector.set(match self.params.shape {
            DeEssShape::Bell => bandpass(self.angle, octaves_to_q(self.params.width_oct) / DETECT_WIDER),
            DeEssShape::Shelf => highpass(self.angle, FRAC_1_SQRT_2),
        });
    }

    fn design_cut(&mut self) {
        let amp = db_to_amp40(-self.gr_db);
        let a = self.angle;
        self.cut.set(match self.params.shape {
            DeEssShape::Bell => peaking_amp(a.cos, a.alpha(octaves_to_q(self.params.width_oct)), amp),
            DeEssShape::Shelf => high_shelf_amp(a.cos, a.alpha(FRAC_1_SQRT_2), amp),
        });
    }
}

impl Module for DeEsser {
    type Params = DeEsserParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.log_freq.set_time(GLIDE_MS, sample_rate / CTRL as f32);
        self.set_times();
        self.reset();
    }

    fn set_params(&mut self, p: &DeEsserParams) {
        let d = DeEsserParams::default();
        let freq = clamp_or(p.freq_hz, 2000.0, 14000.0, d.freq_hz).min(self.sample_rate * 0.45);
        self.log_freq.set_target(freq.log2());
        let width_oct = clamp_or(p.width_oct, DEESS_MIN_OCT, DEESS_MAX_OCT, d.width_oct);
        let redesign = p.shape != self.params.shape || width_oct != self.params.width_oct;
        self.params = DeEsserParams {
            freq_hz: freq,
            threshold_db: clamp_or(p.threshold_db, -70.0, 0.0, d.threshold_db),
            range_db: clamp_or(p.range_db, 0.0, 24.0, d.range_db),
            width_oct,
            shape: p.shape,
            attack_ms: clamp_or(p.attack_ms, DEESS_ATTACK_MS.0, DEESS_ATTACK_MS.1, d.attack_ms),
            release_ms: clamp_or(p.release_ms, DEESS_RELEASE_MS.0, DEESS_RELEASE_MS.1, d.release_ms),
        };
        self.set_times();
        if redesign {
            self.design_detector();
            self.design_cut();
        }
    }

    fn params(&self) -> DeEsserParams {
        self.params
    }

    fn reset(&mut self) {
        self.log_freq.snap();
        self.env = 0.0;
        self.full_env = 0.0;
        self.gr_db = 0.0;
        self.design_detector();
        self.design_cut();
        self.detector.reset();
        self.cut.reset();
    }

    fn process(&mut self, buf: &mut [f32]) {
        let thr = self.params.threshold_db;
        let range = self.params.range_db;
        for chunk in buf.chunks_mut(CTRL) {
            let mut redesign = false;
            if !self.log_freq.is_settled() {
                self.log_freq.next();
                self.design_detector();
                redesign = true;
            }
            for &x in chunk.iter() {
                let d = self.detector.tick(x).abs();
                let c = if d > self.env { self.attack } else { self.release };
                self.env += (d - self.env) * c;
                let f = x.abs();
                let c = if f > self.full_env { self.attack } else { self.release };
                self.full_env += (f - self.full_env) * c;
            }
            let band_db = lin_to_db(self.env);
            let share_db = band_db - lin_to_db(self.full_env);
            let level_db = band_db + RELATIVE_SLOPE * (share_db - RELATIVE_FLOOR_DB).min(0.0);
            let target = ((level_db - thr) * SLOPE).clamp(0.0, range);
            let target = if target.is_finite() { target } else { 0.0 };
            let gr = if target > self.gr_db { self.gr_db + (target - self.gr_db) * self.gr_attack } else { target };
            let gr = if target - gr < 1e-3 { target } else { gr };
            if gr != self.gr_db || redesign {
                self.gr_db = gr;
                self.design_cut();
            }
            for x in chunk.iter_mut() {
                *x = self.cut.tick(*x);
            }
        }
        self.env = flush(self.env);
        self.full_env = flush(self.full_env);
        self.detector.flush();
        self.cut.flush();
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_db
    }
}
