//! Dynamic EQ: four bell bands whose gain follows the level inside their own band.
//!
//! A band with a negative range cuts when its band level rises above the threshold (the
//! "box" around 450 Hz on loud words); a positive range lifts when the band level falls
//! below the threshold (presence on quiet words), but not in pauses, so room noise is not
//! lifted. Each band listens to the dry input through a band-pass of its own frequency and
//! Q, takes the mean square with attack/release, and drives a bell run as a TPT filter
//! whose coefficients are updated every `CTRL` samples and glide across the block.

use std::f64::consts::PI;

use crate::util::{
    clamp_or, db_to_amp40, one_pole_coef, peaking_amp_64, power_to_db, Angle, Smoother, TptBiquad, TptCoefs,
};
use crate::Module;

pub const DYNEQ_BANDS: usize = 4;

/// Control block: gain is recomputed and the bell redesigned this often (samples).
const CTRL: usize = 16;
/// Frequency and Q knobs glide over this time.
const GLIDE_MS: f32 = 25.0;
/// Ratio 1:2: the gain moves 0.5 dB per dB past the threshold, so a cut reaches its range
/// 2·|range| dB above the threshold and a lift 2·range dB below it.
const SLOPE: f32 = 0.5;
/// Soft knee width around the threshold (dB of level).
const KNEE_DB: f32 = 6.0;
/// The gain bends into its range over this many dB of gain (less for a smaller range).
const RANGE_KNEE_DB: f32 = 2.0;
/// Lift is gated off when the band is this far below the threshold ...
const LIFT_GATE_BELOW_THR_DB: f32 = 30.0;
/// ... or when the full-band mean-square level is below this (pause noise, silence).
const LIFT_FLOOR_DB: f32 = -70.0;
/// Both lift gates open over this many dB above their floor.
const GATE_FADE_DB: f32 = 10.0;
/// Full-band level for the lift gate: mean square over this window, then attack/release.
const BROAD_RMS_MS: f32 = 20.0;
const BROAD_ATT_MS: f32 = 10.0;
const BROAD_REL_MS: f32 = 150.0;
/// Detector mean-square window: ~2.5 periods of the band frequency, within these limits (ms).
const RMS_PERIODS: f32 = 2.5;
const RMS_MS: (f32, f32) = (1.0, 25.0);
/// Largest change of the applied gain per control block (dB): a dragged range or a band
/// switched off moves at most this fast (1 dB per 16 samples, ~3000 dB/s at 48 kHz).
const MAX_STEP_DB: f32 = 1.0;
/// Smaller moves of the applied gain do not redesign the bell.
const GAIN_EPS_DB: f32 = 1e-4;
/// Audio beyond ±this (+120 dBFS) is clipped, non-finite samples become 0.
const MAX_ABS: f32 = 1.0e6;

pub const DYNEQ_FREQ_HZ: (f32, f32) = (40.0, 16000.0);
pub const DYNEQ_Q: (f32, f32) = (0.3, 8.0);
pub const DYNEQ_THR_DB: (f32, f32) = (-70.0, 0.0);
pub const DYNEQ_RANGE_DB: (f32, f32) = (-18.0, 12.0);
pub const DYNEQ_ATT_MS: (f32, f32) = (0.5, 200.0);
pub const DYNEQ_REL_MS: (f32, f32) = (10.0, 2000.0);

/// One band. `range_db` < 0 cuts up to |range| while the band is above `thr_db`;
/// `range_db` > 0 lifts up to `range` while it is below `thr_db` (gated off in pauses).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynBand {
    pub on: bool,
    pub freq_hz: f32,
    pub q: f32,
    pub thr_db: f32,
    pub range_db: f32,
    pub att_ms: f32,
    pub rel_ms: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynEqParams {
    pub bands: [DynBand; DYNEQ_BANDS],
}

impl Default for DynEqParams {
    fn default() -> Self {
        let band = |on, freq_hz, q, thr_db, range_db, rel_ms| DynBand {
            on,
            freq_hz,
            q,
            thr_db,
            range_db,
            att_ms: 10.0,
            rel_ms,
        };
        Self {
            bands: [
                band(true, 450.0, 1.4, -30.0, -4.0, 150.0),
                band(true, 3500.0, 1.0, -40.0, 3.0, 200.0),
                band(false, 6500.0, 2.0, -30.0, -4.0, 150.0),
                band(false, 150.0, 1.0, -25.0, -3.0, 150.0),
            ],
        }
    }
}

