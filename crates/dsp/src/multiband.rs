use crate::compressor::{static_reduction, Quadrature};
use crate::util::{allpass, clamp_or, db_to_lin, flush, highpass, lin_to_db, lowpass, one_pole_coef, power_to_db, Angle, Biquad, Smoother};
use crate::Module;

pub const MB_MAX_BANDS: usize = 6;
pub const MB_MIN_BANDS: usize = 4;
const MAX_X: usize = MB_MAX_BANDS - 1;
const CTRL: usize = 16;
const GLIDE_MS: f32 = 25.0;
const FADE_MS: f32 = 10.0;
const KNEE_DB: f32 = 6.0;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const MIN_SPACING: f32 = 1.25;
const X_MIN_HZ: f32 = 30.0;
const X_MAX_HZ: f32 = 16_000.0;
/// Averaging window of the RMS detector. Measured on Audition's multiband (12.2026): its
/// release starts at once and its distortion falls ~12 dB/oct (-26 dBc at 50 Hz, -84 at
/// 1 kHz), which a 1 ms mean square followed by the band's attack/release reproduces.
const RMS_MS: f32 = 1.0;
/// Upward compression listens to a slower, ripple-free level (mean of the analytic power)
/// so the boost does not wobble with the waveform; 2:1 below its threshold.
const UP_RMS_MS: f32 = 10.0;
const UP_SLOPE: f32 = 0.5;
/// Presence detector for the upward boost: broadband level with this much hysteresis.
const PRESENCE_MS: f32 = 10.0;
const PRESENCE_HYST_DB: f32 = 3.0;
pub const MB_MAX_UPWARD_DB: f32 = 18.0;

/// What a band's compressor listens to. `Peak` follows every wave peak and presses
/// harder on spiky speech; `Rms` follows the average energy, as broadcast multiband
/// compressors do, and leaves short peaks to the limiter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MbDetector {
    #[default]
    Peak,
    Rms,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MbBand {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
}

impl Default for MbBand {
    fn default() -> Self {
        Self { enabled: true, threshold_db: -20.0, ratio: 2.5, attack_ms: 10.0, release_ms: 150.0, makeup_db: 0.0 }
    }
}

/// Only the first `bands - 1` crossovers are used. `solo` plays one band alone — a listening aid,
/// not part of a preset. A disabled band passes through untouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultibandParams {
    pub bands: usize,
    pub crossovers_hz: [f32; MAX_X],
    pub band: [MbBand; MB_MAX_BANDS],
    pub mix: f32,
    pub output_db: f32,
    pub detector: MbDetector,
    pub solo: Option<usize>,
    /// Share of a neighbouring band's reduction a band takes on, 0–100 %. A band pressed
    /// hard next to untouched ones sounds like a notch; linking spreads the dip.
    pub link: f32,
    /// Upward compression: largest boost for quiet passages, dB (0–18, 0 = off). Each band
    /// below `upward_threshold_db` is raised 2:1, up to this much.
    pub upward_db: f32,
    /// Band level (dBFS, sine peak) under which the upward boost starts, −70…−10.
    pub upward_threshold_db: f32,
    /// Broadband input level (dBFS) under which the signal counts as a pause: the boost
    /// stops growing and fades, so noise between words is not raised. −90…−30.
    pub upward_gate_db: f32,
}

pub fn default_crossovers(bands: usize) -> [f32; MAX_X] {
    match bands {
        5 => [150.0, 500.0, 2000.0, 6000.0, 12000.0],
        6 => [120.0, 350.0, 1000.0, 3000.0, 8000.0],
        _ => [200.0, 1000.0, 5000.0, 10000.0, 14000.0],
    }
}

impl Default for MultibandParams {
    fn default() -> Self {
        Self {
            bands: MB_MIN_BANDS,
            crossovers_hz: default_crossovers(MB_MIN_BANDS),
            band: [MbBand::default(); MB_MAX_BANDS],
            mix: 1.0,
            output_db: 0.0,
            detector: MbDetector::Peak,
            solo: None,
            link: 0.0,
            upward_db: 0.0,
            upward_threshold_db: -40.0,
            upward_gate_db: -60.0,
        }
    }
}

