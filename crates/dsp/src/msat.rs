//! Three-band saturation: tape warmth on the lows and mids, a light sheen on the highs.
//!
//! One saturator on the whole voice turns its loud lows into a square-ish wave whose upper
//! harmonics land in the top octaves as grit, and every high component intermodulates with
//! the lows. Here two Linkwitz-Riley 4 crossovers split the voice into low, mid and high
//! bands; the low band is re-aligned with an allpass at the upper crossover, so the three
//! bands sum to an allpass of the input. Each band drives its own curve at 4× the sample
//! rate (first-order ADAA on top), and only the part the curve adds (its residual) is
//! filtered: the low band's residual is low-passed so its harmonics stay below the top band,
//! the mid band's at twice the upper crossover. The linear part of every band passes
//! untouched, so with all drives at 0 the module is an allpass. Dry/wet mixing happens per
//! band inside the oversampled path, so the dry signal is the same allpassed band sum and
//! mix never combs.
//!
//! Level: the curve has unit slope at zero, so quiet passages are left alone. Louder ones are
//! squashed by it; each band follows its own RMS (15 ms) and adds back what the curve takes
//! from a signal of that RMS (a table per curve, between a sine and Gaussian noise), so drive
//! changes the colour, not the loudness, and noise in the pauses is not raised.

use std::f32::consts::FRAC_1_SQRT_2;

use crate::oversample::Oversampled;
use crate::saturation::{adaa, antiderivative, shape, SatMode, TUBE_BIAS};
use crate::util::{allpass_64, clamp_or, db_to_lin, flush, highpass_64, lowpass_64, Angle, Smoother, TptBiquad, TptCoefs};
use crate::Module;

pub const MSAT_BANDS: usize = 3;
pub const MSAT_LO_XO_MIN: f32 = 100.0;
pub const MSAT_LO_XO_MAX: f32 = 1000.0;
pub const MSAT_HI_XO_MIN: f32 = 1500.0;
pub const MSAT_HI_XO_MAX: f32 = 8000.0;
/// Floor of `band_color_db`.
pub const MSAT_COLOR_FLOOR_DB: f32 = -90.0;

const FACTOR: usize = 4;
const BLOCK: usize = 64;
/// Crossover glide runs at this control rate (samples).
const CTRL: usize = 16;
const XO_GLIDE_MS: f32 = 25.0;
const GLIDE_MS: f32 = 20.0;
const MODE_FADE_MS: f32 = 10.0;
const Q: f32 = FRAC_1_SQRT_2;
/// Drive 100 % adds this much gain in front of the curve.
const MAX_DRIVE_DB: f32 = 24.0;
/// Extra gain in front of each band's curve: a voice has less level in the mids and far
/// less in the highs, so the same drive reaches the curve in every band.
const BAND_OFFSET_DB: [f32; MSAT_BANDS] = [0.0, 4.0, 6.0];
/// Below this drive (%) the curve fades in from clean, so drive 0 is exactly linear.
const FADE_IN_DRIVE: f32 = 10.0;
/// Low-band residual low-pass: this many times the lower crossover (at most the upper one).
const LO_COLOR_MULT: f32 = 5.0;
/// Mid-band residual low-pass: this many times the upper crossover.
const MID_COLOR_MULT: f32 = 2.0;
const DC_HZ: f64 = 10.0;
/// Level follower of the compensation (mean square, one pole).
const ENV_MS: f64 = 15.0;
/// Averaging window of the colour meter.
const METER_MS: f64 = 200.0;
const MS_FLOOR: f64 = 1e-20;
/// Compensation table: band RMS at the curve input (dB re the curve's knee), 1 dB steps.
const COMP_MIN_DB: f32 = -33.0;
const COMP_N: usize = 80;
const MODES: [SatMode; 3] = [SatMode::Tape, SatMode::Tube, SatMode::Hard];
/// How noise-like each band's waveform is taken to be (0 = sine, 1 = Gaussian) when the
/// compensation is worked out: voice lows are close to a sine, mids and highs (many
/// harmonics, fricatives) are peakier and are squashed earlier at the same RMS.
const GAUSS_SHARE: [f64; MSAT_BANDS] = [0.4, 0.8, 0.8];