/// Band-pass level detector: a TPT state-variable filter (A. Simper, Cytomic 2013) whose
/// band output and its quadrature partner (low − high)/2 are equal and 90° apart at the
/// centre, so their summed squares hold a steady tone's power without the 2·f ripple of a
/// squared band-pass. Off centre it reads up to ~1 dB high an octave away.
#[derive(Clone, Copy, Debug, Default)]
struct QuadDetector {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    s1: f32,
    s2: f32,
}

impl QuadDetector {
    fn set(&mut self, sample_rate: f32, freq: f32, q: f32) {
        let sr = sample_rate as f64;
        let g = (PI * (freq as f64).clamp(1.0, sr * 0.49) / sr).tan();
        let k = 1.0 / (q as f64).max(0.05);
        let a1 = 1.0 / (1.0 + g * (g + k));
        self.a1 = a1 as f32;
        self.a2 = (g * a1) as f32;
        self.a3 = (g * g * a1) as f32;
        self.k = k as f32;
    }

    /// Instantaneous power of the band (a steady tone at the centre reads its mean square).
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let v3 = x - self.s2;
        let v1 = self.a1 * self.s1 + self.a2 * v3;
        let v2 = self.s2 + self.a2 * self.s1 + self.a3 * v3;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 = 2.0 * v2 - self.s2;
        let band = self.k * v1;
        let high = x - band - v2;
        let quad = 0.5 * self.k * (v2 - high);
        0.5 * (band * band + quad * quad)
    }

    fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }

    /// Clears denormals, and the state as a whole if a NaN or infinity got in.
    fn flush(&mut self) {
        if !(self.s1.is_finite() && self.s2.is_finite()) {
            self.reset();
        }
        if self.s1.abs() < 1e-15 {
            self.s1 = 0.0;
        }
        if self.s2.abs() < 1e-15 {
            self.s2 = 0.0;
        }
    }
}

/// `over` dB past the threshold through a quadratic soft knee of `KNEE_DB`.
#[inline]
fn soft_excess(over: f32) -> f32 {
    let h = 0.5 * KNEE_DB;
    if over <= -h {
        0.0
    } else if over >= h {
        over
    } else {
        (over + h) * (over + h) / (2.0 * KNEE_DB)
    }
}

/// `x` limited to `r` (> 0) with a quadratic corner of width min(r, `RANGE_KNEE_DB`), so the
/// gain does not stop dead when it reaches the range (a kink there splatters sidebands).
#[inline]
fn soft_limit(x: f32, r: f32) -> f32 {
    let h = 0.5 * r.min(RANGE_KNEE_DB);
    if x <= r - h {
        x
    } else if x >= r + h {
        r
    } else {
        let d = x - (r - h);
        x - d * d / (4.0 * h)
    }
}

