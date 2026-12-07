use std::f32::consts::PI;

use crate::leveler::Voicing;
use crate::util::{clamp_or, db_to_lin, flush, highpass, lin_to_db, lowpass, one_pole_coef, Angle, Biquad};
use crate::Module;

const DETECTOR_RELEASE_MS: f32 = 20.0;
/// The detector listens to the voice band only (4th-order high-pass at 250 Hz, 2nd-order
/// low-pass at 3 kHz): desk thumps, rumble and hum below and clicks and hiss above cannot
/// open the gate. The audio itself is never filtered.
const SIDECHAIN_LO_HZ: f32 = 250.0;
const SIDECHAIN_HI_HZ: f32 = 3000.0;
/// Butterworth 4th order as two biquads.
const HP4_Q: [f32; 2] = [0.541_196_1, 1.306_563];

/// Fast envelope used to tell a new onset from the tail of a rejected click.
const FAST_RELEASE_MS: f32 = 2.0;
/// An onset is judged this long after the gate opens (it is open meanwhile, so a voiced
/// onset is never cut): energy of the first `HEAD_MS` against `TAIL_FROM_MS`…`DECIDE_MS`.
const HEAD_MS: f32 = 5.0;
const TAIL_FROM_MS: f32 = 10.0;
const DECIDE_MS: f32 = 15.0;
/// A click: the energy falls this much within 15 ms and the onset is not periodic…
const CLICK_DROP_DB: f32 = 9.0;
const CLICK_MAX_PERIODICITY: f32 = 0.5;
/// …or falls so steeply that no voice does that, periodic ringing or not.
const CLICK_STEEP_DROP_DB: f32 = 20.0;
/// A rejected click closes this fast.
const CLICK_RELEASE_MS: f32 = 8.0;
/// After a click the gate reopens on a new onset this far above the click's decaying peak.
const REARM_RATIO: f32 = 1.5;
const REARM_DECAY_MS: f32 = 5.0;

/// Auto threshold: minimum statistics over the sidechain level (Martin, 2001, simplified):
/// the lowest 10 ms mean of the last ~2 s is the noise floor.
const AUTO_BLOCK_MS: f32 = 10.0;
const AUTO_SUB_BLOCKS: usize = 25;
const AUTO_SUBS: usize = 8;
const AUTO_RISE_MS: f32 = 500.0;
pub const GATE_AUTO_MIN_DB: f32 = -85.0;
pub const GATE_AUTO_MAX_DB: f32 = -20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateParams {
    pub threshold_db: f32,
    pub range_db: f32,
    /// Opening time: a raised-cosine fade-in of this length, so even a hard onset opens without a click.
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    pub hysteresis_db: f32,
    /// Track the noise floor and set the threshold `auto_margin_db` above it; `threshold_db` is then ignored.
    pub auto_threshold: bool,
    pub auto_margin_db: f32,
}

impl Default for GateParams {
    fn default() -> Self {
        Self {
            threshold_db: -50.0,
            range_db: 40.0,
            attack_ms: 1.0,
            hold_ms: 50.0,
            release_ms: 120.0,
            hysteresis_db: 4.0,
            auto_threshold: false,
            auto_margin_db: 10.0,
        }
    }
}

pub struct Gate {
    params: GateParams,
    sample_rate: f32,
    side_hp: [Biquad; 2],
    side_lp: Biquad,
    env: f32,
    env_decay: f32,
    fast: f32,
    fast_decay: f32,
    threshold_db: f32,
    open_level: f32,
    close_level: f32,
    open: bool,
    hold_len: u32,
    hold_left: u32,
    // opening ramp
    ramp_len: u32,
    ramp_pos: u32,
    ramp_from: f32,
    ramping: bool,
    release: f32,
    click_release: f32,
    fast_close: bool,
    gain_db: f32,
    gain: f32,
    // click rejection
    voicing: Voicing,
    judging: bool,
    age: u32,
    head_len: u32,
    tail_from: u32,
    decide_at: u32,
    head_e: f32,
    tail_e: f32,
    onset_dec: usize,
    rejected: bool,
    rearm_ref: f32,
    rearm_decay: f32,
    clicks: u32,
    // auto threshold
    block_len: u32,
    block_left: u32,
    block_sum: f32,
    sub_min: f32,
    sub_count: usize,
    subs: [f32; AUTO_SUBS],
    sub_pos: usize,
    floor_db: f32,
    floor_rise: f32,
}