type CompTables = [[f32; COMP_N]; 3];

#[inline]
fn mode_index(mode: SatMode) -> usize {
    match mode {
        SatMode::Tape => 0,
        SatMode::Tube => 1,
        SatMode::Hard => 2,
    }
}

/// Input/output power ratio of the normalized curve for `points` weighted by `w`, with the DC
/// the tube curve makes removed (as the band's DC blocker does).
fn power_ratio(mode: SatMode, rms: f64, points: impl Iterator<Item = (f64, f64)> + Clone) -> f64 {
    let off = TUBE_BIAS.tanh();
    let s0 = slope0(mode, off);
    let (mut sw, mut m1, mut m2) = (0.0, 0.0, 0.0);
    for (z, w) in points {
        let y = shape(mode, rms * z, off) / s0;
        sw += w;
        m1 += w * y;
        m2 += w * y * y;
    }
    let (m1, m2) = (m1 / sw, m2 / sw);
    rms * rms / (m2 - m1 * m1).max(MS_FLOOR)
}

/// Gain (dB) that brings a band of each RMS back to its level after the curve: a blend of
/// what a sine and Gaussian noise of that RMS need.
fn comp_tables(gauss_share: f64) -> CompTables {
    use std::f64::consts::{PI, SQRT_2};
    const SINE_STEPS: usize = 128;
    const GAUSS_STEPS: usize = 801;
    let sine = (0..SINE_STEPS).map(|j| (SQRT_2 * (2.0 * PI * j as f64 / SINE_STEPS as f64).sin(), 1.0));
    let gauss = (0..GAUSS_STEPS).map(|j| {
        let z = -8.0 + 16.0 * j as f64 / (GAUSS_STEPS - 1) as f64;
        (z, (-0.5 * z * z).exp())
    });
    std::array::from_fn(|m| {
        std::array::from_fn(|i| {
            let rms = 10f64.powf((COMP_MIN_DB as f64 + i as f64) / 20.0);
            let ds = 10.0 * power_ratio(MODES[m], rms, sine.clone()).log10();
            let dg = 10.0 * power_ratio(MODES[m], rms, gauss.clone()).log10();
            (ds + (dg - ds) * gauss_share) as f32
        })
    })
}

