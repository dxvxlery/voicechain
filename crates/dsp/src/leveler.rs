use crate::util::{clamp_or, db_to_lin, highpass1, one_pole_coef, power_to_db, Biquad};
use crate::Module;

const CTRL: usize = 16;
const DETECT_HP_HZ: f32 = 80.0;
const SLOWEST_MS: f32 = 3000.0;
const FASTEST_MS: f32 = 300.0;
const FAST_ENV_MS: f32 = 15.0;
/// A sudden loud word after a boosted quiet passage is pulled down this fast.
const CATCH_MS: f32 = 40.0;
/// How far above the target a short peak may go before the catch kicks in.
const CATCH_HEADROOM_DB: f32 = 9.0;
const MAX_RANGE_DB: f32 = 24.0;

/// Slowly rides the gain so the average level sits at `target_db`, never more than
/// `range_db` up or down. Below `floor_db` it is a pause: the gain freezes.
/// `speed` 0…1 maps to a time constant of about 3 s … 0.3 s.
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

pub struct Leveler {
    params: LevelerParams,
    sample_rate: f32,
    det: Biquad,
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
            det: Biquad::default(),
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

    /// True while the level is under the floor and the gain holds still.
    pub fn is_frozen(&self) -> bool {
        self.frozen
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

    fn update(&mut self) {
        let p = self.params;
        let slow_db = power_to_db(self.slow);
        let fast_db = power_to_db(self.fast);
        self.frozen = slow_db < p.floor_db || fast_db < p.floor_db - 6.0;
        if !self.frozen {
            let mut want = (p.target_db - slow_db).clamp(-p.range_db, p.range_db);
            let mut coef = if want < self.gain_db { self.down } else { self.up };
            let over = fast_db + self.gain_db - (p.target_db + CATCH_HEADROOM_DB);
            if over > 0.0 && self.gain_db - over < want {
                want = (self.gain_db - over).max(-p.range_db);
                coef = self.catch;
            }
            self.gain_db += (want - self.gain_db) * coef;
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
        self.det.set(highpass1(self.sample_rate, DETECT_HP_HZ));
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
        self.det.reset();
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
            let d = self.det.tick(*x);
            let p = d * d;
            self.slow += (p - self.slow) * sc;
            self.fast += (p - self.fast) * fc;
            self.gain += self.step;
            *x *= self.gain;
            self.left -= 1;
            if self.left == 0 {
                self.left = CTRL;
                self.update();
            }
        }
        self.det.flush();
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