impl Gate {
    pub fn new(sample_rate: f32) -> Self {
        let mut g = Self {
            params: GateParams::default(),
            sample_rate,
            side_hp: [Biquad::default(); 2],
            side_lp: Biquad::default(),
            env: 0.0,
            env_decay: 0.0,
            fast: 0.0,
            fast_decay: 0.0,
            threshold_db: -50.0,
            open_level: 0.0,
            close_level: 0.0,
            open: false,
            hold_len: 0,
            hold_left: 0,
            ramp_len: 1,
            ramp_pos: 0,
            ramp_from: 0.0,
            ramping: false,
            release: 1.0,
            click_release: 1.0,
            fast_close: false,
            gain_db: 0.0,
            gain: 1.0,
            voicing: Voicing::new(sample_rate),
            judging: false,
            age: 0,
            head_len: 1,
            tail_from: 1,
            decide_at: 1,
            head_e: 0.0,
            tail_e: 0.0,
            onset_dec: 0,
            rejected: false,
            rearm_ref: 0.0,
            rearm_decay: 0.0,
            clicks: 0,
            block_len: 1,
            block_left: 1,
            block_sum: 0.0,
            sub_min: f32::INFINITY,
            sub_count: 0,
            subs: [f32::INFINITY; AUTO_SUBS],
            sub_pos: 0,
            floor_db: f32::INFINITY,
            floor_rise: 1.0,
        };
        g.set_sample_rate(sample_rate);
        g
    }

    fn update(&mut self) {
        let p = self.params;
        let sr = self.sample_rate;
        self.env_decay = (-1000.0 / (DETECTOR_RELEASE_MS * sr)).exp();
        self.fast_decay = (-1000.0 / (FAST_RELEASE_MS * sr)).exp();
        self.rearm_decay = (-1000.0 / (REARM_DECAY_MS * sr)).exp();
        self.hold_len = (p.hold_ms * 0.001 * sr) as u32;
        self.ramp_len = ((p.attack_ms * 0.001 * sr) as u32).max(1);
        self.release = one_pole_coef(p.release_ms, sr);
        self.click_release = one_pole_coef(CLICK_RELEASE_MS.min(p.release_ms), sr);
        self.set_threshold();
    }

