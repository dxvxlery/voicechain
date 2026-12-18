use crate::leveler::Voicing;
use crate::util::{db_to_lin, highpass, highpass1, lowpass, one_pole_coef, power_to_db, Angle, Biquad, Smoother};
use crate::Module;

const CTRL: usize = 16;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const DETECT_HP_HZ: f32 = 100.0;
const HF_HZ: f32 = 2000.0;
const LF_LO_HZ: f32 = 150.0;
const LF_HI_HZ: f32 = 1000.0;
const ENV_MS: f32 = 12.0;

/// How far below the recent speech level a sound still counts as speech, dB, for a
/// sensitivity of 0–1: more sensitive means a smaller gap, so quieter sounds count as breaths.
pub fn speech_gap_db(sensitivity: f32) -> f32 {
    24.0 - 14.0 * sensitivity
}
const ZC_MS: f32 = 25.0;
const MAX_AMOUNT_DB: f32 = 30.0;
/// Speech level falls this fast in pauses, so a long silence slowly lowers the reference.
const SPEECH_FALL_DB_S: f32 = 4.0;
const FLOOR_RISE_DB_S: f32 = 1.5;
const FLOOR_FALL: f32 = 0.25;
/// Quietest a breath can be above the noise floor.
const ABOVE_FLOOR_DB: f32 = 4.0;
/// A breath right after loud speech is most likely the word's tail: wait this long.
const TAIL_HOLD_MS: f32 = 70.0;
/// The candidate has to last this long before anything is turned down (at sensitivity
/// 0.5; 140…100 ms over 0…1). Unvoiced consonants inside words ("s", "f", "h") are
/// mostly shorter, breaths longer.
const CONFIRM_MS: f32 = 140.0;
const CONFIRM_SENS_MS: f32 = 40.0;
/// …and only once voiced speech has been silent this long: a consonant right after or
/// between vowels is part of the word.
const AFTER_VOICE_MS: f32 = 150.0;
/// Voicing (periodicity 0…1) is measured every hop over the last window.
const VOICING_HOP_MS: f32 = 10.0;
const VOICING_WINDOW_MS: f32 = 40.0;
/// Above this the sound is voiced speech; a breath stays below `APERIODIC`.
const VOICED: f32 = 0.6;
const APERIODIC: f32 = 0.45;
/// A voiced frame must stand this far above the noise floor.
const VOICED_ABOVE_FLOOR_DB: f32 = 10.0;
const ATTACK_MS: f32 = 35.0;
const RELEASE_MS: f32 = 6.0;
const AMOUNT_GLIDE_MS: f32 = 30.0;

/// Breath and noise-like quiet sounds between words get turned down by `amount_db`.
/// A breath is aperiodic, noise-like (bright, many zero crossings), between the noise
/// floor and the speech level, comes after voiced speech has stopped and lasts.
/// `sensitivity` (0…1) widens what counts as a breath: louder, darker, less noisy, shorter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreathParams {
    pub amount_db: f32,
    pub sensitivity: f32,
}

impl Default for BreathParams {
    fn default() -> Self {
        Self { amount_db: 10.0, sensitivity: 0.5 }
    }
}

pub struct Breath {
    params: BreathParams,
    sample_rate: f32,
    det_hp: Biquad,
    hf: Biquad,
    lf_hp: Biquad,
    lf_lp: Biquad,
    env_coef: f32,
    full: f32,
    hf_pow: f32,
    lf_pow: f32,
    zc_sign: bool,
    crossings: u32,
    zc_rate: f32,
    zc_coef: f32,
    speech_db: f32,
    floor_db: f32,
    since_loud: f32,
    voicing: Voicing,
    voicing_hop: usize,
    voicing_left: usize,
    voicing_len: usize,
    periodicity: f32,
    since_voiced: f32,
    candidate: f32,
    detected: bool,
    amount: Smoother,
    gain_db: f32,
    attack: f32,
    release: f32,
    gain: f32,
    step: f32,
    left: usize,
}