/// Keeps crossovers ascending, at least `MIN_SPACING` apart and below Nyquist.
fn sanitize_crossovers(src: [f32; MAX_X], bands: usize, sample_rate: f32) -> [f32; MAX_X] {
    let used = bands - 1;
    let hi = X_MAX_HZ.min(sample_rate * 0.4);
    let mut out = src;
    let mut prev = X_MIN_HZ / MIN_SPACING;
    for k in 0..used {
        let room_above = MIN_SPACING.powi((used - 1 - k) as i32);
        let lo = prev * MIN_SPACING;
        let top = (hi / room_above).max(lo);
        let v = if src[k].is_finite() { src[k] } else { lo };
        out[k] = v.clamp(lo, top);
        prev = out[k];
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Split {
    lp: [Biquad; 2],
    hp: [Biquad; 2],
}

#[derive(Clone, Copy)]
struct BandState {
    enabled: bool,
    threshold: f32,
    slope: f32,
    quiet: f32,
    attack: f32,
    release: f32,
    gr: f32,
    gain: f32,
    makeup: Smoother,
    weight: f32,
    /// Mean square for the RMS detector.
    ms: f32,
    /// Upward boost in dB (≥ 0) and the mean analytic power it listens to.
    up: f32,
    up_ms: f32,
    quad: Quadrature,
}

impl Default for BandState {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold: 0.0,
            slope: 0.0,
            quiet: 1.0,
            attack: 1.0,
            release: 1.0,
            gr: 0.0,
            gain: 1.0,
            makeup: Smoother::new(0.0),
            weight: 1.0,
            ms: 0.0,
            up: 0.0,
            up_ms: 0.0,
            quad: Quadrature::new(),
        }
    }
}

pub struct Multiband {
    params: MultibandParams,
    sample_rate: f32,
    n: usize,
    xo: [Smoother; MAX_X],
    split: [Split; MAX_X],
    /// `ap[j][k]` re-aligns the phase of band `j` with crossover `k > j` it never passed.
    ap: [[Biquad; MAX_X]; MB_MAX_BANDS],
    bands: [BandState; MB_MAX_BANDS],
    mix: Smoother,
    out_gain: Smoother,
    morph: f32,
    fade_step: f32,
    rms_coef: f32,
    tmp: [f32; MB_MAX_BANDS],
    up_coef: f32,
    presence_coef: f32,
    presence_ms: f32,
    present: bool,
}

impl Multiband {
    pub fn new(sample_rate: f32) -> Self {
        let params = MultibandParams::default();
        let mut m = Self {
            params,
            sample_rate,
            n: params.bands,
            xo: std::array::from_fn(|k| Smoother::new(params.crossovers_hz[k].log2())),
            split: [Split::default(); MAX_X],
            ap: [[Biquad::default(); MAX_X]; MB_MAX_BANDS],
            bands: [BandState::default(); MB_MAX_BANDS],
            mix: Smoother::new(1.0),
            out_gain: Smoother::new(1.0),
            morph: 1.0,
            fade_step: 1.0,
            rms_coef: 1.0,
            tmp: [0.0; MB_MAX_BANDS],
            up_coef: 1.0,
            presence_coef: 1.0,
            presence_ms: 0.0,
            present: false,
        };
        m.set_sample_rate(sample_rate);
        m
    }

    /// Current gain reduction of every band in dB (positive), zero for bands not in use.
    pub fn band_gain_reduction_db(&self) -> [f32; MB_MAX_BANDS] {
        let mut out = [0.0; MB_MAX_BANDS];
        for (j, o) in out.iter_mut().enumerate().take(self.n) {
            *o = self.bands[j].gr;
        }
        out
    }

    /// Current upward boost of every band in dB (positive), zero for bands not in use.
    pub fn band_upward_gain_db(&self) -> [f32; MB_MAX_BANDS] {
        let mut out = [0.0; MB_MAX_BANDS];
        for (j, o) in out.iter_mut().enumerate().take(self.n) {
            *o = self.bands[j].up;
        }
        out
    }

    pub fn active_bands(&self) -> usize {
        self.n
    }

