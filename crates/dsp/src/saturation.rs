use std::f64::consts::{LN_2, PI};

use crate::util::{clamp_or, db_to_lin, flush, Smoother};
use crate::oversample::oversampled_module;
use crate::Module;

const MAX_DRIVE_DB: f32 = 24.0;
pub(crate) const TUBE_BIAS: f64 = 0.25;
const TILT_HZ: f32 = 1500.0;
const TILT_DB: f32 = 6.0;
const DC_HZ: f64 = 10.0;
const GLIDE_MS: f32 = 20.0;
// Below this step ADAA divides two nearly equal numbers; the midpoint is exact enough.
const ADAA_EPS: f64 = 1e-7;
/// A mode change crossfades from the old curve to the new one over this time.
const MODE_FADE_MS: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SatMode {
    Tape,
    Tube,
    Hard,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SaturationParams {
    pub mode: SatMode,
    pub drive: f32,
    pub tone: f32,
    pub mix: f32,
}

impl Default for SaturationParams {
    fn default() -> Self {
        Self { mode: SatMode::Tape, drive: 25.0, tone: 0.0, mix: 0.6 }
    }
}

#[inline]
fn ln_cosh(x: f64) -> f64 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - LN_2
}

#[inline]
pub(crate) fn shape(mode: SatMode, x: f64, tube_offset: f64) -> f64 {
    match mode {
        SatMode::Tape => x.tanh(),
        SatMode::Tube => (x + TUBE_BIAS).tanh() - tube_offset,
        SatMode::Hard => x.clamp(-1.0, 1.0),
    }
}

#[inline]
pub(crate) fn antiderivative(mode: SatMode, x: f64, tube_offset: f64) -> f64 {
    match mode {
        SatMode::Tape => ln_cosh(x),
        SatMode::Tube => ln_cosh(x + TUBE_BIAS) - x * tube_offset,
        SatMode::Hard => {
            if x.abs() <= 1.0 {
                0.5 * x * x
            } else {
                x.abs() - 0.5
            }
        }
    }
}

/// First-order antiderivative antialiasing: one step of `mode` from the previous input.
#[inline]
pub(crate) fn adaa(mode: SatMode, xs: f64, x_prev: f64, f_prev: &mut f64, tube_offset: f64) -> f64 {
    let fx = antiderivative(mode, xs, tube_offset);
    let dx = xs - x_prev;
    let shaped = if dx.abs() > ADAA_EPS {
        (fx - *f_prev) / dx
    } else {
        shape(mode, 0.5 * (xs + x_prev), tube_offset)
    };
    *f_prev = fx;
    shaped
}

struct SatCore {
    params: SaturationParams,
    drive_db: Smoother,
    tone: Smoother,
    mix: Smoother,
    drive_gain: f32,
    makeup: f32,
    lo_gain: f32,
    hi_gain: f32,
    x_prev: f64,
    f_prev: f64,
    tube_offset: f64,
    dc_r: f32,
    dc_x1: f32,
    dc_y1: f32,
    lp: f32,
    lp_coef: f32,
    old_mode: SatMode,
    f_prev_old: f64,
    fade: f32,
    fade_step: f32,
}

impl SatCore {
    pub fn new(sample_rate: f32) -> Self {
        let params = SaturationParams::default();
        let mut s = Self {
            params,
            drive_db: Smoother::new(params.drive * 0.01 * MAX_DRIVE_DB),
            tone: Smoother::new(params.tone),
            mix: Smoother::new(params.mix),
            drive_gain: 1.0,
            makeup: 1.0,
            lo_gain: 1.0,
            hi_gain: 1.0,
            x_prev: 0.0,
            f_prev: 0.0,
            tube_offset: TUBE_BIAS.tanh(),
            dc_r: 0.0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            lp: 0.0,
            lp_coef: 1.0,
            old_mode: params.mode,
            f_prev_old: 0.0,
            fade: 1.0,
            fade_step: 1.0,
        };
        s.set_sample_rate(sample_rate);
        s
    }

    fn refresh_drive(&mut self) {
        let db = self.drive_db.value();
        self.drive_gain = db_to_lin(db);
        self.makeup = db_to_lin(-0.5 * db);
    }

    fn refresh_tone(&mut self) {
        let t = self.tone.value();
        self.lo_gain = db_to_lin(-t * TILT_DB);
        self.hi_gain = db_to_lin(t * TILT_DB);
    }