impl Breath {
    pub fn new(sample_rate: f32) -> Self {
        let mut b = Self {
            params: BreathParams::default(),
            sample_rate,
            det_hp: Biquad::default(),
            hf: Biquad::default(),
            lf_hp: Biquad::default(),
            lf_lp: Biquad::default(),
            env_coef: 1.0,
            full: 0.0,
            hf_pow: 0.0,
            lf_pow: 0.0,
            zc_sign: false,
            crossings: 0,
            zc_rate: 0.0,
            zc_coef: 1.0,
            speech_db: -60.0,
            floor_db: -90.0,
            since_loud: 0.0,
            voicing: Voicing::new(sample_rate),
            voicing_hop: 1,
            voicing_left: 1,
            voicing_len: 1,
            periodicity: 0.0,
            since_voiced: 0.0,
            candidate: 0.0,
            detected: false,
            amount: Smoother::new(BreathParams::default().amount_db),
            gain_db: 0.0,
            attack: 1.0,
            release: 1.0,
            gain: 1.0,
            step: 0.0,
            left: CTRL,
        };
        b.set_sample_rate(sample_rate);
        b
    }

    /// True while the current sound is taken for a breath.
    pub fn is_breath(&self) -> bool {
        self.detected
    }

    fn voicing_frame(&mut self) {
        self.periodicity = self.voicing.periodicity(self.voicing_len);
        let full_db = power_to_db(self.full);
        if self.periodicity > VOICED && full_db > self.floor_db + VOICED_ABOVE_FLOOR_DB {
            self.since_voiced = 0.0;
        }
    }

    fn update(&mut self) {
        let dt = CTRL as f32 / self.sample_rate;
        let s = self.params.sensitivity;
        let full_db = power_to_db(self.full);
        let tilt_db = power_to_db(self.hf_pow) - power_to_db(self.lf_pow);
        let rate = self.crossings as f32 / dt;
        self.crossings = 0;
        self.zc_rate += (rate - self.zc_rate) * self.zc_coef;

        if full_db < self.floor_db {
            self.floor_db += (full_db - self.floor_db) * FLOOR_FALL;
        } else {
            self.floor_db += FLOOR_RISE_DB_S * dt;
        }
        self.floor_db = self.floor_db.clamp(-120.0, -20.0);
        if full_db > self.speech_db {
            self.speech_db = full_db;
        } else {
            self.speech_db -= SPEECH_FALL_DB_S * dt;
        }
        self.speech_db = self.speech_db.max(self.floor_db + 18.0);

        let gap_db = speech_gap_db(s);
        let loud = full_db > self.speech_db - gap_db;
        if loud {
            self.since_loud = 0.0;
        } else {
            self.since_loud += dt * 1000.0;
        }
        self.since_voiced = (self.since_voiced + dt * 1000.0).min(1e6);
        let quiet_enough = !loud && full_db > self.floor_db + ABOVE_FLOOR_DB;
        let airy = tilt_db > 6.0 - 12.0 * s;
        let noisy = self.zc_rate > 2600.0 - 1100.0 * s;
        let aperiodic = self.periodicity < APERIODIC;
        let is_candidate = quiet_enough && airy && noisy && aperiodic && self.since_loud >= TAIL_HOLD_MS;
        if is_candidate {
            self.candidate += dt * 1000.0;
        } else {
            self.candidate = 0.0;
        }
        let confirm = CONFIRM_MS - CONFIRM_SENS_MS * s;
        self.detected = self.candidate >= confirm && self.since_voiced >= AFTER_VOICE_MS;

        let mut amount = 0.0;
        for _ in 0..CTRL {
            amount = self.amount.next();
        }
        let target = if self.detected { -amount } else { 0.0 };
        let coef = if target < self.gain_db { self.attack } else { self.release };
        self.gain_db += (target - self.gain_db) * coef;
        if self.gain_db.abs() < 1e-3 && target == 0.0 {
            self.gain_db = 0.0;
        }
        self.step = (db_to_lin(self.gain_db) - self.gain) / CTRL as f32;
    }
}