    fn apply_band(&mut self, j: usize) {
        let p = self.params.band[j];
        let sr = self.sample_rate;
        let b = &mut self.bands[j];
        b.enabled = p.enabled;
        b.threshold = p.threshold_db;
        b.slope = 1.0 - 1.0 / p.ratio;
        b.quiet = db_to_lin(p.threshold_db - KNEE_DB * 0.5);
        b.attack = one_pole_coef(p.attack_ms, sr);
        b.release = one_pole_coef(p.release_ms, sr);
        b.makeup.set_target(if p.enabled { p.makeup_db } else { 0.0 });
    }

    fn solo_weight(&self, j: usize) -> f32 {
        match self.params.solo.filter(|&s| s < self.n) {
            Some(s) if s != j => 0.0,
            _ => 1.0,
        }
    }

    fn design(&mut self) {
        let sr = self.sample_rate;
        for k in 0..self.n - 1 {
            let a = Angle::new(sr, self.xo[k].value().exp2());
            let (lp, hp, ap) = (lowpass(a, BUTTERWORTH_Q), highpass(a, BUTTERWORTH_Q), allpass(a, BUTTERWORTH_Q));
            let s = &mut self.split[k];
            s.lp.iter_mut().for_each(|f| f.set(lp));
            s.hp.iter_mut().for_each(|f| f.set(hp));
            for row in self.ap.iter_mut().take(k) {
                row[k].set(ap);
            }
        }
    }

    fn clear_state(&mut self) {
        for s in self.split.iter_mut() {
            s.lp.iter_mut().chain(s.hp.iter_mut()).for_each(Biquad::reset);
        }
        for row in self.ap.iter_mut() {
            row.iter_mut().for_each(Biquad::reset);
        }
        for j in 0..MB_MAX_BANDS {
            let w = self.solo_weight(j);
            let b = &mut self.bands[j];
            b.gr = 0.0;
            b.ms = 0.0;
            b.up = 0.0;
            b.makeup.snap();
            b.gain = db_to_lin(b.makeup.value());
            b.weight = w;
        }
    }

    fn clear_upward(&mut self) {
        for b in self.bands.iter_mut() {
            b.up_ms = 0.0;
            b.quad.reset();
        }
        self.presence_ms = 0.0;
        self.present = false;
    }

    fn switch_bands(&mut self) {
        self.n = self.params.bands;
        for k in 0..MAX_X {
            self.xo[k].set_target(self.params.crossovers_hz[k].log2());
            self.xo[k].snap();
        }
        self.clear_state();
        self.clear_upward();
        self.design();
    }

    fn flush(&mut self) {
        for s in self.split.iter_mut() {
            s.lp.iter_mut().chain(s.hp.iter_mut()).for_each(Biquad::flush);
        }
        for row in self.ap.iter_mut() {
            row.iter_mut().for_each(Biquad::flush);
        }
    }
}

