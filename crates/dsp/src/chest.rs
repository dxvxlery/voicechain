//! Psychoacoustic bass: harmonics of the low fundamentals instead of a low-end boost.
//!
//! Side chain: 4th-order Butterworth low-pass at `freq_hz`, 4th-order Butterworth high-pass
//! at 40 Hz (rumble gets no harmonics), then a Hilbert pair. The analytic signal p + jq of the
//! band gives its instantaneous phase φ; Re((p + jq)ⁿ) / |p + jq|ⁿ⁻¹ = env·cos(nφ) is a pure
//! n-th harmonic at the band's own level, so a quiet and a loud voice get the same relative
//! amount. The 2nd and 3rd harmonics are band-passed to `freq_hz`..4·`freq_hz` and added.
//!
//! Tighten turns the original band down with a 4th-order low shelf (two RBJ shelves) whose
//! corner sits a little above `freq_hz`, so the whole band below `freq_hz` gets close to the
//! full −6 dB. A shelf at 0 dB is the identity, so at amount 0 and tighten 0 the module is an
//! exact passthrough without a bypass switch, and the rest of the spectrum stays flat.

use crate::util::{clamp_or, db_to_amp40, flush, highpass_64, low_shelf_bilinear_64, lowpass_64, one_pole_coef, Angle, Smoother, TptBiquad, TptCoefs};
use crate::Module;

const CTRL: usize = 32;
const GLIDE_MS: f32 = 30.0;
const AMOUNT_MS: f32 = 20.0;
const MIN_HZ: f32 = 60.0;
const MAX_HZ: f32 = 250.0;
/// Side-chain high-pass: content below it gets no harmonics.
const RUMBLE_HZ: f32 = 40.0;
/// Shelf corner relative to `freq_hz`: at 1.2 the band below `freq_hz` is within ~1 dB of
/// the full cut and 2·`freq_hz` is down only ~0.4 dB.
const SHELF_RATIO: f32 = 1.2;
/// Upper edge of the harmonic band relative to `freq_hz`.
const TOP_RATIO: f32 = 4.0;
/// Most the bass under the note is cut at «Подтянуть низ» 100 %.
pub const CHEST_MAX_TIGHTEN_DB: f32 = 6.0;
const MAX_TIGHTEN_DB: f32 = CHEST_MAX_TIGHTEN_DB;
/// Level of the 2nd and 3rd harmonic relative to the band envelope at amount 100 %.
const K2: f64 = 0.45;
const K3: f64 = 0.3;
/// Averaging of the band power before and after the rumble high-pass. Their ratio squared
/// weights the harmonics: a tone in the band keeps ~1, a 35 Hz rumble falls to ~0.07.
const RATIO_MS: f32 = 20.0;
const METER_MS: f32 = 300.0;
const METER_FLOOR_DB: f32 = -100.0;
/// Inputs are limited to this magnitude (+180 dBFS) so nothing overflows.
const HUGE: f32 = 1e9;
const BW4_Q: [f32; 2] = [0.541_196_1, 1.306_563];
/// Hilbert allpass pairs (O. Niemitalo); 90° ± 0.7° from 30 Hz up at 44.1–48 kHz.
const HILBERT_A: [f32; 4] = [0.692_387_8, 0.936_065_4, 0.988_229_5, 0.998_748_8];
const HILBERT_B: [f32; 4] = [0.402_192_1, 0.856_171_1, 0.972_291, 0.995_288_5];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChestParams {
    /// Added harmonics, 0–100 %.
    pub amount: f32,
    /// Upper edge of the band that gets harmonics, 60–250 Hz.
    pub freq_hz: f32,
    /// How far the original band below `freq_hz` is turned down, 0–100 % (up to −6 dB).
    pub tighten: f32,
}

impl Default for ChestParams {
    fn default() -> Self {
        Self { amount: 40.0, freq_hz: 120.0, tighten: 0.0 }
    }
}

#[derive(Clone, Copy, Default)]
struct Allpass2 {
    c: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Allpass2 {
    /// (c − z⁻²) / (1 − c·z⁻²)
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.c * (x + self.y2) - self.x2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    fn flush(&mut self) {
        self.x1 = flush(self.x1);
        self.x2 = flush(self.x2);
        self.y1 = flush(self.y1);
        self.y2 = flush(self.y2);
    }
}

#[derive(Clone, Copy, Default)]
struct Hilbert {
    a: [Allpass2; 4],
    b: [Allpass2; 4],
    delayed: f32,
}

impl Hilbert {
    fn new() -> Self {
        let mut h = Self::default();
        for (s, &c) in h.a.iter_mut().zip(HILBERT_A.iter()) {
            s.c = c * c;
        }
        for (s, &c) in h.b.iter_mut().zip(HILBERT_B.iter()) {
            s.c = c * c;
        }
        h
    }

