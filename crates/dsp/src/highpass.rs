use std::f32::consts::FRAC_1_SQRT_2;

use crate::util::{clamp_or, highpass1_64, highpass_64, Angle, Smoother, TptBiquad, TptCoefs};
use crate::Module;

const CTRL: usize = 32;
const GLIDE_MS: f32 = 30.0;
/// A slope change crossfades from the running filter to the new one over this time.
const SLOPE_FADE_MS: f32 = 10.0;
/// Recent input kept to warm the new filter up, so it joins already settled.
const WARM_MS: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slope {
    Db12,
    Db18,
    Db24,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighPassParams {
    pub freq_hz: f32,
    pub slope: Slope,
}

impl Default for HighPassParams {
    fn default() -> Self {
        Self { freq_hz: 80.0, slope: Slope::Db18 }
    }
}

pub struct HighPass {
    params: HighPassParams,
    sample_rate: f32,
    log_freq: Smoother,
    stages: [TptBiquad; 2],
    count: usize,
    old: [TptBiquad; 2],
    old_count: usize,
    fade: f32,
    fade_step: f32,
    hist: Vec<f32>,
    hist_pos: usize,
}

#[inline]
fn cascade(stages: &mut [TptBiquad], x: f32) -> f32 {
    stages.iter_mut().fold(x, |v, s| s.tick(v))
}

impl HighPass {
    pub fn new(sample_rate: f32) -> Self {
        let params = HighPassParams::default();
        let mut h = Self {
            params,
            sample_rate,
            log_freq: Smoother::new(params.freq_hz.log2()),
            stages: [TptBiquad::default(); 2],
            count: 1,
            old: [TptBiquad::default(); 2],
            old_count: 1,
            fade: 1.0,
            fade_step: 1.0,
            hist: Vec::new(),
            hist_pos: 0,
        };
        h.set_sample_rate(sample_rate);
        h
    }

    /// Designs the stages for the current frequency. `glide` spreads the change over one
    /// control block, so a swept cutoff moves without steps.
    fn design(&mut self, glide: usize) {
        let sr = self.sample_rate;
        let f = self.log_freq.value().exp2();
        let a = Angle::new(sr, f);
        let (c, count) = match self.params.slope {
            Slope::Db12 => ([highpass_64(a, FRAC_1_SQRT_2), highpass_64(a, FRAC_1_SQRT_2)], 1),
            Slope::Db18 => ([highpass1_64(sr, f), highpass_64(a, 1.0)], 2),
            Slope::Db24 => ([highpass_64(a, 0.541_196_1), highpass_64(a, 1.306_563)], 2),
        };
        for (s, c) in self.stages.iter_mut().zip(c) {
            s.glide(TptCoefs::from_biquad(c), glide);
        }
        self.count = count;
    }

    /// Runs the freshly designed stages over the kept input so their state matches the signal.
    fn warm_up(&mut self) {
        let len = self.hist.len();
        let count = self.count;
        for k in 0..len {
            let i = self.hist_pos + k;
            let x = self.hist[if i >= len { i - len } else { i }];
            cascade(&mut self.stages[..count], x);
        }
        for s in self.stages.iter_mut() {
            s.flush();
        }
    }
}

impl Module for HighPass {
    type Params = HighPassParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.log_freq.set_time(GLIDE_MS, sample_rate / CTRL as f32);
        self.fade_step = 1.0 / (SLOPE_FADE_MS * 0.001 * sample_rate).max(1.0);
        self.hist = vec![0.0; ((WARM_MS * 0.001 * sample_rate) as usize).max(1)];
        self.reset();
    }

    fn set_params(&mut self, p: &HighPassParams) {
        let freq = clamp_or(p.freq_hz, 20.0, 300.0, HighPassParams::default().freq_hz);
        self.params.freq_hz = freq;
        self.log_freq.set_target(freq.log2());
        if p.slope != self.params.slope {
            self.old = self.stages;
            self.old_count = self.count;
            self.params.slope = p.slope;
            self.design(0);
            for s in self.stages.iter_mut() {
                s.reset();
            }
            self.warm_up();
            self.fade = 0.0;
        }
    }

    fn params(&self) -> HighPassParams {
        self.params
    }

    fn reset(&mut self) {
        self.log_freq.snap();
        self.design(0);
        for s in self.stages.iter_mut() {
            s.reset();
        }
        self.hist.iter_mut().for_each(|v| *v = 0.0);
        self.hist_pos = 0;
        self.fade = 1.0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let len = self.hist.len();
        for &x in buf.iter() {
            self.hist[self.hist_pos] = if x.is_finite() { x } else { 0.0 };
            self.hist_pos += 1;
            if self.hist_pos == len {
                self.hist_pos = 0;
            }
        }
        for chunk in buf.chunks_mut(CTRL) {
            if !self.log_freq.is_settled() {
                self.log_freq.next();
                self.design(CTRL);
            }
            let count = self.count;
            if self.fade < 1.0 {
                let old_count = self.old_count;
                for x in chunk.iter_mut() {
                    let new = cascade(&mut self.stages[..count], *x);
                    let old = cascade(&mut self.old[..old_count], *x);
                    let t = self.fade;
                    self.fade = (self.fade + self.fade_step).min(1.0);
                    *x = old + (new - old) * t;
                }
                continue;
            }
            for s in self.stages[..count].iter_mut() {
                for x in chunk.iter_mut() {
                    *x = s.tick(*x);
                }
            }
        }
        for s in self.stages.iter_mut().chain(self.old.iter_mut()) {
            s.flush();
        }
    }
}
