use crate::util::{
    clamp_or,
    bandpass, db_to_amp40, flush, high_shelf_amp, highpass, low_shelf_amp, lowpass, one_pole_coef,
    peaking_amp, power_to_db, Angle, Biquad, Coefs, Smoother,
};
use crate::Module;

pub const BANDS: usize = 16;
const CTRL: usize = 16;
const LOW_HZ: f32 = 80.0;
const HIGH_HZ: f32 = 16_000.0;
const DETECT_Q: f32 = 2.5;
const CUT_Q: f32 = 2.0;
const EDGE_Q: f32 = 0.7071;
const MAX_REDUCTION_DB: f32 = 30.0;
const SUB_WINDOWS: usize = 8;
const SUB_WINDOW_MS: f32 = 200.0;
const WARMUP_MS: f32 = 100.0;
// The minimum of a smoothed noise power sits a few dB under its mean.
const FLOOR_BIAS_DB: f32 = 3.0;
const OPEN_MS: f32 = 3.0;
const CLOSE_MS: f32 = 60.0;
const FLOOR_FALL_MS: f32 = 30.0;
const FLOOR_RISE_MS: f32 = 400.0;
/// Once the minimum window has filled, the floor may climb at most this fast. A vowel,
/// a sung note or a hum held longer than the window then stays above the floor for
/// many seconds instead of being learned as noise after 1.6 s; a real rise in the
/// noise is still followed, only gradually.
const FLOOR_RISE_DB_PER_S: f32 = 3.0;
const CAP_AFTER_ROTATIONS: usize = 2 * SUB_WINDOWS;
const AMOUNT_GLIDE_MS: f32 = 50.0;
const LEVEL_FLOOR_DB: f32 = -140.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DenoiseParams {
    pub amount: f32,
    pub sensitivity_db: f32,
}