/// 0 at the floor, 1 from `GATE_FADE_DB` above it, smoothstep in between.
#[inline]
fn fade(db_above_floor: f32) -> f32 {
    let t = (db_above_floor / GATE_FADE_DB).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Target gain (dB) of band `p` for band level `lvl` and full-band level `broad` (both dB).
fn gain_computer(p: &DynBand, lvl: f32, broad: f32) -> f32 {
    let g = if p.range_db < 0.0 {
        -soft_limit(SLOPE * soft_excess(lvl - p.thr_db), -p.range_db)
    } else if p.range_db > 0.0 {
        let gate = fade(lvl - (p.thr_db - LIFT_GATE_BELOW_THR_DB)) * fade(broad - LIFT_FLOOR_DB);
        soft_limit(SLOPE * soft_excess(p.thr_db - lvl), p.range_db) * gate
    } else {
        0.0
    };
    if g.is_finite() {
        g
    } else {
        0.0
    }
}

#[derive(Clone, Copy)]
struct BandState {
    log_freq: Smoother,
    log_q: Smoother,
    angle: Angle,
    detector: QuadDetector,
    rms_coef: f32,
    /// Short mean square of the band.
    ms: f32,
    /// `ms` through attack/release.
    env: f32,
    att: f32,
    rel: f32,
    /// Gain applied right now (dB).
    gain_db: f32,
    filter: TptBiquad,
    /// The bell is running (gain is or was non-zero in this block).
    active: bool,
}

impl BandState {
    fn new(b: &DynBand, sample_rate: f32) -> Self {
        Self {
            log_freq: Smoother::new(b.freq_hz.log2()),
            log_q: Smoother::new(b.q.log2()),
            angle: Angle::new(sample_rate, b.freq_hz),
            detector: QuadDetector::default(),
            rms_coef: 1.0,
            ms: 0.0,
            env: 0.0,
            att: 1.0,
            rel: 1.0,
            gain_db: 0.0,
            filter: TptBiquad::default(),
            active: false,
        }
    }

    fn design_detector(&mut self, sample_rate: f32) {
        let f = self.log_freq.value().exp2();
        self.angle = Angle::new(sample_rate, f);
        self.detector.set(sample_rate, f, self.log_q.value().exp2());
        let ms = (RMS_PERIODS * 1000.0 / f).clamp(RMS_MS.0, RMS_MS.1);
        self.rms_coef = one_pole_coef(ms, sample_rate);
    }

    /// Bell at `gain_db`; `glide` > 1 spreads the change over that many samples.
    fn design_bell(&mut self, gain_db: f32, glide: usize) {
        let alpha = self.angle.alpha(self.log_q.value().exp2());
        let c = TptCoefs::from_biquad(peaking_amp_64(self.angle.cos, alpha, db_to_amp40(gain_db)));
        self.filter.glide(c, glide);
    }

    fn clear(&mut self) {
        self.detector.reset();
        self.ms = 0.0;
        self.env = 0.0;
    }
}

pub struct DynEq {
    params: DynEqParams,
    sample_rate: f32,
    bands: [BandState; DYNEQ_BANDS],
    broad_ms: f32,
    broad: f32,
    broad_rms: f32,
    broad_att: f32,
    broad_rel: f32,
    /// Samples left until the next control update.
    phase: usize,
}

impl DynEq {
    pub fn new(sample_rate: f32) -> Self {
        let params = DynEqParams::default();
        let mut d = Self {
            params,
            sample_rate,
            bands: std::array::from_fn(|i| BandState::new(&params.bands[i], sample_rate)),
            broad_ms: 0.0,
            broad: 0.0,
            broad_rms: 1.0,
            broad_att: 1.0,
            broad_rel: 1.0,
            phase: 0,
        };
        d.set_sample_rate(sample_rate);
        d
    }

    /// Gain band `i` applies right now (dB, negative = cut), for the UI.
    pub fn band_gain_db(&self, i: usize) -> f32 {
        self.bands.get(i).map_or(0.0, |b| b.gain_db)
    }

    fn set_times(&mut self) {
        let sr = self.sample_rate;
        for (b, p) in self.bands.iter_mut().zip(self.params.bands.iter()) {
            b.att = one_pole_coef(p.att_ms, sr);
            b.rel = one_pole_coef(p.rel_ms, sr);
        }
    }

    /// Once per control block: glides freq/Q, computes each band's gain from its level and
    /// sets the bell to glide there over the next `CTRL` samples.
    fn control(&mut self) {
        let sr = self.sample_rate;
        if !(self.broad.is_finite() && self.broad_ms.is_finite()) || self.broad < 1e-30 {
            self.broad = 0.0;
            self.broad_ms = 0.0;
        }
        let broad_db = power_to_db(self.broad);
        for (b, p) in self.bands.iter_mut().zip(self.params.bands.iter()) {
            let mut moved = false;
            if !(b.log_freq.is_settled() && b.log_q.is_settled()) {
                b.log_freq.next();
                b.log_q.next();
                b.design_detector(sr);
                moved = true;
            }
            if !(b.ms.is_finite() && b.env.is_finite()) {
                b.clear();
            }
            if b.env < 1e-30 {
                b.ms = 0.0;
                b.env = 0.0;
            }
            b.detector.flush();
            b.filter.flush();

            let target = if p.on { gain_computer(p, power_to_db(b.env), broad_db) } else { 0.0 };
            let prev = b.gain_db;
            let step = (target - prev).clamp(-MAX_STEP_DB, MAX_STEP_DB);
            let g = if target == 0.0 && prev.abs() <= MAX_STEP_DB {
                0.0
            } else if step.abs() < GAIN_EPS_DB {
                prev
            } else {
                prev + step
            };
            let wake = g != 0.0 || prev != 0.0;
            if wake && !b.active {
                // The bell at 0 dB passes the input whatever its state, so starting from a
                // cleared state is silent.
                b.filter.reset();
                b.design_bell(prev, 0);
            }
            if wake && (g != prev || moved) {
                b.design_bell(g, CTRL);
            }
            b.gain_db = g;
            b.active = wake;
        }
    }
}

impl Module for DynEq {
    type Params = DynEqParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = if sample_rate.is_finite() && sample_rate > 1000.0 { sample_rate } else { 48_000.0 };
        let sr = self.sample_rate;
        let ctrl_rate = sr / CTRL as f32;
        self.broad_rms = one_pole_coef(BROAD_RMS_MS, sr);
        self.broad_att = one_pole_coef(BROAD_ATT_MS, sr);
        self.broad_rel = one_pole_coef(BROAD_REL_MS, sr);
        let p = self.params;
        // Re-clamp the frequencies to the new Nyquist.
        self.set_params(&p);
        for b in self.bands.iter_mut() {
            b.log_freq.set_time(GLIDE_MS, ctrl_rate);
            b.log_q.set_time(GLIDE_MS, ctrl_rate);
        }
        self.reset();
    }

    fn set_params(&mut self, p: &DynEqParams) {
        let d = DynEqParams::default();
        let top = DYNEQ_FREQ_HZ.1.min(self.sample_rate * 0.45);
        for i in 0..DYNEQ_BANDS {
            let (s, df) = (p.bands[i], d.bands[i]);
            let band = DynBand {
                on: s.on,
                freq_hz: clamp_or(s.freq_hz, DYNEQ_FREQ_HZ.0, top, df.freq_hz.min(top)),
                q: clamp_or(s.q, DYNEQ_Q.0, DYNEQ_Q.1, df.q),
                thr_db: clamp_or(s.thr_db, DYNEQ_THR_DB.0, DYNEQ_THR_DB.1, df.thr_db),
                range_db: clamp_or(s.range_db, DYNEQ_RANGE_DB.0, DYNEQ_RANGE_DB.1, 0.0),
                att_ms: clamp_or(s.att_ms, DYNEQ_ATT_MS.0, DYNEQ_ATT_MS.1, df.att_ms),
                rel_ms: clamp_or(s.rel_ms, DYNEQ_REL_MS.0, DYNEQ_REL_MS.1, df.rel_ms),
            };
            let b = &mut self.bands[i];
            if band.on && !self.params.bands[i].on {
                // A band switched on starts from silence: no cut, and the lift stays gated.
                b.clear();
            }
            b.log_freq.set_target(band.freq_hz.log2());
            b.log_q.set_target(band.q.log2());
            self.params.bands[i] = band;
        }
        self.set_times();
    }

    fn params(&self) -> DynEqParams {
        self.params
    }

    fn reset(&mut self) {
        let sr = self.sample_rate;
        self.broad_ms = 0.0;
        self.broad = 0.0;
        self.phase = 0;
        for b in self.bands.iter_mut() {
            b.log_freq.snap();
            b.log_q.snap();
            b.design_detector(sr);
            b.clear();
            b.gain_db = 0.0;
            b.active = false;
            b.design_bell(0.0, 0);
            b.filter.reset();
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        let mut pos = 0;
        while pos < buf.len() {
            if self.phase == 0 {
                self.control();
                self.phase = CTRL;
            }
            let n = self.phase.min(buf.len() - pos);
            let seg = &mut buf[pos..pos + n];

            let (bm, ba, br) = (self.broad_rms, self.broad_att, self.broad_rel);
            for x in seg.iter_mut() {
                let v = if x.is_finite() { x.clamp(-MAX_ABS, MAX_ABS) } else { 0.0 };
                *x = v;
                self.broad_ms += (v * v - self.broad_ms) * bm;
                let c = if self.broad_ms > self.broad { ba } else { br };
                self.broad += (self.broad_ms - self.broad) * c;
            }
            // Side-chain: every detector hears the dry input, before any bell.
            for (b, p) in self.bands.iter_mut().zip(self.params.bands.iter()) {
                if !p.on {
                    continue;
                }
                for &x in seg.iter() {
                    let pw = b.detector.tick(x);
                    b.ms += (pw - b.ms) * b.rms_coef;
                    let c = if b.ms > b.env { b.att } else { b.rel };
                    b.env += (b.ms - b.env) * c;
                }
            }
            for b in self.bands.iter_mut() {
                if b.active {
                    for x in seg.iter_mut() {
                        *x = b.filter.tick(*x);
                    }
                }
            }
            pos += n;
            self.phase -= n;
        }
    }

    /// Deepest cut among the bands (positive dB); lifts are not reported here.
    fn gain_reduction_db(&self) -> f32 {
        self.bands.iter().fold(0.0f32, |m, b| m.max(-b.gain_db))
    }
}
