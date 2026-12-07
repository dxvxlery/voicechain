use std::f64::consts::PI;

use crate::util::{clamp_or, db_to_lin, lowpass, highpass, one_pole_coef, power_to_db, Angle, Biquad, Coefs};
use crate::Module;

const CTRL: usize = 16;
const SLOWEST_MS: f32 = 3000.0;
const FASTEST_MS: f32 = 300.0;
const FAST_ENV_MS: f32 = 15.0;
/// A sudden loud word after a boosted quiet passage is pulled down this fast.
const CATCH_MS: f32 = 40.0;
/// How far above the target a short peak may go before the catch kicks in.
const CATCH_HEADROOM_DB: f32 = 9.0;
const MAX_RANGE_DB: f32 = 24.0;
/// The voicing measure is refreshed this often over this much signal.
const VAD_HOP_MS: f32 = 10.0;
const VAD_WINDOW_MS: f32 = 40.0;
/// Periodicity above this counts as voiced speech.
const VOICED: f32 = 0.6;
/// The gain keeps following this long after the last voiced frame (unvoiced consonants).
const VAD_HANG_MS: f32 = 100.0;
/// Relative gate, as in BS.1770: moments more than this below the running level (the
/// end of a word fading into the pause) are left out of it.
const RELATIVE_GATE: f32 = 0.1;
/// A voice that stays under the relative gate this long has really got quieter: follow it.
const RELATIVE_GATE_ESCAPE_MS: f32 = 250.0;
/// The voicing window still hears the voice for this many hops after it stops; whatever the
/// level and gain did meanwhile (the pause noise leaking in) is undone when voicing ends.
const UNDO_HOPS: usize = 4;

/// Slowly rides the gain so the average level sits at `target_db`, never more than
/// `range_db` up or down. Below `floor_db` it is a pause: the gain freezes.
/// `speed` 0…1 maps to a time constant of about 3 s … 0.3 s.
///
/// The level is K-weighted (ITU-R BS.1770 pre-filter: +4 dB shelf above ~1.7 kHz and the
/// RLB high-pass), measured only on voiced speech, so the target reads like LUFS + 0.7 dB
/// and noise or a fan in the pauses never pulls the gain up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelerParams {
    pub target_db: f32,
    pub range_db: f32,
    pub speed: f32,
    pub floor_db: f32,
}

impl Default for LevelerParams {
    fn default() -> Self {
        Self { target_db: -20.0, range_db: 9.0, speed: 0.4, floor_db: -50.0 }
    }
}

/// BS.1770-4 K-weighting as two biquads (shelf, then RLB high-pass) for any sample rate,
/// from the analog prototypes the standard's 48 kHz coefficients come from.
pub fn k_weighting(sample_rate: f32) -> (Coefs, Coefs) {
    let sr = sample_rate as f64;
    let shelf = {
        let (f0, gain_db, q) = (1681.974_450_955_533, 3.999_843_853_973_347, 0.707_175_236_955_419_6);
        let k = (PI * f0 / sr).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        Coefs {
            b0: ((vh + vb * k / q + k * k) / a0) as f32,
            b1: (2.0 * (k * k - vh) / a0) as f32,
            b2: ((vh - vb * k / q + k * k) / a0) as f32,
            a1: (2.0 * (k * k - 1.0) / a0) as f32,
            a2: ((1.0 - k / q + k * k) / a0) as f32,
        }
    };
    let rlb = {
        let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
        let k = (PI * f0 / sr).tan();
        let a0 = 1.0 + k / q + k * k;
        Coefs {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: (2.0 * (k * k - 1.0) / a0) as f32,
            a2: ((1.0 - k / q + k * k) / a0) as f32,
        }
    };
    (shelf, rlb)
}

const RING: usize = 512;
const VOICING_RATE: f32 = 8000.0;
const MIN_F0: f32 = 75.0;
const MAX_F0: f32 = 400.0;
/// Shortest stretch two lagged copies must share for their correlation to mean anything.
const MIN_OVERLAP_S: f32 = 0.0025;