#[inline]
fn lookup(t: &[f32; COMP_N], db: f32) -> f32 {
    let pos = db - COMP_MIN_DB;
    if !(pos > 0.0) {
        return t[0];
    }
    let i = pos as usize;
    if i >= COMP_N - 1 {
        return t[COMP_N - 1];
    }
    let f = pos - i as f32;
    t[i] + (t[i + 1] - t[i]) * f
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultiSatParams {
    pub mode: SatMode,
    /// Low/mid crossover, Hz (100–1000).
    pub lo_xo_hz: f32,
    /// Mid/high crossover, Hz (1500–8000), raised to at least 2 × `lo_xo_hz`.
    pub hi_xo_hz: f32,
    /// Per-band drive, 0–100 %.
    pub drive_lo: f32,
    pub drive_mid: f32,
    pub drive_hi: f32,
    /// Dry/wet, 0–100 %.
    pub mix: f32,
}

impl Default for MultiSatParams {
    fn default() -> Self {
        Self { mode: SatMode::Tape, lo_xo_hz: 300.0, hi_xo_hz: 4000.0, drive_lo: 40.0, drive_mid: 20.0, drive_hi: 15.0, mix: 100.0 }
    }
}

/// Small-signal slope of a curve; residuals are normalized by it.
#[inline]
fn slope0(mode: SatMode, tube_offset: f64) -> f64 {
    match mode {
        SatMode::Tube => 1.0 - tube_offset * tube_offset,
        SatMode::Tape | SatMode::Hard => 1.0,
    }
}

/// Two Butterworth sections in a row: one Linkwitz-Riley 4 output.
#[inline]
fn lr4(f: &mut [TptBiquad; 2], x: f32) -> f32 {
    let y = f[0].tick(x);
    f[1].tick(y)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BandParams {
    mode: SatMode,
    drive: f32,
    offset_db: f32,
    /// 0–1.
    mix: f32,
    /// Residual low-pass, Hz; 0 = none.
    color_lp_hz: f32,
}

/// One band's curve, level compensation and dry/wet, run at the oversampled rate.
struct BandCore {
    params: BandParams,
    sample_rate: f32,
    drive: Smoother,
    mix: Smoother,
    gain: f32,
    inv_gain: f64,
    amount: f32,
    tube_offset: f64,
    x_prev: f64,
    f_prev: f64,
    /// The ADAA state is stale after an idle stretch (drive 0).
    stale: bool,
    old_mode: SatMode,
    f_prev_old: f64,
    fade: f32,
    fade_step: f32,
    dc_r: f32,
    dc_x1: f32,
    dc_y1: f32,
    lp: TptBiquad,
    lp_on: bool,
    tables: CompTables,
    env_coef: f64,
    env: f64,
    /// Level compensation, refreshed every `FACTOR` samples (once per base-rate sample).
    comp: f32,
    comp_tick: usize,
    meter_coef: f64,
    ms_in: f64,
    ms_color: f64,
    color_db: f32,
}

impl BandCore {
    fn new(sample_rate: f32, tables: CompTables) -> Self {
        let params = BandParams { mode: SatMode::Tape, drive: 0.0, offset_db: 0.0, mix: 1.0, color_lp_hz: 0.0 };
        let mut b = Self {
            params,
            sample_rate,
            drive: Smoother::new(0.0),
            mix: Smoother::new(1.0),
            gain: 1.0,
            inv_gain: 1.0,
            amount: 0.0,
            tube_offset: TUBE_BIAS.tanh(),
            x_prev: 0.0,
            f_prev: 0.0,
            stale: true,
            old_mode: params.mode,
            f_prev_old: 0.0,
            fade: 1.0,
            fade_step: 1.0,
            dc_r: 0.0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            lp: TptBiquad::default(),
            lp_on: false,
            tables,
            env_coef: 1.0,
            env: 0.0,
            comp: 1.0,
            comp_tick: 0,
            meter_coef: 1.0,
            ms_in: 0.0,
            ms_color: 0.0,
            color_db: MSAT_COLOR_FLOOR_DB,
        };
        b.set_sample_rate(sample_rate);
        b
    }

    fn refresh_drive(&mut self) {
        let d = self.drive.value();
        self.gain = db_to_lin(d * 0.01 * MAX_DRIVE_DB + self.params.offset_db);
        self.inv_gain = 1.0 / self.gain as f64;
        self.amount = (d / FADE_IN_DRIVE).min(1.0);
    }

    fn design_lp(&mut self, glide: usize) {
        let hz = self.params.color_lp_hz;
        self.lp_on = hz > 0.0;
        if self.lp_on {
            let c = TptCoefs::from_biquad(lowpass_64(Angle::new(self.sample_rate, hz), Q));
            self.lp.glide(c, glide);
        }
    }

    /// Back from idle: the curve restarts from the current input.
    fn wake(&mut self) {
        self.f_prev = antiderivative(self.params.mode, self.x_prev, self.tube_offset);
        self.fade = 1.0;
        self.stale = false;
    }

    /// Going idle: the residual is zero from here on.
    fn sleep(&mut self) {
        self.stale = true;
        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
        self.lp.reset();
        self.ms_color = 0.0;
    }

    #[inline]
    fn dc_block(&mut self, y: f32) -> f32 {
        let out = y - self.dc_x1 + self.dc_r * self.dc_y1;
        self.dc_x1 = y;
        self.dc_y1 = out;
        out
    }
}

impl Module for BandCore {
    type Params = BandParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.drive.set_time(GLIDE_MS, sample_rate);
        self.mix.set_time(GLIDE_MS, sample_rate);
        self.fade_step = 1.0 / (MODE_FADE_MS * 0.001 * sample_rate).max(1.0);
        self.dc_r = (1.0 - 2.0 * std::f64::consts::PI * DC_HZ / sample_rate as f64) as f32;
        self.env_coef = 1.0 - (-1000.0 / (ENV_MS * sample_rate as f64)).exp();
        self.meter_coef = 1.0 - (-1000.0 / (METER_MS * sample_rate as f64)).exp();
        self.design_lp(0);
        self.reset();
    }

    fn set_params(&mut self, p: &BandParams) {
        let old = self.params;
        self.params = *p;
        self.drive.set_target(p.drive);
        self.mix.set_target(p.mix);
        if p.offset_db != old.offset_db {
            self.refresh_drive();
        }
        if p.mode != old.mode && !self.stale {
            // The curve that was playing fades out while the new one fades in.
            self.old_mode = old.mode;
            self.f_prev_old = self.f_prev;
            self.fade = 0.0;
            self.f_prev = antiderivative(p.mode, self.x_prev, self.tube_offset);
        }
        if p.color_lp_hz != old.color_lp_hz {
            self.design_lp(BLOCK * FACTOR);
        }
    }

    fn params(&self) -> BandParams {
        self.params
    }

    fn reset(&mut self) {
        self.drive.snap();
        self.mix.snap();
        self.refresh_drive();
        self.x_prev = 0.0;
        self.f_prev = 0.0;
        self.old_mode = self.params.mode;
        self.f_prev_old = 0.0;
        self.fade = 1.0;
        self.sleep();
        self.design_lp(0);
        self.env = 0.0;
        self.comp = 1.0;
        self.comp_tick = 0;
        self.ms_in = 0.0;
        self.color_db = MSAT_COLOR_FLOOR_DB;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let mode = self.params.mode;
        let off = self.tube_offset;
        let s0 = slope0(mode, off);
        let table = self.tables[mode_index(mode)];
        let (ke, km) = (self.env_coef, self.meter_coef);
        for v in buf.iter_mut() {
            if !self.drive.is_settled() {
                self.drive.next();
                self.refresh_drive();
            }
            let mix = self.mix.next();
            let x = *v;
            let xs = (x * self.gain) as f64;
            let amount = self.amount;
            let xd = x as f64;
            self.env += (xd * xd - self.env) * ke;
            self.ms_in += (xd * xd - self.ms_in) * km;
            let wet = if amount > 0.0 {
                if self.stale {
                    self.wake();
                }
                // What a linear curve would give through the same ADAA step.
                let lin = 0.5 * (xs + self.x_prev);
                let mut c = (adaa(mode, xs, self.x_prev, &mut self.f_prev, off) - s0 * lin) / s0;
                if self.fade < 1.0 {
                    let om = self.old_mode;
                    let so = slope0(om, off);
                    let co = (adaa(om, xs, self.x_prev, &mut self.f_prev_old, off) - so * lin) / so;
                    let t = self.fade as f64;
                    self.fade = (self.fade + self.fade_step).min(1.0);
                    c = co + (c - co) * t;
                }
                let mut r = (c * self.inv_gain) as f32 * amount;
                r = self.dc_block(r);
                if self.lp_on {
                    r = self.lp.tick(r);
                }
                if self.comp_tick == 0 {
                    let g = self.gain as f64;
                    let rms_db = (10.0 * (self.env * g * g).max(MS_FLOOR).log10()) as f32;
                    self.comp = db_to_lin(lookup(&table, rms_db) * amount);
                }
                let rc = (r * self.comp) as f64;
                self.ms_color += (rc * rc - self.ms_color) * km;
                self.comp * (x + r)
            } else {
                if !self.stale {
                    self.sleep();
                }
                self.comp = 1.0;
                x
            };
            self.comp_tick = if self.comp_tick == 0 { FACTOR - 1 } else { self.comp_tick - 1 };
            self.x_prev = xs;
            *v = x + (wet - x) * mix;
        }
        self.dc_x1 = flush(self.dc_x1);
        self.dc_y1 = flush(self.dc_y1);
        self.lp.flush();
        self.color_db = if self.ms_in > MS_FLOOR && self.ms_color > 0.0 {
            ((10.0 * (self.ms_color / self.ms_in).log10()) as f32).clamp(MSAT_COLOR_FLOOR_DB, 20.0)
        } else {
            MSAT_COLOR_FLOOR_DB
        };
    }
}

/// Multiband saturation: tape/tube/hard saturation with its own drive per band (low,
/// mid, high), level-compensated, at 4× oversampling. `latency_samples` is 0 (≈3 samples of
/// group delay from the half-band filters, as in `Saturation`).
pub struct MultiSat {
    params: MultiSatParams,
    sample_rate: f32,
    lo_xo: Smoother,
    hi_xo: Smoother,
    lo_lp: [TptBiquad; 2],
    lo_hp: [TptBiquad; 2],
    hi_lp: [TptBiquad; 2],
    hi_hp: [TptBiquad; 2],
    /// Re-aligns the low band with the upper crossover it never passed.
    lo_ap: TptBiquad,
    bands: [Oversampled<BandCore>; MSAT_BANDS],
    scratch: [[f32; BLOCK]; MSAT_BANDS],
    ctrl: usize,
}

impl MultiSat {
    pub fn new(sample_rate: f32) -> Self {
        let params = MultiSatParams::default();
        let mut m = Self {
            params,
            sample_rate,
            lo_xo: Smoother::new(params.lo_xo_hz.log2()),
            hi_xo: Smoother::new(params.hi_xo_hz.log2()),
            lo_lp: [TptBiquad::default(); 2],
            lo_hp: [TptBiquad::default(); 2],
            hi_lp: [TptBiquad::default(); 2],
            hi_hp: [TptBiquad::default(); 2],
            lo_ap: TptBiquad::default(),
            bands: {
                std::array::from_fn(|b| Oversampled::new(BandCore::new(sample_rate, comp_tables(GAUSS_SHARE[b])), sample_rate, FACTOR))
            },
            scratch: [[0.0; BLOCK]; MSAT_BANDS],
            ctrl: 0,
        };
        m.set_sample_rate(sample_rate);
        m.set_params(&params);
        m.reset();
        m
    }

    /// Energy the curve adds in each band (low, mid, high), dB relative to the band's input
    /// over the last ~200 ms; `MSAT_COLOR_FLOOR_DB` when a band is clean or silent.
    pub fn band_color_db(&self) -> [f32; MSAT_BANDS] {
        std::array::from_fn(|b| self.bands[b].inner().color_db)
    }

    fn push_bands(&mut self) {
        let p = self.params;
        let drives = [p.drive_lo, p.drive_mid, p.drive_hi];
        let top = 0.45 * self.sample_rate;
        let color = [(LO_COLOR_MULT * p.lo_xo_hz).min(p.hi_xo_hz).min(top), (MID_COLOR_MULT * p.hi_xo_hz).min(top), 0.0];
        for b in 0..MSAT_BANDS {
            let bp = BandParams { mode: p.mode, drive: drives[b], offset_db: BAND_OFFSET_DB[b], mix: p.mix * 0.01, color_lp_hz: color[b] };
            self.bands[b].set_params(&bp);
        }
    }

    /// Crossover filters for the current (gliding) frequencies; `glide` 0 jumps.
    fn design(&mut self, glide: usize) {
        let sr = self.sample_rate;
        let f1 = self.lo_xo.value().exp2().min(0.45 * sr);
        let f2 = self.hi_xo.value().exp2().min(0.45 * sr);
        let (a1, a2) = (Angle::new(sr, f1), Angle::new(sr, f2));
        let lp1 = TptCoefs::from_biquad(lowpass_64(a1, Q));
        let hp1 = TptCoefs::from_biquad(highpass_64(a1, Q));
        let lp2 = TptCoefs::from_biquad(lowpass_64(a2, Q));
        let hp2 = TptCoefs::from_biquad(highpass_64(a2, Q));
        let ap2 = TptCoefs::from_biquad(allpass_64(a2, Q));
        let apply = |f: &mut TptBiquad, c: TptCoefs| if glide > 0 { f.glide(c, glide) } else { f.set(c) };
        for i in 0..2 {
            apply(&mut self.lo_lp[i], lp1);
            apply(&mut self.lo_hp[i], hp1);
            apply(&mut self.hi_lp[i], lp2);
            apply(&mut self.hi_hp[i], hp2);
        }
        apply(&mut self.lo_ap, ap2);
    }

    fn filters(&mut self) -> impl Iterator<Item = &mut TptBiquad> {
        self.lo_lp.iter_mut().chain(self.lo_hp.iter_mut()).chain(self.hi_lp.iter_mut()).chain(self.hi_hp.iter_mut()).chain(std::iter::once(&mut self.lo_ap))
    }
}

impl Module for MultiSat {
    type Params = MultiSatParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let ctrl = sample_rate / CTRL as f32;
        self.lo_xo.set_time(XO_GLIDE_MS, ctrl);
        self.hi_xo.set_time(XO_GLIDE_MS, ctrl);
        for b in self.bands.iter_mut() {
            b.set_sample_rate(sample_rate);
        }
        self.push_bands();
        self.reset();
    }

    fn set_params(&mut self, p: &MultiSatParams) {
        let lo = clamp_or(p.lo_xo_hz, MSAT_LO_XO_MIN, MSAT_LO_XO_MAX, 300.0);
        let hi = clamp_or(p.hi_xo_hz, MSAT_HI_XO_MIN, MSAT_HI_XO_MAX, 4000.0).max(2.0 * lo);
        self.params = MultiSatParams {
            mode: p.mode,
            lo_xo_hz: lo,
            hi_xo_hz: hi,
            drive_lo: clamp_or(p.drive_lo, 0.0, 100.0, 0.0),
            drive_mid: clamp_or(p.drive_mid, 0.0, 100.0, 0.0),
            drive_hi: clamp_or(p.drive_hi, 0.0, 100.0, 0.0),
            mix: clamp_or(p.mix, 0.0, 100.0, 0.0),
        };
        self.lo_xo.set_target(lo.log2());
        self.hi_xo.set_target(hi.log2());
        self.push_bands();
    }

    fn params(&self) -> MultiSatParams {
        self.params
    }

    fn reset(&mut self) {
        self.lo_xo.snap();
        self.hi_xo.snap();
        self.design(0);
        self.filters().for_each(|f| f.reset());
        for b in self.bands.iter_mut() {
            b.reset();
        }
        self.ctrl = 0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        for chunk in buf.chunks_mut(BLOCK) {
            let n = chunk.len();
            for (i, &x) in chunk.iter().enumerate() {
                if self.ctrl == 0 {
                    self.ctrl = CTRL;
                    if !(self.lo_xo.is_settled() && self.hi_xo.is_settled()) {
                        self.lo_xo.next();
                        self.hi_xo.next();
                        self.design(CTRL);
                    }
                }
                self.ctrl -= 1;
                let lo = lr4(&mut self.lo_lp, x);
                let up = lr4(&mut self.lo_hp, x);
                self.scratch[0][i] = self.lo_ap.tick(lo);
                self.scratch[1][i] = lr4(&mut self.hi_lp, up);
                self.scratch[2][i] = lr4(&mut self.hi_hp, up);
            }
            for (band, s) in self.bands.iter_mut().zip(self.scratch.iter_mut()) {
                band.process(&mut s[..n]);
            }
            for (i, out) in chunk.iter_mut().enumerate() {
                *out = self.scratch[0][i] + self.scratch[1][i] + self.scratch[2][i];
            }
        }
        self.filters().for_each(|f| f.flush());
    }
}