    /// In-phase and quadrature parts of `x`.
    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        let p = self.a.iter_mut().fold(x, |v, s| s.tick(v));
        let q = self.b.iter_mut().fold(x, |v, s| s.tick(v));
        let pd = self.delayed;
        self.delayed = p;
        (pd, q)
    }

    fn flush(&mut self) {
        self.a.iter_mut().chain(self.b.iter_mut()).for_each(Allpass2::flush);
        self.delayed = flush(self.delayed);
    }
}

pub struct Chest {
    params: ChestParams,
    sample_rate: f32,
    log_freq: Smoother,
    tight: Smoother,
    amount: Smoother,
    shelf: [TptBiquad; 2],
    band_lp: [TptBiquad; 2],
    band_hp: [TptBiquad; 2],
    harm_hp: [TptBiquad; 2],
    harm_lp: [TptBiquad; 2],
    hilbert: Hilbert,
    side_on: bool,
    ratio_coef: f64,
    ms_band: f64,
    ms_clean: f64,
    meter_coef: f64,
    ms_in: f64,
    ms_harm: f64,
    harmonics_db: f32,
    left: usize,
}

impl Chest {
    pub fn new(sample_rate: f32) -> Self {
        let p = ChestParams::default();
        let mut c = Self {
            params: p,
            sample_rate,
            log_freq: Smoother::new(p.freq_hz.log2()),
            tight: Smoother::new(p.tighten * 0.01),
            amount: Smoother::new(p.amount * 0.01),
            shelf: [TptBiquad::default(); 2],
            band_lp: [TptBiquad::default(); 2],
            band_hp: [TptBiquad::default(); 2],
            harm_hp: [TptBiquad::default(); 2],
            harm_lp: [TptBiquad::default(); 2],
            hilbert: Hilbert::new(),
            side_on: true,
            ratio_coef: 1.0,
            ms_band: 0.0,
            ms_clean: 0.0,
            meter_coef: 1.0,
            ms_in: 0.0,
            ms_harm: 0.0,
            harmonics_db: METER_FLOOR_DB,
            left: 0,
        };
        c.set_sample_rate(sample_rate);
        c
    }

    /// Added harmonic level relative to the input, dB (−100 when silent or off), ~300 ms average.
    pub fn harmonics_db(&self) -> f32 {
        self.harmonics_db
    }

    /// Designs the frequency-dependent filters; `glide` spreads the change over that many samples.
    fn design(&mut self, glide: usize) {
        let sr = self.sample_rate;
        let f = self.log_freq.value().exp2();
        let band = Angle::new(sr, f);
        let top = Angle::new(sr, f * TOP_RATIO);
        let corner = Angle::new(sr, f * SHELF_RATIO);
        let amp = db_to_amp40(-0.5 * MAX_TIGHTEN_DB * self.tight.value());
        for (k, &q) in BW4_Q.iter().enumerate() {
            self.band_lp[k].glide(TptCoefs::from_biquad(lowpass_64(band, q)), glide);
            self.harm_hp[k].glide(TptCoefs::from_biquad(highpass_64(band, q)), glide);
            self.harm_lp[k].glide(TptCoefs::from_biquad(lowpass_64(top, q)), glide);
            let shelf = low_shelf_bilinear_64(corner.cos, corner.alpha(q), amp);
            self.shelf[k].glide(TptCoefs::from_biquad(shelf), glide);
        }
    }

    fn reset_side(&mut self) {
        for s in self.band_lp.iter_mut().chain(self.band_hp.iter_mut()).chain(self.harm_hp.iter_mut()).chain(self.harm_lp.iter_mut()) {
            s.reset();
        }
        self.hilbert = Hilbert::new();
        self.ms_band = 0.0;
        self.ms_clean = 0.0;
    }

    fn control(&mut self) {
        if !self.log_freq.is_settled() || !self.tight.is_settled() {
            self.log_freq.next();
            self.tight.next();
            self.design(CTRL);
        }
        let on = !(self.amount.target() == 0.0 && self.amount.is_settled());
        if on && !self.side_on {
            self.reset_side();
        }
        self.side_on = on;
    }

    /// Raw 2nd + 3rd harmonics of the band in `side`, at full amount, written back in place.
    #[inline]
    fn generate(&mut self, side: &mut [f32]) {
        for s in self.band_lp.iter_mut() {
            side.iter_mut().for_each(|v| *v = s.tick(*v));
        }
        let mut band = [0.0f32; CTRL];
        band[..side.len()].copy_from_slice(side);
        for s in self.band_hp.iter_mut() {
            side.iter_mut().for_each(|v| *v = s.tick(*v));
        }
        for (v, b) in side.iter_mut().zip(band.iter()) {
            self.ms_band += ((*b as f64).powi(2) - self.ms_band) * self.ratio_coef;
            self.ms_clean += ((*v as f64).powi(2) - self.ms_clean) * self.ratio_coef;
            let (p, q) = self.hilbert.tick(*v);
            let (p, q) = (p as f64, q as f64);
            let (p2, q2) = (p * p, q * q);
            let e2 = p2 + q2;
            let raw = if e2 > 1e-30 && self.ms_band > 1e-30 {
                let r = (self.ms_clean / self.ms_band).min(1.0);
                // env·cos 2φ = (p² − q²)/env, env·cos 3φ = p·(p² − 3q²)/env².
                r * r * (K2 * (p2 - q2) / e2.sqrt() + K3 * p * (p2 - 3.0 * q2) / e2)
            } else {
                0.0
            };
            *v = raw as f32;
        }
        for s in self.harm_hp.iter_mut().chain(self.harm_lp.iter_mut()) {
            side.iter_mut().for_each(|v| *v = s.tick(*v));
        }
    }

