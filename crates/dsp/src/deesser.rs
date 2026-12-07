use std::f32::consts::FRAC_1_SQRT_2;

use crate::svf::{Svf, SvfCoefs};
use crate::util::{
    clamp_or, db_to_amp40, flush, high_shelf_amp, lin_to_db, one_pole_coef, peaking_amp, power_to_db, Angle,
    Smoother,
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
/// Ratio detection: dB of reduction per dB the band's share exceeds `ratio_db`.
const RATIO_SLOPE: f32 = 1.5;
/// Ratio detection compares mean powers over a few pitch periods (peak envelopes would
/// read each glottal pulse's high-frequency burst as sibilance); the reduction then lets
/// go at `release_ms`.
const RATIO_AVG_MS: f32 = 8.0;
/// Ratio detection ignores a band quieter than this (room hiss), fading out over ~5 dB.
const RATIO_QUIET_DB: f32 = -60.0;
const RATIO_QUIET_SLOPE: f32 = 2.0;
pub const DEESS_RATIO_DB: (f32, f32) = (-30.0, 0.0);

/// Auto frequency: a bank of narrow band-passes over 4–10 kHz finds the loudest part of
/// each "s"; the centre glides there slowly, only while sibilance is present.
pub const DEESS_AUTO_LO_HZ: f32 = 4000.0;
pub const DEESS_AUTO_HI_HZ: f32 = 10000.0;
const BANK: usize = 7;
const BANK_Q: f32 = 4.0;
const BANK_ENV_MS: f32 = 3.0;
/// The bank's strongest band must hold this share of the full-band power to count as an "s".
const BANK_SHARE_DB: f32 = -15.0;
const BANK_QUIET_DB: f32 = -70.0;
const TRACK_AVG_MS: f32 = 60.0;
const TRACK_GLIDE_MS: f32 = 150.0;
const TRACK_STEP_OCT: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeEssShape {
    /// Dynamic bell: only the sibilant band is cut, the rest of the spectrum is untouched.
    Bell,
    /// Split-band style: everything above the frequency is turned down.
    Shelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeEssDetect {
    /// The band's level against `threshold_db` (weighted by its share, see `RELATIVE_FLOOR_DB`).
    Level,
    /// The band's share of the full signal against `ratio_db`: the same "s" is cut the same
    /// whether it is spoken softly or loudly, and a loud vowel never triggers it.
    Ratio,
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
    pub detect: DeEssDetect,
    /// Ratio detection only: the band's share of the full signal (dB) where reduction starts.
    pub ratio_db: f32,
    /// Follow the loudest sibilance between 4 and 10 kHz instead of staying at `freq_hz`.
    pub auto_freq: bool,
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
            detect: DeEssDetect::Level,
            ratio_db: -10.0,
            auto_freq: false,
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
    detector: Svf,
    cut: Svf,
    env: f32,
    full_env: f32,
    band_pow: f32,
    full_pow_env: f32,
    pow_coef: f32,
    ratio_held: f32,
    ratio_release: f32,
    attack: f32,
    release: f32,
    /// Per-control-block coefficient smoothing a growing reduction.
    gr_attack: f32,
    gr_db: f32,
    // auto frequency
    bank: [Svf; BANK],
    bank_log: [f32; BANK],
    bank_pow: [f32; BANK],
    bank_avg: [f32; BANK],
    full_pow: f32,
    bank_coef: f32,
    track_avg: f32,
    track_glide: f32,
    track_log: f32,
}

impl DeEsser {
    pub fn new(sample_rate: f32) -> Self {
        let params = DeEsserParams::default();
        let mut d = Self {
            params,
            sample_rate,
            log_freq: Smoother::new(params.freq_hz.log2()),
            detector: Svf::default(),
            cut: Svf::default(),
            env: 0.0,
            full_env: 0.0,
            band_pow: 0.0,
            full_pow_env: 0.0,
            pow_coef: 1.0,
            ratio_held: 0.0,
            ratio_release: 1.0,
            attack: 1.0,
            release: 1.0,
            gr_attack: 1.0,
            gr_db: 0.0,
            bank: [Svf::default(); BANK],
            bank_log: [0.0; BANK],
            bank_pow: [0.0; BANK],
            bank_avg: [0.0; BANK],
            full_pow: 0.0,
            bank_coef: 1.0,
            track_avg: 1.0,
            track_glide: 1.0,
            track_log: params.freq_hz.log2(),
        };
        d.set_sample_rate(sample_rate);
        d
    }

    /// Centre frequency in use right now (moves in auto mode).
    pub fn freq_hz(&self) -> f32 {
        self.log_freq.value().exp2()
    }

    fn set_times(&mut self) {
        self.attack = one_pole_coef(DETECT_ATTACK_MS, self.sample_rate);
        self.pow_coef = one_pole_coef(RATIO_AVG_MS, self.sample_rate);
        self.ratio_release = one_pole_coef(self.params.release_ms, self.sample_rate / CTRL as f32);
        self.release = one_pole_coef(self.params.release_ms, self.sample_rate);
        self.gr_attack = one_pole_coef(self.params.attack_ms, self.sample_rate / CTRL as f32);
    }

    fn auto_range(&self) -> (f32, f32) {
        let hi = DEESS_AUTO_HI_HZ.min(self.sample_rate * 0.45);
        (DEESS_AUTO_LO_HZ.min(hi).log2(), hi.log2())
    }

    fn design_detector(&mut self) {
        let f = self.log_freq.value().exp2();
        self.detector.set(match self.params.shape {
            DeEssShape::Bell => {
                SvfCoefs::bandpass(self.sample_rate, f, octaves_to_q(self.params.width_oct) / DETECT_WIDER)
            }
            DeEssShape::Shelf => SvfCoefs::highpass(self.sample_rate, f, FRAC_1_SQRT_2),
        });
    }

    /// The same matched bell or shelf as before, run as an SVF so the gain can move every
    /// control block without disturbing the filter state.
    fn design_cut(&mut self) {
        let f = self.log_freq.value().exp2();
        let a = Angle::new(self.sample_rate, f);
        let amp = db_to_amp40(-self.gr_db);
        let q = match self.params.shape {
            DeEssShape::Bell => octaves_to_q(self.params.width_oct),
            DeEssShape::Shelf => FRAC_1_SQRT_2,
        };
        let biquad = match self.params.shape {
            DeEssShape::Bell => peaking_amp(a.cos, a.alpha(q), amp),
            DeEssShape::Shelf => high_shelf_amp(a.cos, a.alpha(q), amp),
        };
        let svf = SvfCoefs::from_biquad(&biquad).unwrap_or_else(|| SvfCoefs::bell(self.sample_rate, f, q, -self.gr_db));
        self.cut.set(svf);
    }

    fn design_bank(&mut self) {
        let (lo, hi) = self.auto_range();
        for i in 0..BANK {
            let l = lo + (hi - lo) * i as f32 / (BANK - 1) as f32;
            self.bank_log[i] = l;
            self.bank[i].set(SvfCoefs::bandpass(self.sample_rate, l.exp2(), BANK_Q));
        }
    }

    /// Moves the centre towards the loudest band of the current "s" (control rate).
    fn track(&mut self) {
        let best = (0..BANK).fold(0, |b, i| if self.bank_pow[i] > self.bank_pow[b] { i } else { b });
        let quiet = 10f32.powf(BANK_QUIET_DB / 10.0);
        let share = 10f32.powf(BANK_SHARE_DB / 10.0);
        if !(self.bank_pow[best] > quiet && self.bank_pow[best] > self.full_pow * share) {
            return;
        }
        for i in 0..BANK {
            self.bank_avg[i] += (self.bank_pow[i] - self.bank_avg[i]) * self.track_avg;
        }
        let k = (0..BANK).fold(0, |b, i| if self.bank_avg[i] > self.bank_avg[b] { i } else { b });
        let mut peak = self.bank_log[k];
        if k > 0 && k + 1 < BANK {
            // Parabola through the three dB values around the peak.
            let db = |i: usize| 10.0 * self.bank_avg[i].max(1e-30).log10();
            let (l, c, r) = (db(k - 1), db(k), db(k + 1));
            let den = l - 2.0 * c + r;
            if den < -1e-6 {
                let off = (0.5 * (l - r) / den).clamp(-0.5, 0.5);
                peak += off * (self.bank_log[1] - self.bank_log[0]);
            }
        }
        if peak.is_finite() {
            self.track_log += (peak - self.track_log) * self.track_glide;
        }
        if (self.track_log - self.log_freq.target()).abs() > TRACK_STEP_OCT {
            self.log_freq.set_target(self.track_log);
        }
    }
}

impl Module for DeEsser {
    type Params = DeEsserParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let ctrl_rate = sample_rate / CTRL as f32;
        self.log_freq.set_time(GLIDE_MS, ctrl_rate);
        self.bank_coef = one_pole_coef(BANK_ENV_MS, sample_rate);
        self.track_avg = one_pole_coef(TRACK_AVG_MS, ctrl_rate);
        self.track_glide = one_pole_coef(TRACK_GLIDE_MS, ctrl_rate);
        self.design_bank();
        self.set_times();
        self.reset();
    }

    fn set_params(&mut self, p: &DeEsserParams) {
        let d = DeEsserParams::default();
        let freq = clamp_or(p.freq_hz, 2000.0, 14000.0, d.freq_hz).min(self.sample_rate * 0.45);
        let width_oct = clamp_or(p.width_oct, DEESS_MIN_OCT, DEESS_MAX_OCT, d.width_oct);
        let redesign = p.shape != self.params.shape || width_oct != self.params.width_oct;
        let was_auto = self.params.auto_freq;
        self.params = DeEsserParams {
            freq_hz: freq,
            threshold_db: clamp_or(p.threshold_db, -70.0, 0.0, d.threshold_db),
            range_db: clamp_or(p.range_db, 0.0, 24.0, d.range_db),
            width_oct,
            shape: p.shape,
            attack_ms: clamp_or(p.attack_ms, DEESS_ATTACK_MS.0, DEESS_ATTACK_MS.1, d.attack_ms),
            release_ms: clamp_or(p.release_ms, DEESS_RELEASE_MS.0, DEESS_RELEASE_MS.1, d.release_ms),
            detect: p.detect,
            ratio_db: clamp_or(p.ratio_db, DEESS_RATIO_DB.0, DEESS_RATIO_DB.1, d.ratio_db),
            auto_freq: p.auto_freq,
        };
        if self.params.auto_freq {
            if !was_auto {
                let (lo, hi) = self.auto_range();
                self.track_log = self.log_freq.value().clamp(lo, hi);
                self.bank_avg = [0.0; BANK];
                self.log_freq.set_target(self.track_log);
            }
        } else {
            self.log_freq.set_target(freq.log2());
        }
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
        if self.params.auto_freq {
            let (lo, hi) = self.auto_range();
            self.track_log = self.params.freq_hz.log2().clamp(lo, hi);
            self.log_freq.set_target(self.track_log);
        } else {
            self.log_freq.set_target(self.params.freq_hz.log2());
        }
        self.log_freq.snap();
        self.env = 0.0;
        self.full_env = 0.0;
        self.band_pow = 0.0;
        self.full_pow_env = 0.0;
        self.ratio_held = 0.0;
        self.gr_db = 0.0;
        self.design_detector();
        self.design_cut();
        self.detector.reset();
        self.cut.reset();
        self.bank.iter_mut().for_each(Svf::reset);
        self.bank_pow = [0.0; BANK];
        self.bank_avg = [0.0; BANK];
        self.full_pow = 0.0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let thr = self.params.threshold_db;
        let range = self.params.range_db;
        let auto = self.params.auto_freq;
        for chunk in buf.chunks_mut(CTRL) {
            if auto {
                let c = self.bank_coef;
                for &x in chunk.iter() {
                    let x = if x.is_finite() { x } else { 0.0 };
                    self.full_pow += (x * x - self.full_pow) * c;
                    for (f, p) in self.bank.iter_mut().zip(self.bank_pow.iter_mut()) {
                        let y = f.tick(x);
                        *p += (y * y - *p) * c;
                    }
                }
                self.track();
            }
            let mut redesign = false;
            if !self.log_freq.is_settled() {
                self.log_freq.next();
                self.design_detector();
                redesign = true;
            }
            let target = match self.params.detect {
                DeEssDetect::Level => {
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
                    (level_db - thr) * SLOPE
                }
                DeEssDetect::Ratio => {
                    let c = self.pow_coef;
                    for &x in chunk.iter() {
                        let d = self.detector.tick(x);
                        self.band_pow += (d * d - self.band_pow) * c;
                        self.full_pow_env += (x * x - self.full_pow_env) * c;
                    }
                    let band_db = power_to_db(self.band_pow);
                    let share_db = band_db - power_to_db(self.full_pow_env);
                    let quiet = (RATIO_QUIET_DB - band_db).max(0.0) * RATIO_QUIET_SLOPE;
                    let t = (share_db - self.params.ratio_db) * RATIO_SLOPE - quiet;
                    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
                    // Rises at once (attack_ms smooths it below), lets go at release_ms.
                    self.ratio_held = if t >= self.ratio_held { t } else { self.ratio_held + (t - self.ratio_held) * self.ratio_release };
                    self.ratio_held
                }
            };
            let target = if target.is_finite() { target.clamp(0.0, range) } else { 0.0 };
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
        if self.full_pow_env < 1e-30 {
            self.band_pow = 0.0;
            self.full_pow_env = 0.0;
        }
        if !(self.env.is_finite() && self.full_env.is_finite() && self.band_pow.is_finite() && self.full_pow_env.is_finite()) {
            self.env = 0.0;
            self.full_env = 0.0;
            self.band_pow = 0.0;
            self.full_pow_env = 0.0;
            self.detector.reset();
        }
        self.detector.flush();
        self.cut.flush();
        if auto {
            self.bank.iter_mut().for_each(Svf::flush);
            self.full_pow = flush(self.full_pow);
            if !self.full_pow.is_finite() || self.bank_pow.iter().any(|p| !p.is_finite()) {
                self.full_pow = 0.0;
                self.bank_pow = [0.0; BANK];
            }
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_db
    }
}