impl Default for DenoiseParams {
    fn default() -> Self {
        Self { amount: 40.0, sensitivity_db: 12.0 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    LowShelf,
    Peak,
    HighShelf,
}

#[derive(Clone, Copy)]
struct Band {
    shape: Shape,
    cos: f64,
    alpha: f64,
    detector: Biquad,
    cut: Biquad,
    fast_coef: f32,
    slow_coef: f32,
    fast: f32,
    slow: f32,
    sub_min: f32,
    history: [f32; SUB_WINDOWS],
    floor_db: f32,
    floor_ready: bool,
    gain_db: f32,
}

impl Band {
    fn new(sample_rate: f32, index: usize) -> Self {
        let ratio = (HIGH_HZ / LOW_HZ).powf(1.0 / (BANDS - 1) as f32);
        let center = (LOW_HZ * ratio.powi(index as i32)).min(sample_rate * 0.45);
        let shape = if index == 0 {
            Shape::LowShelf
        } else if index == BANDS - 1 {
            Shape::HighShelf
        } else {
            Shape::Peak
        };
        let (detector, bandwidth, cut_freq, cut_q) = match shape {
            Shape::LowShelf => {
                let edge = center * 1.4;
                (lowpass(Angle::new(sample_rate, edge), EDGE_Q), edge, center * 1.2, EDGE_Q)
            }
            Shape::HighShelf => {
                let edge = center / 1.4;
                let bw = (sample_rate * 0.5 - edge).max(edge);
                (highpass(Angle::new(sample_rate, edge), EDGE_Q), bw, center / 1.2, EDGE_Q)
            }
            Shape::Peak => (
                bandpass(Angle::new(sample_rate, center), DETECT_Q),
                center / DETECT_Q,
                center,
                CUT_Q,
            ),
        };
        let angle = Angle::new(sample_rate, cut_freq);
        // Narrow bands fluctuate more, so they average over longer windows.
        let fast_ms = (4000.0 / bandwidth).clamp(4.0, 80.0);
        let slow_ms = (16000.0 / bandwidth).clamp(20.0, 300.0);
        Band {
            shape,
            cos: angle.cos,
            alpha: angle.alpha(cut_q),
            detector: Biquad::new(detector),
            cut: Biquad::default(),
            fast_coef: one_pole_coef(fast_ms, sample_rate),
            slow_coef: one_pole_coef(slow_ms, sample_rate),
            fast: 0.0,
            slow: 0.0,
            sub_min: f32::INFINITY,
            history: [f32::INFINITY; SUB_WINDOWS],
            floor_db: 0.0,
            floor_ready: false,
            gain_db: 0.0,
        }
    }

    fn reset(&mut self) {
        self.detector.reset();
        self.cut.set(Coefs::IDENTITY);
        self.cut.reset();
        self.fast = 0.0;
        self.slow = 0.0;
        self.sub_min = f32::INFINITY;
        self.history = [f32::INFINITY; SUB_WINDOWS];
        self.floor_ready = false;
        self.gain_db = 0.0;
    }

    fn cut_coefs(&self) -> Coefs {
        let amp = db_to_amp40(self.gain_db);
        match self.shape {
            Shape::LowShelf => low_shelf_amp(self.cos, self.alpha, amp),
            Shape::Peak => peaking_amp(self.cos, self.alpha, amp),
            Shape::HighShelf => high_shelf_amp(self.cos, self.alpha, amp),
        }
    }
}

pub struct Denoise {
    params: DenoiseParams,
    bands: [Band; BANDS],
    amount: Smoother,
    open_coef: f32,
    close_coef: f32,
    fall_coef: f32,
    rise_coef: f32,
    rise_cap_db: f32,
    rotations: usize,
    ctrl_left: usize,
    sub_len: usize,
    sub_ticks: usize,
    history_pos: usize,
    warmup_len: usize,
    warmup: usize,
    active: bool,
    reduction_db: f32,
}

impl Denoise {
    pub fn new(sample_rate: f32) -> Self {
        let params = DenoiseParams::default();
        let mut d = Self {
            params,
            bands: std::array::from_fn(|i| Band::new(sample_rate, i)),
            amount: Smoother::new(params.amount),
            open_coef: 1.0,
            close_coef: 1.0,
            fall_coef: 1.0,
            rise_coef: 1.0,
            rise_cap_db: f32::INFINITY,
            rotations: 0,
            ctrl_left: CTRL,
            sub_len: 1,
            sub_ticks: 0,
            history_pos: 0,
            warmup_len: 1,
            warmup: 1,
            active: false,
            reduction_db: 0.0,
        };
        d.set_sample_rate(sample_rate);
        d
    }

    pub fn band_reduction_db(&self) -> [f32; BANDS] {
        std::array::from_fn(|i| -self.bands[i].gain_db)
    }

    fn control(&mut self) {
        let amount = self.amount.next();
        let max_red = amount * 0.01 * MAX_REDUCTION_DB;
        let sens = self.params.sensitivity_db;
        let (open, close, fall, rise) = (self.open_coef, self.close_coef, self.fall_coef, self.rise_coef);

        let warming = self.warmup > 0;
        let mut rotate = false;
        if warming {
            self.warmup -= 1;
        } else {
            self.sub_ticks += 1;
            if self.sub_ticks >= self.sub_len {
                self.sub_ticks = 0;
                rotate = true;
            }
        }
        let slot = self.history_pos;
        // The first window is biased low while the band averages settle, so the floor
        // keeps its quick rise until that part of the history has been replaced twice.
        let rise_cap = if self.rotations >= CAP_AFTER_ROTATIONS {
            self.rise_cap_db
        } else {
            f32::INFINITY
        };

        let mut active = false;
        let mut total = 0.0;
        for b in self.bands.iter_mut() {
            b.fast = flush(b.fast);
            b.slow = flush(b.slow);
            b.detector.flush();
            b.cut.flush();

            let want = if warming {
                0.0
            } else {
                let fast_db = power_to_db(b.fast).max(LEVEL_FLOOR_DB);
                let slow_db = power_to_db(b.slow).max(LEVEL_FLOOR_DB);
                b.sub_min = b.sub_min.min(slow_db);
                let raw = b.history.iter().fold(b.sub_min, |m, &h| m.min(h));
                let target = raw + FLOOR_BIAS_DB;
                if b.floor_ready {
                    let d = target - b.floor_db;
                    b.floor_db += if d < 0.0 { d * fall } else { (d * rise).min(rise_cap) };
                } else {
                    b.floor_db = target;
                    b.floor_ready = true;
                }
                if rotate {
                    b.history[slot] = b.sub_min;
                    b.sub_min = f32::INFINITY;
                }
                // Smoothstep from fully cut (snr 0) to fully open (snr = sensitivity): flat at
                // both ends, so noise wobbling around the floor and speech wobbling above
                // it barely move the gain, which is what keeps the residue free of chirps.
                let u = ((fast_db - b.floor_db) / sens).clamp(0.0, 1.0);
                let pass = u * u * (3.0 - 2.0 * u);
                -max_red * (1.0 - pass)
            };

            if b.gain_db != want {
                let d = want - b.gain_db;
                let c = if d > 0.0 { open } else { close };
                b.gain_db = if d.abs() < 1e-3 { want } else { b.gain_db + d * c };
                let coefs = b.cut_coefs();
                b.cut.set(coefs);
            }
            if b.gain_db != 0.0 {
                active = true;
            }
            total += b.gain_db;
        }
        if rotate {
            self.history_pos = (self.history_pos + 1) % SUB_WINDOWS;
            if self.rotations < CAP_AFTER_ROTATIONS {
                self.rotations += 1;
            }
        }
        if self.active && !active {
            for b in self.bands.iter_mut() {
                b.cut.reset();
            }
        }
        self.active = active;
        self.reduction_db = -total / BANDS as f32;
    }
}

impl Module for Denoise {
    type Params = DenoiseParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        let rate = sample_rate / CTRL as f32;
        self.bands = std::array::from_fn(|i| Band::new(sample_rate, i));
        self.amount.set_time(AMOUNT_GLIDE_MS, rate);
        self.open_coef = one_pole_coef(OPEN_MS, rate);
        self.close_coef = one_pole_coef(CLOSE_MS, rate);
        self.fall_coef = one_pole_coef(FLOOR_FALL_MS, rate);
        self.rise_coef = one_pole_coef(FLOOR_RISE_MS, rate);
        self.rise_cap_db = FLOOR_RISE_DB_PER_S / rate;
        self.sub_len = ((SUB_WINDOW_MS * 0.001 * rate) as usize).max(1);
        self.warmup_len = ((WARMUP_MS * 0.001 * rate) as usize).max(1);
        self.reset();
    }

    fn set_params(&mut self, p: &DenoiseParams) {
        self.params = DenoiseParams {
            amount: clamp_or(p.amount, 0.0, 100.0, 0.0),
            sensitivity_db: clamp_or(p.sensitivity_db, 3.0, 24.0, 12.0),
        };
        self.amount.set_target(self.params.amount);
    }

    fn params(&self) -> DenoiseParams {
        self.params
    }

    fn reset(&mut self) {
        for b in self.bands.iter_mut() {
            b.reset();
        }
        self.amount.snap();
        self.ctrl_left = CTRL;
        self.sub_ticks = 0;
        self.history_pos = 0;
        self.rotations = 0;
        self.warmup = self.warmup_len;
        self.active = false;
        self.reduction_db = 0.0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let mut i = 0;
        while i < buf.len() {
            let n = self.ctrl_left.min(buf.len() - i);
            let active = self.active;
            for x in buf[i..i + n].iter_mut() {
                let input = *x;
                let mut y = input;
                for b in self.bands.iter_mut() {
                    let d = b.detector.tick(input);
                    let p = d * d;
                    b.fast += (p - b.fast) * b.fast_coef;
                    b.slow += (p - b.slow) * b.slow_coef;
                    if active {
                        y = b.cut.tick(y);
                    }
                }
                *x = y;
            }
            i += n;
            self.ctrl_left -= n;
            if self.ctrl_left == 0 {
                self.ctrl_left = CTRL;
                self.control();
            }
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        self.reduction_db
    }
}