    fn set_threshold(&mut self) {
        let p = self.params;
        self.threshold_db = if p.auto_threshold && self.floor_db.is_finite() {
            (self.floor_db + p.auto_margin_db).clamp(GATE_AUTO_MIN_DB, GATE_AUTO_MAX_DB)
        } else {
            p.threshold_db
        };
        self.open_level = db_to_lin(self.threshold_db);
        self.close_level = db_to_lin(self.threshold_db - p.hysteresis_db);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The threshold in use: the set one, or the tracked floor plus margin in auto mode.
    pub fn threshold_db(&self) -> f32 {
        self.threshold_db
    }

    /// Noise floor seen by the auto threshold (sidechain level, dB); −∞ until measured.
    pub fn noise_floor_db(&self) -> f32 {
        if self.floor_db.is_finite() {
            self.floor_db
        } else {
            f32::NEG_INFINITY
        }
    }

    /// Onsets closed early as clicks since the last reset.
    pub fn clicks_rejected(&self) -> u32 {
        self.clicks
    }

    #[inline]
    fn sidechain(&mut self, x: f32) -> f32 {
        let h = self.side_hp[0].tick(x);
        let h = self.side_hp[1].tick(h);
        let s = self.side_lp.tick(h);
        if s.is_finite() {
            s
        } else {
            self.side_hp.iter_mut().for_each(Biquad::reset);
            self.side_lp.reset();
            0.0
        }
    }

    fn auto_block(&mut self) {
        let level = lin_to_db(self.block_sum / self.block_len as f32).max(-120.0);
        self.block_sum = 0.0;
        self.sub_min = self.sub_min.min(level);
        self.sub_count += 1;
        if self.sub_count >= AUTO_SUB_BLOCKS {
            self.subs[self.sub_pos] = self.sub_min;
            self.sub_pos = (self.sub_pos + 1) % AUTO_SUBS;
            self.sub_min = f32::INFINITY;
            self.sub_count = 0;
        }
        let raw = self.subs.iter().fold(self.sub_min, |m, v| m.min(*v));
        if !self.floor_db.is_finite() || raw < self.floor_db {
            self.floor_db = raw;
        } else {
            self.floor_db += (raw - self.floor_db) * self.floor_rise;
        }
        if self.params.auto_threshold {
            self.set_threshold();
        }
    }

    fn open_now(&mut self) {
        self.open = true;
        self.rejected = false;
        self.hold_left = self.hold_len;
        self.judging = true;
        self.age = 0;
        self.head_e = 0.0;
        self.tail_e = 0.0;
        self.onset_dec = 0;
    }

    /// True when the onset just judged was a click: it died away fast and was not a voice.
    fn is_click(&mut self) -> bool {
        let drop_db = 10.0 * ((self.head_e + 1e-30) / (self.tail_e + 1e-30)).log10();
        if drop_db >= CLICK_STEEP_DROP_DB {
            return true;
        }
        drop_db >= CLICK_DROP_DB && self.voicing.periodicity(self.onset_dec) < CLICK_MAX_PERIODICITY
    }
}

impl Module for Gate {
    type Params = GateParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        let sr = self.sample_rate;
        for (f, q) in self.side_hp.iter_mut().zip(HP4_Q) {
            f.set(highpass(Angle::new(sr, SIDECHAIN_LO_HZ), q));
        }
        self.side_lp.set(lowpass(Angle::new(sr, SIDECHAIN_HI_HZ), std::f32::consts::FRAC_1_SQRT_2));
        self.voicing.set_sample_rate(sr);
        let ms = |v: f32| ((v * 0.001 * sr) as u32).max(1);
        self.head_len = ms(HEAD_MS);
        self.tail_from = ms(TAIL_FROM_MS);
        self.decide_at = ms(DECIDE_MS);
        self.block_len = ms(AUTO_BLOCK_MS);
        self.floor_rise = one_pole_coef(AUTO_RISE_MS, 1000.0 / AUTO_BLOCK_MS);
        self.update();
        self.reset();
    }

    fn set_params(&mut self, p: &GateParams) {
        let d = GateParams::default();
        let p = GateParams {
            threshold_db: clamp_or(p.threshold_db, -90.0, 0.0, d.threshold_db),
            range_db: clamp_or(p.range_db, 0.0, 100.0, d.range_db),
            attack_ms: clamp_or(p.attack_ms, 0.05, 100.0, d.attack_ms),
            hold_ms: clamp_or(p.hold_ms, 0.0, 1000.0, d.hold_ms),
            release_ms: clamp_or(p.release_ms, 5.0, 2000.0, d.release_ms),
            hysteresis_db: clamp_or(p.hysteresis_db, 0.0, 20.0, d.hysteresis_db),
            auto_threshold: p.auto_threshold,
            auto_margin_db: clamp_or(p.auto_margin_db, 3.0, 30.0, d.auto_margin_db),
        };
        if p != self.params {
            self.params = p;
            self.update();
        }
    }

    fn params(&self) -> GateParams {
        self.params
    }