impl Module for Multiband {
    type Params = MultibandParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let ctrl = sample_rate / CTRL as f32;
        self.xo.iter_mut().for_each(|s| s.set_time(GLIDE_MS, ctrl));
        for b in self.bands.iter_mut() {
            b.makeup.set_time(GLIDE_MS, sample_rate);
        }
        self.mix.set_time(GLIDE_MS, sample_rate);
        self.out_gain.set_time(GLIDE_MS, sample_rate);
        self.fade_step = 1.0 / (FADE_MS * 0.001 * sample_rate).max(1.0);
        self.rms_coef = one_pole_coef(RMS_MS, sample_rate);
        self.up_coef = one_pole_coef(UP_RMS_MS, sample_rate);
        self.presence_coef = one_pole_coef(PRESENCE_MS, sample_rate);
        let p = self.params;
        self.set_params(&p);
        self.reset();
    }

    fn set_params(&mut self, p: &MultibandParams) {
        let bands = p.bands.clamp(MB_MIN_BANDS, MB_MAX_BANDS);
        let upward_was_off = !(self.params.upward_db > 0.0);
        let mut band = p.band;
        for b in band.iter_mut() {
            let fin = |v: f32, d: f32| if v.is_finite() { v } else { d };
            b.threshold_db = fin(b.threshold_db, -20.0).clamp(-60.0, 0.0);
            b.ratio = fin(b.ratio, 1.0).clamp(1.0, 20.0);
            b.attack_ms = fin(b.attack_ms, 10.0).clamp(0.1, 200.0);
            b.release_ms = fin(b.release_ms, 150.0).clamp(5.0, 2000.0);
            b.makeup_db = fin(b.makeup_db, 0.0).clamp(-12.0, 24.0);
        }
        self.params = MultibandParams {
            bands,
            crossovers_hz: sanitize_crossovers(p.crossovers_hz, bands, self.sample_rate),
            band,
            mix: if p.mix.is_finite() { p.mix.clamp(0.0, 1.0) } else { 1.0 },
            output_db: if p.output_db.is_finite() { p.output_db.clamp(-24.0, 24.0) } else { 0.0 },
            detector: p.detector,
            solo: p.solo.filter(|&s| s < bands),
            link: clamp_or(p.link, 0.0, 100.0, 0.0),
            upward_db: clamp_or(p.upward_db, 0.0, MB_MAX_UPWARD_DB, 0.0),
            upward_threshold_db: clamp_or(p.upward_threshold_db, -70.0, -10.0, -40.0),
            upward_gate_db: clamp_or(p.upward_gate_db, -90.0, -30.0, -60.0),
        };
        if bands == self.n {
            for k in 0..bands - 1 {
                self.xo[k].set_target(self.params.crossovers_hz[k].log2());
            }
        }
        for j in 0..MB_MAX_BANDS {
            self.apply_band(j);
        }
        self.mix.set_target(self.params.mix);
        self.out_gain.set_target(db_to_lin(self.params.output_db));
        if upward_was_off && self.params.upward_db > 0.0 {
            // Stale detector state from an earlier run would give a wrong first boost.
            self.clear_upward();
        }
    }

    fn params(&self) -> MultibandParams {
        self.params
    }

    fn reset(&mut self) {
        self.mix.snap();
        self.out_gain.snap();
        self.morph = 1.0;
        self.switch_bands();
    }

    fn process(&mut self, buf: &mut [f32]) {
        for chunk in buf.chunks_mut(CTRL) {
            if self.n != self.params.bands && self.morph == 0.0 {
                self.switch_bands();
            }
            let n = self.n;
            let mut moved = false;
            for s in self.xo.iter_mut().take(n - 1) {
                if !s.is_settled() {
                    s.next();
                    moved = true;
                }
            }
            if moved {
                self.design();
            }
            let morph_target = if n == self.params.bands { 1.0 } else { 0.0 };
            let weights: [f32; MB_MAX_BANDS] = std::array::from_fn(|j| self.solo_weight(j));
            let step = self.fade_step;
            let rms = self.params.detector == MbDetector::Rms;
            let rms_coef = self.rms_coef;
            let link = self.params.link * 0.01;
            let upward_db = self.params.upward_db;
            let upward = upward_db > 0.0 || self.bands.iter().take(n).any(|b| b.up > 0.0);
            let up_threshold = self.params.upward_threshold_db;
            let up_coef = self.up_coef;
            let presence_coef = self.presence_coef;
            // Gate on the mean square, scaled to read as a sine peak like the thresholds.
            let gate_open = 0.5 * db_to_lin(2.0 * self.params.upward_gate_db);
            let gate_close = 0.5 * db_to_lin(2.0 * (self.params.upward_gate_db - PRESENCE_HYST_DB));
            // The boost each band aims at, from its level at the start of this control
            // block (one log per band per block); `None` while the input is in a pause.
            let mut up_want = [None; MB_MAX_BANDS];
            if upward {
                for (w, b) in up_want.iter_mut().zip(self.bands.iter()).take(n) {
                    if self.present && b.enabled {
                        let level = power_to_db(2.0 * b.up_ms);
                        *w = Some(((up_threshold - level) * UP_SLOPE).clamp(0.0, upward_db));
                    }
                }
            }

            for x in chunk.iter_mut() {
                let dry = *x;
                let mut rest = dry;
                for k in 0..n - 1 {
                    let s = &mut self.split[k];
                    let lo1 = s.lp[0].tick(rest);
                    let lo = s.lp[1].tick(lo1);
                    let hi1 = s.hp[0].tick(rest);
                    rest = s.hp[1].tick(hi1);
                    let mut v = lo;
                    for f in self.ap[k][k + 1..n - 1].iter_mut() {
                        v = f.tick(v);
                    }
                    self.tmp[k] = v;
                }
                self.tmp[n - 1] = rest;

                if upward {
                    self.presence_ms += (dry * dry - self.presence_ms) * presence_coef;
                    if !self.presence_ms.is_finite() {
                        self.presence_ms = 0.0;
                    }
                    self.present = self.presence_ms > if self.present { gate_close } else { gate_open };
                }

                let mut tg = [0.0f32; MB_MAX_BANDS];
                for (j, b) in self.bands.iter_mut().enumerate().take(n) {
                    let v = self.tmp[j];
                    let a = if rms {
                        b.ms += (v * v - b.ms) * rms_coef;
                        b.ms.sqrt()
                    } else {
                        v.abs()
                    };
                    tg[j] = if !b.enabled || a <= b.quiet {
                        0.0
                    } else {
                        static_reduction(lin_to_db(a), b.threshold, KNEE_DB, b.slope)
                    };
                }
                if link > 0.0 {
                    let own = tg;
                    for j in 0..n {
                        let left = if j > 0 { own[j - 1] } else { 0.0 };
                        let right = if j + 1 < n { own[j + 1] } else { 0.0 };
                        if self.bands[j].enabled {
                            tg[j] = own[j].max(link * left.max(right));
                        }
                    }
                }

                let mix = self.mix.next();
                let mut wet = 0.0;
                for (j, b) in self.bands.iter_mut().enumerate().take(n) {
                    let v = self.tmp[j];
                    let target = tg[j];
                    let makeup_settled = b.makeup.is_settled();
                    let makeup = b.makeup.next();
                    let mut changed = !makeup_settled;
                    if target != b.gr {
                        let d = target - b.gr;
                        b.gr += d * if d > 0.0 { b.attack } else { b.release };
                        if b.gr < 1e-6 {
                            b.gr = 0.0;
                        }
                        changed = true;
                    }
                    if upward {
                        let env2 = b.quad.tick(v);
                        b.up_ms += (0.5 * env2 - b.up_ms) * up_coef;
                        if !b.up_ms.is_finite() {
                            b.up_ms = 0.0;
                            b.quad.reset();
                        }
                        // Grows only while the input is present; in a pause it fades at
                        // the release speed instead of lifting the noise floor.
                        let (want, coef) = match up_want[j] {
                            Some(w) => (w, if w < b.up { b.attack } else { b.release }),
                            None => (0.0, b.release),
                        };
                        if want != b.up {
                            b.up += (want - b.up) * coef;
                            if b.up < 1e-6 && want == 0.0 {
                                b.up = 0.0;
                            }
                            changed = true;
                        }
                    }
                    if changed {
                        b.gain = db_to_lin(makeup - b.gr + b.up);
                    }
                    let w = weights[j];
                    if b.weight != w {
                        b.weight = if w > b.weight { (b.weight + step).min(1.0) } else { (b.weight - step).max(0.0) };
                    }
                    wet += v * (1.0 + (b.gain - 1.0) * mix) * b.weight;
                }
                let mut y = wet * self.out_gain.next();
                if self.morph != 1.0 || morph_target != 1.0 {
                    self.morph = if morph_target > self.morph {
                        (self.morph + step).min(1.0)
                    } else {
                        (self.morph - step).max(0.0)
                    };
                    y = dry + (y - dry) * self.morph;
                }
                *x = y;
            }
        }
        for b in self.bands.iter_mut() {
            b.ms = flush(b.ms);
            b.up_ms = flush(b.up_ms);
            b.quad.flush();
        }
        self.flush();
    }

    fn gain_reduction_db(&self) -> f32 {
        self.bands.iter().take(self.n).fold(0.0f32, |m, b| m.max(b.gr))
    }
}