impl Module for Breath {
    type Params = BreathParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        let sr = self.sample_rate;
        self.det_hp.set(highpass1(sr, DETECT_HP_HZ));
        self.hf.set(highpass(Angle::new(sr, HF_HZ), BUTTERWORTH_Q));
        self.lf_hp.set(highpass(Angle::new(sr, LF_LO_HZ), BUTTERWORTH_Q));
        self.lf_lp.set(lowpass(Angle::new(sr, LF_HI_HZ), BUTTERWORTH_Q));
        self.env_coef = one_pole_coef(ENV_MS, sr);
        let ctrl_rate = sr / CTRL as f32;
        self.zc_coef = one_pole_coef(ZC_MS, ctrl_rate);
        self.attack = one_pole_coef(ATTACK_MS, ctrl_rate);
        self.release = one_pole_coef(RELEASE_MS, ctrl_rate);
        self.amount.set_time(AMOUNT_GLIDE_MS, sr);
        self.voicing.set_sample_rate(sr);
        let rate = self.voicing.rate();
        self.voicing_hop = ((rate * VOICING_HOP_MS * 0.001) as usize).max(1);
        self.voicing_len = ((rate * VOICING_WINDOW_MS * 0.001) as usize).max(16);
        self.reset();
    }

    fn set_params(&mut self, p: &BreathParams) {
        let amount = if p.amount_db.is_finite() { p.amount_db.clamp(0.0, MAX_AMOUNT_DB) } else { 0.0 };
        let sens = if p.sensitivity.is_finite() { p.sensitivity.clamp(0.0, 1.0) } else { 0.5 };
        self.params = BreathParams { amount_db: amount, sensitivity: sens };
        self.amount.set_target(amount);
    }

    fn params(&self) -> BreathParams {
        self.params
    }

    fn reset(&mut self) {
        self.det_hp.reset();
        self.hf.reset();
        self.lf_hp.reset();
        self.lf_lp.reset();
        self.full = 0.0;
        self.hf_pow = 0.0;
        self.lf_pow = 0.0;
        self.zc_sign = false;
        self.crossings = 0;
        self.zc_rate = 0.0;
        self.speech_db = -60.0;
        self.floor_db = -90.0;
        self.since_loud = 0.0;
        self.voicing.reset();
        self.voicing_left = self.voicing_hop;
        self.periodicity = 0.0;
        self.since_voiced = 0.0;
        self.candidate = 0.0;
        self.detected = false;
        self.amount.snap();
        self.gain_db = 0.0;
        self.gain = 1.0;
        self.step = 0.0;
        self.left = CTRL;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let c = self.env_coef;
        for x in buf.iter_mut() {
            let d = self.det_hp.tick(*x);
            let h = self.hf.tick(d);
            let l = self.lf_lp.tick(self.lf_hp.tick(d));
            self.full += (d * d - self.full) * c;
            self.hf_pow += (h * h - self.hf_pow) * c;
            self.lf_pow += (l * l - self.lf_pow) * c;
            if self.voicing.push(*x) {
                self.voicing_left -= 1;
                if self.voicing_left == 0 {
                    self.voicing_left = self.voicing_hop;
                    self.voicing_frame();
                }
            }
            let sign = d >= 0.0;
            if sign != self.zc_sign {
                self.crossings += 1;
                self.zc_sign = sign;
            }
            self.gain += self.step;
            *x *= self.gain;
            self.left -= 1;
            if self.left == 0 {
                self.left = CTRL;
                self.update();
            }
        }
        self.det_hp.flush();
        self.hf.flush();
        self.lf_hp.flush();
        self.lf_lp.flush();
        self.voicing.flush();
        if !(self.full.is_finite() && self.hf_pow.is_finite() && self.lf_pow.is_finite()) {
            self.det_hp.reset();
            self.hf.reset();
            self.lf_hp.reset();
            self.lf_lp.reset();
            self.full = 0.0;
            self.hf_pow = 0.0;
            self.lf_pow = 0.0;
        }
        if self.full < 1e-24 {
            self.full = 0.0;
            self.hf_pow = 0.0;
            self.lf_pow = 0.0;
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        -self.gain_db
    }
}