    fn reset(&mut self) {
        self.env = 0.0;
        self.fast = 0.0;
        self.side_hp.iter_mut().for_each(Biquad::reset);
        self.side_lp.reset();
        self.voicing.reset();
        self.open = false;
        self.hold_left = 0;
        self.ramping = false;
        self.fast_close = false;
        self.judging = false;
        self.rejected = false;
        self.rearm_ref = 0.0;
        self.clicks = 0;
        self.block_left = self.block_len;
        self.block_sum = 0.0;
        self.sub_min = f32::INFINITY;
        self.sub_count = 0;
        self.subs = [f32::INFINITY; AUTO_SUBS];
        self.sub_pos = 0;
        self.floor_db = f32::INFINITY;
        self.set_threshold();
        self.gain_db = -self.params.range_db;
        self.gain = db_to_lin(self.gain_db);
    }

    fn process(&mut self, buf: &mut [f32]) {
        let closed_db = -self.params.range_db;
        for x in buf.iter_mut() {
            let s = self.sidechain(*x);
            let a = s.abs();
            self.env = if a > self.env { a } else { self.env * self.env_decay };
            self.fast = if a > self.fast { a } else { self.fast * self.fast_decay };
            if self.voicing.push(*x) && self.judging {
                self.onset_dec += 1;
            }
            self.block_sum += self.env;
            self.block_left -= 1;
            if self.block_left == 0 {
                self.block_left = self.block_len;
                self.auto_block();
            }

            if self.open {
                if self.judging {
                    self.age += 1;
                    if self.age <= self.head_len {
                        self.head_e += s * s;
                    } else if self.age > self.tail_from {
                        self.tail_e += s * s;
                    }
                    if self.age >= self.decide_at {
                        self.judging = false;
                        if self.is_click() {
                            self.open = false;
                            self.hold_left = 0;
                            self.rejected = true;
                            self.rearm_ref = self.fast;
                            self.fast_close = true;
                            self.clicks = self.clicks.wrapping_add(1);
                        }
                    }
                }
                if self.open {
                    if self.env >= self.close_level {
                        self.hold_left = self.hold_len;
                    } else if self.hold_left > 0 {
                        self.hold_left -= 1;
                    } else {
                        self.open = false;
                    }
                }
            } else if self.rejected {
                // Ignore the click's own tail; a fresh onset above it reopens at once.
                self.rearm_ref *= self.rearm_decay;
                if self.env < self.close_level {
                    self.rejected = false;
                } else if self.fast >= self.open_level.max(self.rearm_ref * REARM_RATIO) {
                    self.open_now();
                }
            } else if self.env >= self.open_level {
                self.open_now();
            }

            if self.open {
                if !self.ramping && self.gain < 1.0 {
                    self.ramping = true;
                    self.ramp_pos = 0;
                    self.ramp_from = self.gain;
                    self.fast_close = false;
                }
                if self.ramping {
                    // Raised cosine: no corner at either end, so no click even on a hard onset.
                    self.ramp_pos += 1;
                    if self.ramp_pos >= self.ramp_len {
                        self.ramping = false;
                        self.gain = 1.0;
                        self.gain_db = 0.0;
                    } else {
                        let t = self.ramp_pos as f32 / self.ramp_len as f32;
                        let w = 0.5 - 0.5 * (PI * t).cos();
                        self.gain = self.ramp_from + (1.0 - self.ramp_from) * w;
                        self.gain_db = lin_to_db(self.gain);
                    }
                }
            } else {
                self.ramping = false;
                if self.gain_db != closed_db {
                    let c = if self.fast_close { self.click_release } else { self.release };
                    let d = closed_db - self.gain_db;
                    self.gain_db = if d.abs() < 1e-3 { closed_db } else { self.gain_db + d * c };
                    self.gain = db_to_lin(self.gain_db);
                }
            }
            *x *= self.gain;
        }
        self.env = flush(self.env);
        self.fast = flush(self.fast);
        self.rearm_ref = flush(self.rearm_ref);
        self.side_hp.iter_mut().for_each(Biquad::flush);
        self.side_lp.flush();
        self.voicing.flush();
        if !self.block_sum.is_finite() {
            self.block_sum = 0.0;
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        -self.gain_db
    }
}
