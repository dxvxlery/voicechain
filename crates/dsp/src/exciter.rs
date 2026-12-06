use std::f64::consts::LN_2;

use crate::util::{allpass, db_to_lin, flush, highpass, Angle, Biquad, Smoother};
use crate::oversample::oversampled_module;
use crate::Module;

const CTRL: usize = 16;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const MIN_HZ: f32 = 1500.0;
const MAX_HZ: f32 = 12_000.0;
const MAX_DRIVE_DB: f32 = 36.0;
const GLIDE_MS: f32 = 25.0;
const PARAM_MS: f32 = 20.0;
const TUBE_BIAS: f64 = 0.3;
const ADAA_EPS: f64 = 1e-7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExciterMode {
    /// Asymmetric curve: mostly even harmonics, soft and warm.
    Tube,
    /// Symmetric curve: odd harmonics, brighter and denser.
    Tape,
}

/// Adds a saturated copy of everything above `freq_hz` to the voice. `drive` and `mix` are 0…1.
/// The added part goes through two Butterworth high-passes, a Linkwitz-Riley pair, so the voice
/// itself runs through the matching allpass: the two stay in phase and the boost is a clean shelf
/// with harmonics on top. At `mix` zero the level is unchanged at every frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExciterParams {
    pub freq_hz: f32,
    pub drive: f32,
    pub mix: f32,
    pub mode: ExciterMode,
}

impl Default for ExciterParams {
    fn default() -> Self {
        Self { freq_hz: 5000.0, drive: 0.3, mix: 0.25, mode: ExciterMode::Tube }
    }
}

#[inline]
fn ln_cosh(x: f64) -> f64 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - LN_2
}

#[inline]
fn shape(mode: ExciterMode, x: f64, tube_offset: f64) -> f64 {
    match mode {
        ExciterMode::Tape => x.tanh(),
        ExciterMode::Tube => (x + TUBE_BIAS).tanh() - tube_offset,
    }
}

#[inline]
fn antiderivative(mode: ExciterMode, x: f64, tube_offset: f64) -> f64 {
    match mode {
        ExciterMode::Tape => ln_cosh(x),
        ExciterMode::Tube => ln_cosh(x + TUBE_BIAS) - x * tube_offset,
    }
}

struct ExciterCore {
    params: ExciterParams,
    sample_rate: f32,
    log_f: Smoother,
    pre: Biquad,
    post: Biquad,
    dry: Biquad,
    drive: Smoother,
    mix: Smoother,
    tube_offset: f64,
    x_prev: f64,
    f_prev: f64,
    left: usize,
}

impl ExciterCore {
    pub fn new(sample_rate: f32) -> Self {
        let p = ExciterParams::default();
        let mut e = Self {
            params: p,
            sample_rate,
            log_f: Smoother::new(p.freq_hz.log2()),
            pre: Biquad::default(),
            post: Biquad::default(),
            dry: Biquad::default(),
            drive: Smoother::new(db_to_lin(p.drive * MAX_DRIVE_DB)),
            mix: Smoother::new(p.mix),
            tube_offset: TUBE_BIAS.tanh(),
            x_prev: 0.0,
            f_prev: 0.0,
            left: CTRL,
        };
        e.set_sample_rate(sample_rate);
        e
    }

    fn top_hz(&self) -> f32 {
        MAX_HZ.min(self.sample_rate * 0.4)
    }

    fn design(&mut self) {
        let a = Angle::new(self.sample_rate, self.log_f.value().exp2());
        let c = highpass(a, BUTTERWORTH_Q);
        self.pre.set(c);
        self.post.set(c);
        self.dry.set(allpass(a, BUTTERWORTH_Q));
    }

    #[inline]
    fn saturate(&mut self, x: f64) -> f64 {
        let mode = self.params.mode;
        let f = antiderivative(mode, x, self.tube_offset);
        let dx = x - self.x_prev;
        let y = if dx.abs() < ADAA_EPS {
            shape(mode, 0.5 * (x + self.x_prev), self.tube_offset)
        } else {
            (f - self.f_prev) / dx
        };
        self.x_prev = x;
        self.f_prev = f;
        y
    }
}

impl Module for ExciterCore {
    type Params = ExciterParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        let sr = self.sample_rate;
        self.log_f.set_time(GLIDE_MS, sr / CTRL as f32);
        self.log_f.set_target(self.params.freq_hz.min(self.top_hz()).log2());
        self.drive.set_time(PARAM_MS, sr);
        self.mix.set_time(PARAM_MS, sr);
        self.reset();
    }

    fn set_params(&mut self, p: &ExciterParams) {
        let d = ExciterParams::default();
        let fin = |v: f32, dv: f32| if v.is_finite() { v } else { dv };
        let next = ExciterParams {
            freq_hz: fin(p.freq_hz, d.freq_hz).clamp(MIN_HZ, MAX_HZ),
            drive: fin(p.drive, d.drive).clamp(0.0, 1.0),
            mix: fin(p.mix, 0.0).clamp(0.0, 1.0),
            mode: p.mode,
        };
        if next.mode != self.params.mode {
            self.f_prev = antiderivative(next.mode, self.x_prev, self.tube_offset);
        }
        self.params = next;
        self.log_f.set_target(next.freq_hz.min(self.top_hz()).log2());
        self.drive.set_target(db_to_lin(next.drive * MAX_DRIVE_DB));
        self.mix.set_target(next.mix);
    }

    fn params(&self) -> ExciterParams {
        self.params
    }

    fn reset(&mut self) {
        self.log_f.snap();
        self.drive.snap();
        self.mix.snap();
        self.pre.reset();
        self.post.reset();
        self.dry.reset();
        self.x_prev = 0.0;
        self.f_prev = antiderivative(self.params.mode, 0.0, self.tube_offset);
        self.left = CTRL;
        self.design();
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let g = self.drive.next();
            let m = self.mix.next();
            let h = self.pre.tick(*x);
            let dry = self.dry.tick(*x);
            let y = self.saturate(h as f64 * g as f64) / g as f64;
            let wet = flush(self.post.tick(y as f32));
            *x = dry + wet * m;
            self.left -= 1;
            if self.left == 0 {
                self.left = CTRL;
                if !self.log_f.is_settled() {
                    self.log_f.next();
                    self.design();
                }
            }
        }
        self.pre.flush();
        self.post.flush();
        self.dry.flush();
    }
}

oversampled_module!(
    /// The exciter runs at 4× the sample rate: it saturates only the top of the voice, where
    /// every harmonic would otherwise land above Nyquist and fold back.
    Exciter(ExciterCore, ExciterParams, factor 4)
);
