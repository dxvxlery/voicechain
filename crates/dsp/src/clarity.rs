//! Consonant clarity: a transient shaper restricted to one band around `focus_hz`.
//!
//! The band is split off with a zero-phase-at-centre SVF band-pass and added back scaled:
//! out = input + band·(g − 1), a bell whose gain g follows onsets in the band. With g = 1
//! the output is the input. The onset detector compares a fast power envelope of the band
//! with a slow reference that rises slowly and falls even slower, so steady tones, vowels
//! (whose in-band level pulses with the pitch) and the body of a hiss read as 0 dB, while
//! the first milliseconds of t, k, p, ch stand far above the reference.

use crate::deesser::octaves_to_q;
use crate::svf::{Svf, SvfCoefs};
use crate::util::{clamp_or, db_to_lin, flush, one_pole_coef, power_to_db, Smoother};
use crate::Module;

/// Detector and gain are updated every `CTRL` samples, counted across calls, so the output
/// does not depend on how the stream is cut into blocks.
const CTRL: usize = 8;
const BAND_OCT: f32 = 1.5;
pub const CLARITY_FOCUS_HZ: (f32, f32) = (2000.0, 8000.0);
/// Boost at amount 100 %.
pub const CLARITY_MAX_BOOST_DB: f32 = 8.0;
const FOCUS_GLIDE_MS: f32 = 30.0;

/// Fast band power, about one pitch period of a high voice.
const FAST_MS: f32 = 4.0;
/// The reference follows the fast power up at `REF_ATTACK_MS` and down at `REF_RELEASE_MS`,
/// so it settles near the top of the pitch ripple instead of at its mean.
const REF_ATTACK_MS: f32 = 30.0;
const REF_RELEASE_MS: f32 = 60.0;
/// Fast over reference below this is ripple, not an onset.
const DEAD_DB: f32 = 3.0;
/// dB of boost (at 100 %) per dB the onset exceeds `DEAD_DB`.
const SLOPE: f32 = 4.0;
/// Band power treated as silence (-70 dBFS), added to both envelopes: a whisper-quiet
/// onset is not sharpened, and nothing divides by zero.
const FLOOR_POW: f32 = 1e-7;
const BOOST_ATTACK_MS: f32 = 1.0;
const BOOST_RELEASE_MS: f32 = 20.0;
/// A fading boost this small is dropped, so the output becomes the input again.
const SNAP_TO_ZERO_DB: f32 = 1e-3;

/// Sibilant guard: while the band holds more than this share of the full-band power the
/// sound is a hiss; its first `GUARD_HOLD_MS` may still be sharpened (the onset of an "s"
/// is a consonant onset), after that the boost is faded out over `GUARD_FADE_MS`.
const GUARD_SHARE_DB: f32 = -6.0;
const GUARD_HOLD_MS: f32 = 12.0;
const GUARD_FADE_MS: f32 = 12.0;

/// Inputs are limited to this for the filter and detectors (the output keeps the input as is).
const MAX_IN: f32 = 1e15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClarityParams {
    /// 0..100 %; 100 % allows up to `CLARITY_MAX_BOOST_DB` on onsets, 0 % is a passthrough.
    pub amount: f32,
    /// Centre of the shaped band, 2..8 kHz; the band is ~1.5 octaves wide.
    pub focus_hz: f32,
}

impl Default for ClarityParams {
    fn default() -> Self {
        Self { amount: 40.0, focus_hz: 3500.0 }
    }
}

pub struct Clarity {
    params: ClarityParams,
    sample_rate: f32,
    log_focus: Smoother,
    band: Svf,
    fast: f32,
    reference: f32,
    full: f32,
    fast_coef: f32,
    ref_attack: f32,
    ref_release: f32,
    boost_attack: f32,
    boost_release: f32,
    guard_ms: f32,
    ctrl_ms: f32,
    boost_db: f32,
    gain_from: f32,
    gain_to: f32,
    pos: usize,
}

impl Clarity {
    pub fn new(sample_rate: f32) -> Self {
        let params = ClarityParams::default();
        let mut c = Self {
            params,
            sample_rate,
            log_focus: Smoother::new(params.focus_hz.log2()),
            band: Svf::default(),
            fast: 0.0,
            reference: 0.0,
            full: 0.0,
            fast_coef: 1.0,
            ref_attack: 1.0,
            ref_release: 1.0,
            boost_attack: 1.0,
            boost_release: 1.0,
            guard_ms: 0.0,
            ctrl_ms: 0.0,
            boost_db: 0.0,
            gain_from: 1.0,
            gain_to: 1.0,
            pos: 0,
        };
        c.set_sample_rate(sample_rate);
        c
    }

    /// Boost applied to the band right now, dB (for a meter).
    pub fn boost_db(&self) -> f32 {
        self.boost_db
    }

    fn max_focus(&self) -> f32 {
        CLARITY_FOCUS_HZ.1.min(self.sample_rate * 0.3)
    }