    #[inline]
    fn dc_block(&mut self, y: f32) -> f32 {
        let out = y - self.dc_x1 + self.dc_r * self.dc_y1;
        self.dc_x1 = y;
        self.dc_y1 = out;
        out
    }
}

impl Module for SatCore {
    type Params = SaturationParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.drive_db.set_time(GLIDE_MS, sample_rate);
        self.tone.set_time(GLIDE_MS, sample_rate);
        self.mix.set_time(GLIDE_MS, sample_rate);
        self.dc_r = (1.0 - 2.0 * PI * DC_HZ / sample_rate as f64) as f32;
        self.lp_coef = 1.0 - (-2.0 * std::f32::consts::PI * TILT_HZ / sample_rate).exp();
        self.fade_step = 1.0 / (MODE_FADE_MS * 0.001 * sample_rate).max(1.0);
        self.reset();
    }

    fn set_params(&mut self, p: &SaturationParams) {
        let old_mode = self.params.mode;
        let mode_changed = p.mode != old_mode;
        self.params = SaturationParams {
            mode: p.mode,
            drive: clamp_or(p.drive, 0.0, 100.0, 0.0),
            tone: clamp_or(p.tone, -1.0, 1.0, 0.0),
            mix: clamp_or(p.mix, 0.0, 1.0, 0.0),
        };
        self.drive_db.set_target(self.params.drive * 0.01 * MAX_DRIVE_DB);
        self.tone.set_target(self.params.tone);
        self.mix.set_target(self.params.mix);
        if mode_changed {
            // The curve that was playing fades out while the new one fades in.
            self.old_mode = old_mode;
            self.f_prev_old = self.f_prev;
            self.fade = 0.0;
            self.f_prev = antiderivative(self.params.mode, self.x_prev, self.tube_offset);
            if self.params.mode == SatMode::Tube {
                self.dc_x1 = 0.0;
                self.dc_y1 = 0.0;
            }
        }
    }

    fn params(&self) -> SaturationParams {
        self.params
    }

    fn reset(&mut self) {
        self.drive_db.snap();
        self.tone.snap();
        self.mix.snap();
        self.refresh_drive();
        self.refresh_tone();
        self.x_prev = 0.0;
        self.f_prev = antiderivative(self.params.mode, 0.0, self.tube_offset);
        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
        self.lp = 0.0;
        self.old_mode = self.params.mode;
        self.f_prev_old = self.f_prev;
        self.fade = 1.0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let mode = self.params.mode;
        let off = self.tube_offset;
        for x in buf.iter_mut() {
            if !self.drive_db.is_settled() {
                self.drive_db.next();
                self.refresh_drive();
            }
            if !self.tone.is_settled() {
                self.tone.next();
                self.refresh_tone();
            }
            let mix = self.mix.next();
            let dry = *x;
            let xs = (dry * self.drive_gain) as f64;
            let shaped = adaa(mode, xs, self.x_prev, &mut self.f_prev, off);
            let mut y = shaped as f32 * self.makeup;
            if mode == SatMode::Tube {
                y = self.dc_block(y);
            }
            if self.fade < 1.0 {
                let old_mode = self.old_mode;
                let shaped = adaa(old_mode, xs, self.x_prev, &mut self.f_prev_old, off);
                let mut yo = shaped as f32 * self.makeup;
                if old_mode == SatMode::Tube {
                    yo = self.dc_block(yo);
                }
                let t = self.fade;
                self.fade = (self.fade + self.fade_step).min(1.0);
                y = yo + (y - yo) * t;
            }
            self.x_prev = xs;
            self.lp += (y - self.lp) * self.lp_coef;
            y = self.lp * self.lo_gain + (y - self.lp) * self.hi_gain;
            *x = dry + (y - dry) * mix;
        }
        self.lp = flush(self.lp);
        self.dc_x1 = flush(self.dc_x1);
        self.dc_y1 = flush(self.dc_y1);
    }
}

oversampled_module!(
    /// Tape, tube or hard clipping with dry/wet and a tilt tone control. The curve runs at
    /// 4× the sample rate (with antiderivative antialiasing on top), so driven highs do not
    /// fold back as inharmonic whistles.
    Saturation(SatCore, SaturationParams, factor 4)
);