/// Cheap voicing measure shared by the gate, breath control and leveler: the largest
/// normalised cross-correlation over pitch lags (75–400 Hz) of the 70 Hz–1 kHz band,
/// decimated to ~8 kHz. Voiced speech scores 0.7–1, noise, breaths and clicks stay low.
/// Fixed buffers only, so it is safe on the audio thread.
pub(crate) struct Voicing {
    hp: Biquad,
    lp: Biquad,
    decim: usize,
    phase: usize,
    rate: f32,
    ring: [f32; RING],
    pos: usize,
    filled: usize,
    lin: [f32; RING],
    sq: [f64; RING + 1],
    min_lag: usize,
    max_lag: usize,
    min_overlap: usize,
}

impl Voicing {
    pub(crate) fn new(sample_rate: f32) -> Self {
        let mut v = Self {
            hp: Biquad::default(),
            lp: Biquad::default(),
            decim: 1,
            phase: 0,
            rate: VOICING_RATE,
            ring: [0.0; RING],
            pos: 0,
            filled: 0,
            lin: [0.0; RING],
            sq: [0.0; RING + 1],
            min_lag: 1,
            max_lag: 1,
            min_overlap: 1,
        };
        v.set_sample_rate(sample_rate);
        v
    }

    pub(crate) fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8000.0);
        self.decim = ((sr / VOICING_RATE).round() as usize).max(1);
        self.rate = sr / self.decim as f32;
        self.hp.set(highpass(Angle::new(sr, 70.0), std::f32::consts::FRAC_1_SQRT_2));
        self.lp.set(lowpass(Angle::new(sr, 1000.0), std::f32::consts::FRAC_1_SQRT_2));
        self.min_lag = (self.rate / MAX_F0).floor().max(1.0) as usize;
        self.max_lag = ((self.rate / MIN_F0).ceil() as usize).min(RING / 2);
        self.min_overlap = ((self.rate * MIN_OVERLAP_S) as usize).max(8);
        self.reset();
    }

    pub(crate) fn reset(&mut self) {
        self.hp.reset();
        self.lp.reset();
        self.phase = 0;
        self.ring = [0.0; RING];
        self.pos = 0;
        self.filled = 0;
    }

    /// Decimated samples per second.
    pub(crate) fn rate(&self) -> f32 {
        self.rate
    }

    /// Feeds one input sample; true when a decimated sample was stored.
    #[inline]
    pub(crate) fn push(&mut self, x: f32) -> bool {
        let mut y = self.lp.tick(self.hp.tick(x));
        if !y.is_finite() {
            self.hp.reset();
            self.lp.reset();
            y = 0.0;
        }
        self.phase += 1;
        if self.phase < self.decim {
            return false;
        }
        self.phase = 0;
        self.ring[self.pos] = y;
        self.pos = (self.pos + 1) % RING;
        self.filled = (self.filled + 1).min(RING);
        true
    }

    pub(crate) fn flush(&mut self) {
        self.hp.flush();
        self.lp.flush();
    }

    /// Periodicity 0…1 of the last `len` decimated samples (both lagged copies stay
    /// inside them, so an onset is judged without the silence before it).
    pub(crate) fn periodicity(&mut self, len: usize) -> f32 {
        let len = len.min(self.filled).min(RING);
        let top = self.max_lag.min(len.saturating_sub(self.min_overlap));
        if top < self.min_lag {
            return 0.0;
        }
        let start = (self.pos + RING - len) % RING;
        for i in 0..len {
            self.lin[i] = self.ring[(start + i) % RING];
        }
        self.sq[0] = 0.0;
        for i in 0..len {
            self.sq[i + 1] = self.sq[i] + (self.lin[i] as f64) * (self.lin[i] as f64);
        }
        if self.sq[len] < 1e-18 {
            return 0.0;
        }
        let x = &self.lin[..len];
        let mut best = 0.0f64;
        for lag in self.min_lag..=top {
            let num: f32 = x[lag..].iter().zip(&x[..len - lag]).map(|(a, b)| a * b).sum();
            let e1 = self.sq[len] - self.sq[lag];
            let e2 = self.sq[len - lag];
            let den = (e1 * e2).sqrt();
            if den > 1e-20 {
                best = best.max(num as f64 / den);
            }
        }
        best.clamp(0.0, 1.0) as f32
    }
}