    /// One stretch of at most `CTRL` samples with fixed control state, stage by stage.
    fn run(&mut self, buf: &mut [f32]) {
        let n = buf.len();
        let mut side = [0.0f32; CTRL];
        let side = &mut side[..n];
        for (x, s) in buf.iter_mut().zip(side.iter_mut()) {
            let input = if x.is_finite() { x.clamp(-HUGE, HUGE) } else { 0.0 };
            self.ms_in += ((input as f64).powi(2) - self.ms_in) * self.meter_coef;
            *x = input;
            *s = input;
        }
        for s in self.shelf.iter_mut() {
            buf.iter_mut().for_each(|v| *v = s.tick(*v));
        }
        if self.side_on {
            self.generate(side);
            for (y, h) in buf.iter_mut().zip(side.iter()) {
                let added = self.amount.next() * h;
                self.ms_harm += ((added as f64).powi(2) - self.ms_harm) * self.meter_coef;
                *y += added;
            }
        } else {
            for _ in 0..n {
                self.amount.next();
                self.ms_harm -= self.ms_harm * self.meter_coef;
            }
        }
    }
}

impl Module for Chest {
    type Params = ChestParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = clamp_or(sample_rate, 8000.0, 768_000.0, 48_000.0);
        let sr = self.sample_rate;
        self.log_freq.set_time(GLIDE_MS, sr / CTRL as f32);
        self.tight.set_time(GLIDE_MS, sr / CTRL as f32);
        self.amount.set_time(AMOUNT_MS, sr);
        self.ratio_coef = one_pole_coef(RATIO_MS, sr) as f64;
        self.meter_coef = one_pole_coef(METER_MS, sr) as f64;
        let rumble = Angle::new(sr, RUMBLE_HZ);
        for (s, &q) in self.band_hp.iter_mut().zip(BW4_Q.iter()) {
            s.set(TptCoefs::from_biquad(highpass_64(rumble, q)));
        }
        self.reset();
    }

    fn set_params(&mut self, p: &ChestParams) {
        let d = ChestParams::default();
        self.params = ChestParams {
            amount: clamp_or(p.amount, 0.0, 100.0, d.amount),
            freq_hz: clamp_or(p.freq_hz, MIN_HZ, MAX_HZ, d.freq_hz),
            tighten: clamp_or(p.tighten, 0.0, 100.0, d.tighten),
        };
        self.log_freq.set_target(self.params.freq_hz.log2());
        self.tight.set_target(self.params.tighten * 0.01);
        self.amount.set_target(self.params.amount * 0.01);
    }

    fn params(&self) -> ChestParams {
        self.params
    }

    fn reset(&mut self) {
        self.log_freq.snap();
        self.tight.snap();
        self.amount.snap();
        self.design(0);
        for s in self.shelf.iter_mut() {
            s.reset();
        }
        self.reset_side();
        self.side_on = self.amount.target() > 0.0;
        self.ms_in = 0.0;
        self.ms_harm = 0.0;
        self.harmonics_db = METER_FLOOR_DB;
        self.left = 0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let mut pos = 0;
        while pos < buf.len() {
            if self.left == 0 {
                self.control();
                self.left = CTRL;
            }
            let n = self.left.min(buf.len() - pos);
            self.left -= n;
            self.run(&mut buf[pos..pos + n]);
            pos += n;
        }
        for s in self.shelf.iter_mut().chain(self.band_lp.iter_mut()).chain(self.band_hp.iter_mut()).chain(self.harm_hp.iter_mut()).chain(self.harm_lp.iter_mut()) {
            s.flush();
        }
        self.hilbert.flush();
        if self.ms_in < 1e-300 {
            self.ms_in = 0.0;
        }
        if self.ms_harm < 1e-300 {
            self.ms_harm = 0.0;
        }
        self.harmonics_db = if self.ms_in > 1e-20 && self.ms_harm > 0.0 {
            ((10.0 * (self.ms_harm / self.ms_in).log10()) as f32).max(METER_FLOOR_DB)
        } else {
            METER_FLOOR_DB
        };
    }
}