    fn design(&mut self) {
        let f = self.log_focus.value().exp2();
        self.band.set(SvfCoefs::bandpass(self.sample_rate, f, octaves_to_q(BAND_OCT)));
    }

    /// One control step: focus glide, onset detection, sibilant guard, boost smoothing.
    fn control(&mut self) {
        // Housekeeping here rather than per call keeps the output independent of block size.
        self.band.flush();
        self.fast = flush(self.fast);
        self.reference = flush(self.reference);
        self.full = flush(self.full);
        if !(self.fast.is_finite() && self.reference.is_finite() && self.full.is_finite()) {
            self.fast = 0.0;
            self.reference = 0.0;
            self.full = 0.0;
            self.band.reset();
        }
        if !self.log_focus.is_settled() {
            self.log_focus.next();
            self.design();
        }
        let onset_db = power_to_db(self.fast + FLOOR_POW) - power_to_db(self.reference + FLOOR_POW);
        // No floor on the band side: silence must not count as a hiss.
        let share_db = power_to_db(self.fast) - power_to_db(self.full + FLOOR_POW);
        let guard_max = GUARD_HOLD_MS + GUARD_FADE_MS;
        self.guard_ms = if share_db > GUARD_SHARE_DB {
            (self.guard_ms + self.ctrl_ms).min(guard_max)
        } else {
            (self.guard_ms - self.ctrl_ms).max(0.0)
        };
        let guard = (1.0 - (self.guard_ms - GUARD_HOLD_MS) / GUARD_FADE_MS).clamp(0.0, 1.0);
        let shaped = ((onset_db - DEAD_DB) * SLOPE).clamp(0.0, CLARITY_MAX_BOOST_DB);
        let target = shaped * guard * self.params.amount * 0.01;
        let target = if target.is_finite() { target } else { 0.0 };
        let coef = if target > self.boost_db { self.boost_attack } else { self.boost_release };
        let mut b = self.boost_db + (target - self.boost_db) * coef;
        let snap = if target == 0.0 { SNAP_TO_ZERO_DB } else { 1e-4 };
        if (b - target).abs() < snap || !b.is_finite() {
            b = target;
        }
        self.boost_db = b;
        self.gain_from = self.gain_to;
        self.gain_to = db_to_lin(b);
    }
}

impl Module for Clarity {
    type Params = ClarityParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = if sample_rate.is_finite() && sample_rate >= 1000.0 { sample_rate } else { 48_000.0 };
        self.sample_rate = sr;
        let ctrl_rate = sr / CTRL as f32;
        self.ctrl_ms = 1000.0 / ctrl_rate;
        self.log_focus.set_time(FOCUS_GLIDE_MS, ctrl_rate);
        self.fast_coef = one_pole_coef(FAST_MS, sr);
        self.ref_attack = one_pole_coef(REF_ATTACK_MS, sr);
        self.ref_release = one_pole_coef(REF_RELEASE_MS, sr);
        self.boost_attack = one_pole_coef(BOOST_ATTACK_MS, ctrl_rate);
        self.boost_release = one_pole_coef(BOOST_RELEASE_MS, ctrl_rate);
        self.params.focus_hz = self.params.focus_hz.min(self.max_focus());
        self.reset();
    }

    fn set_params(&mut self, p: &ClarityParams) {
        let d = ClarityParams::default();
        let focus = clamp_or(p.focus_hz, CLARITY_FOCUS_HZ.0, CLARITY_FOCUS_HZ.1, d.focus_hz).min(self.max_focus());
        self.params = ClarityParams { amount: clamp_or(p.amount, 0.0, 100.0, d.amount), focus_hz: focus };
        self.log_focus.set_target(focus.log2());
    }

    fn params(&self) -> ClarityParams {
        self.params
    }

    fn reset(&mut self) {
        self.log_focus.set_target(self.params.focus_hz.log2());
        self.log_focus.snap();
        self.design();
        self.band.reset();
        self.fast = 0.0;
        self.reference = 0.0;
        self.full = 0.0;
        self.guard_ms = 0.0;
        self.boost_db = 0.0;
        self.gain_from = 1.0;
        self.gain_to = 1.0;
        self.pos = 0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let fc = self.fast_coef;
        let inv = 1.0 / CTRL as f32;
        for x in buf.iter_mut() {
            if self.pos == 0 {
                self.control();
            }
            self.pos += 1;
            let g = if self.gain_from == self.gain_to {
                self.gain_to
            } else {
                self.gain_from + (self.gain_to - self.gain_from) * (self.pos as f32 * inv)
            };
            if self.pos == CTRL {
                self.pos = 0;
            }
            let v = if x.is_finite() { *x } else { 0.0 };
            let s = v.clamp(-MAX_IN, MAX_IN);
            let b = self.band.tick(s);
            let bp = b * b;
            self.fast += (bp - self.fast) * fc;
            let rc = if self.fast > self.reference { self.ref_attack } else { self.ref_release };
            self.reference += (self.fast - self.reference) * rc;
            self.full += (s * s - self.full) * fc;
            *x = if g == 1.0 { v } else { v + b * (g - 1.0) };
        }
    }
}