pub struct Leveler {
    params: LevelerParams,
    sample_rate: f32,
    k_shelf: Biquad,
    k_rlb: Biquad,
    voicing: Voicing,
    vad_hop: usize,
    vad_left: usize,
    vad_len: usize,
    voiced: bool,
    since_voiced_ms: f32,
    gated_ms: f32,
    integrate: bool,
    history: [(f32, f32); UNDO_HOPS],
    hist_pos: usize,
    slow: f32,
    fast: f32,
    slow_coef: f32,
    fast_coef: f32,
    up: f32,
    down: f32,
    catch: f32,
    gain_db: f32,
    frozen: bool,
    gain: f32,
    step: f32,
    left: usize,
}

impl Leveler {
    pub fn new(sample_rate: f32) -> Self {
        let mut l = Self {
            params: LevelerParams::default(),
            sample_rate,
            k_shelf: Biquad::default(),
            k_rlb: Biquad::default(),
            voicing: Voicing::new(sample_rate),
            vad_hop: 1,
            vad_left: 1,
            vad_len: 1,
            voiced: false,
            since_voiced_ms: f32::MAX,
            gated_ms: 0.0,
            integrate: false,
            history: [(0.0, 0.0); UNDO_HOPS],
            hist_pos: 0,
            slow: 0.0,
            fast: 0.0,
            slow_coef: 1.0,
            fast_coef: 1.0,
            up: 1.0,
            down: 1.0,
            catch: 1.0,
            gain_db: 0.0,
            frozen: true,
            gain: 1.0,
            step: 0.0,
            left: CTRL,
        };
        l.set_sample_rate(sample_rate);
        l
    }

    /// Current gain in dB: positive when the voice is raised.
    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    /// True while the level is under the floor or no voice is heard, and the gain holds still.
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// True while the last voicing frame was periodic speech.
    pub fn is_voiced(&self) -> bool {
        self.voiced
    }

    /// The K-weighted short-term level the gain is steered by, in dB.
    pub fn level_db(&self) -> f32 {
        power_to_db(self.slow)
    }

    fn times(&mut self) {
        let sr = self.sample_rate;
        let tau = SLOWEST_MS * (FASTEST_MS / SLOWEST_MS).powf(self.params.speed);
        let ctrl_rate = sr / CTRL as f32;
        self.slow_coef = one_pole_coef((tau * 0.25).clamp(80.0, 400.0), sr);
        self.fast_coef = one_pole_coef(FAST_ENV_MS, sr);
        self.up = one_pole_coef(tau, ctrl_rate);
        self.down = one_pole_coef(tau * 0.6, ctrl_rate);
        self.catch = one_pole_coef(CATCH_MS, ctrl_rate);
    }

    fn vad(&mut self) {
        let r = self.voicing.periodicity(self.vad_len);
        let was = self.voiced;
        // A periodic hum under the floor is not a voice.
        self.voiced = r > VOICED && power_to_db(self.fast) > self.params.floor_db;
        if was && !self.voiced {
            // Oldest entry: the state from before the window started hearing the pause.
            let (slow, gain_db) = self.history[self.hist_pos];
            self.slow = self.slow.max(slow);
            self.gain_db = self.gain_db.min(gain_db);
        }
        self.history[self.hist_pos] = (self.slow, self.gain_db);
        self.hist_pos = (self.hist_pos + 1) % UNDO_HOPS;
        if self.voiced {
            self.since_voiced_ms = 0.0;
        } else {
            self.since_voiced_ms = (self.since_voiced_ms + VAD_HOP_MS).min(1e6);
        }
        if self.voiced && self.fast <= self.slow * RELATIVE_GATE {
            self.gated_ms += VAD_HOP_MS;
        } else {
            self.gated_ms = 0.0;
        }
        self.integrate = self.voiced && self.gated_ms >= RELATIVE_GATE_ESCAPE_MS;
    }

    fn update(&mut self) {
        let p = self.params;
        let slow_db = power_to_db(self.slow);
        let fast_db = power_to_db(self.fast);
        let pause = self.since_voiced_ms > VAD_HANG_MS;
        self.frozen = pause || slow_db < p.floor_db || fast_db < p.floor_db - 6.0;
        let over = fast_db + self.gain_db - (p.target_db + CATCH_HEADROOM_DB);
        if !self.frozen {
            let mut want = (p.target_db - slow_db).clamp(-p.range_db, p.range_db);
            let mut coef = if want < self.gain_db { self.down } else { self.up };
            if over > 0.0 && self.gain_db - over < want {
                want = (self.gain_db - over).max(-p.range_db);
                coef = self.catch;
            }
            self.gain_db += (want - self.gain_db) * coef;
        } else if over > 0.0 && fast_db >= p.floor_db {
            // A loud unvoiced burst (cough, shout) is still caught; it can only lower the gain.
            let want = (self.gain_db - over).max(-p.range_db);
            self.gain_db += (want - self.gain_db) * self.catch;
        }
        if self.gain_db.abs() > p.range_db {
            let edge = p.range_db.copysign(self.gain_db);
            self.gain_db += (edge - self.gain_db) * self.catch;
        }
        self.step = (db_to_lin(self.gain_db) - self.gain) / CTRL as f32;
    }
}

impl Module for Leveler {
    type Params = LevelerParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        let (shelf, rlb) = k_weighting(self.sample_rate);
        self.k_shelf.set(shelf);
        self.k_rlb.set(rlb);
        self.voicing.set_sample_rate(self.sample_rate);
        let rate = self.voicing.rate();
        self.vad_hop = ((rate * VAD_HOP_MS * 0.001) as usize).max(1);
        self.vad_len = ((rate * VAD_WINDOW_MS * 0.001) as usize).clamp(16, RING);
        self.times();
        self.reset();
    }

    fn set_params(&mut self, p: &LevelerParams) {
        let d = LevelerParams::default();
        self.params = LevelerParams {
            target_db: clamp_or(p.target_db, -40.0, 0.0, d.target_db),
            range_db: clamp_or(p.range_db, 0.0, MAX_RANGE_DB, d.range_db),
            speed: clamp_or(p.speed, 0.0, 1.0, d.speed),
            floor_db: clamp_or(p.floor_db, -90.0, -20.0, d.floor_db),
        };
        self.times();
    }

    fn params(&self) -> LevelerParams {
        self.params
    }

    fn reset(&mut self) {
        self.k_shelf.reset();
        self.k_rlb.reset();
        self.voicing.reset();
        self.vad_left = self.vad_hop;
        self.voiced = false;
        self.since_voiced_ms = f32::MAX;
        self.gated_ms = 0.0;
        self.integrate = false;
        self.history = [(0.0, 0.0); UNDO_HOPS];
        self.hist_pos = 0;
        self.slow = 0.0;
        self.fast = 0.0;
        self.gain_db = 0.0;
        self.frozen = true;
        self.gain = 1.0;
        self.step = 0.0;
        self.left = CTRL;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let (sc, fc) = (self.slow_coef, self.fast_coef);
        for x in buf.iter_mut() {
            let d = self.k_rlb.tick(self.k_shelf.tick(*x));
            let p = if d.is_finite() { d * d } else { 0.0 };
            // Only voiced speech feeds the level the gain is steered by.
            if self.integrate || (self.voiced && self.fast > self.slow * RELATIVE_GATE) {
                self.slow += (p - self.slow) * sc;
            }
            self.fast += (p - self.fast) * fc;
            if self.voicing.push(*x) {
                self.vad_left -= 1;
                if self.vad_left == 0 {
                    self.vad_left = self.vad_hop;
                    self.vad();
                }
            }
            self.gain += self.step;
            *x *= self.gain;
            self.left -= 1;
            if self.left == 0 {
                self.left = CTRL;
                self.update();
            }
        }
        self.k_shelf.flush();
        self.k_rlb.flush();
        self.voicing.flush();
        if !(self.slow.is_finite() && self.fast.is_finite()) {
            self.k_shelf.reset();
            self.k_rlb.reset();
            self.slow = 0.0;
            self.fast = 0.0;
        }
        if self.slow < 1e-24 {
            self.slow = 0.0;
        }
        if self.fast < 1e-24 {
            self.fast = 0.0;
        }
    }

    /// Negative while the voice is being raised.
    fn gain_reduction_db(&self) -> f32 {
        -self.gain_db
    }
}
