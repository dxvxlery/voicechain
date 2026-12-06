use crate::util::{clamp_or, db_to_lin, flush, lin_to_db, one_pole_coef, Smoother};
use crate::Module;

const GLIDE_MS: f32 = 20.0;
/// A lookahead change while audio is running fades between the old and the new read
/// position instead of wiping the delay line.
const SWITCH_MS: f32 = 5.0;

/// 6-tap Hann-windowed sinc weights for the points a quarter, a half and three quarters
/// of the way between the two middle samples of the last six (normalised to unity at
/// DC). They estimate the peaks a DAC draws between samples, which can be up to ~3 dB
/// above the samples near fs/4; at fs/4 the estimate is within 0.15 dB. Only past
/// samples are used, so this adds no latency.
const ISP: [[f32; 6]; 3] = [
    [0.014_705, -0.113_766, 0.888_368, 0.257_140, -0.047_848, 0.001_399_8],
    [0.008_591, -0.106_872, 0.598_282, 0.598_282, -0.106_872, 0.008_591],
    [0.001_399_8, -0.047_848, 0.257_140, 0.888_368, -0.113_766, 0.014_705],
];

/// Index `k` steps before `pos` in a ring of `cap` slots (`k < cap`).
#[inline]
fn back(pos: usize, k: usize, cap: usize) -> usize {
    if pos >= k {
        pos - k
    } else {
        pos + cap - k
    }
}

/// Minimum of the `n` newest values of a ring whose newest value sits at `pos`.
#[inline]
fn ring_min(ring: &[f32], pos: usize, n: usize) -> f32 {
    let end = pos + 1;
    let min = |s: &[f32], init: f32| s.iter().fold(init, |m, &v| m.min(v));
    if end >= n {
        min(&ring[end - n..end], 1.0)
    } else {
        let head = min(&ring[..end], 1.0);
        min(&ring[ring.len() - (n - end)..], head)
    }
}

/// The longest look-ahead; the rings are sized for it.
pub const MAX_LOOKAHEAD_MS: f32 = 7.0;

/// Longer look-ahead lets the gain fall more gently before a peak (fewer clipped-sounding
/// transients) at the cost of that much extra latency. 5–7 ms is what mastering limiters use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookahead {
    Off,
    HalfMs,
    OneMs,
    ThreeMs,
    FiveMs,
    SevenMs,
}

impl Lookahead {
    pub const ALL: [Lookahead; 6] =
        [Lookahead::Off, Lookahead::HalfMs, Lookahead::OneMs, Lookahead::ThreeMs, Lookahead::FiveMs, Lookahead::SevenMs];

    pub fn ms(self) -> f32 {
        match self {
            Lookahead::Off => 0.0,
            Lookahead::HalfMs => 0.5,
            Lookahead::OneMs => 1.0,
            Lookahead::ThreeMs => 3.0,
            Lookahead::FiveMs => 5.0,
            Lookahead::SevenMs => MAX_LOOKAHEAD_MS,
        }
    }

    /// The nearest available length to `ms`.
    pub fn nearest(ms: f32) -> Lookahead {
        let ms = if ms.is_finite() { ms } else { 0.0 };
        Lookahead::ALL.into_iter().fold(Lookahead::Off, |best, la| {
            if (la.ms() - ms).abs() < (best.ms() - ms).abs() {
                la
            } else {
                best
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimiterParams {
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub lookahead: Lookahead,
}

impl Default for LimiterParams {
    fn default() -> Self {
        Self { ceiling_db: -1.0, release_ms: 50.0, lookahead: Lookahead::Off }
    }
}

/// Gain = moving average (L+1) of a release-smoothed running minimum (L+1) of the
/// required gain; with the audio delayed by L this never lets a peak through.
/// The required gain also covers inter-sample peaks estimated from the last four
/// input samples, which needs no extra delay.
/// All rings span the largest lookahead, so the lookahead can change without losing history.
pub struct Limiter {
    params: LimiterParams,
    sample_rate: f32,
    look: usize,
    cap: usize,
    hist: Vec<f32>,
    need: Vec<f32>,
    boxes: Vec<f32>,
    pos: usize,
    box_sum: f64,
    prev: [f32; 5],
    env: f32,
    release: f32,
    ceiling: Smoother,
    gr_db: f32,
    fresh: bool,
    old_look: usize,
    fade: f32,
    fade_step: f32,
}

impl Limiter {
    pub fn new(sample_rate: f32) -> Self {
        let params = LimiterParams::default();
        let mut l = Self {
            params,
            sample_rate,
            look: 0,
            cap: 0,
            hist: Vec::new(),
            need: Vec::new(),
            boxes: Vec::new(),
            pos: 0,
            box_sum: 1.0,
            prev: [0.0; 5],
            env: 1.0,
            release: 1.0,
            ceiling: Smoother::new(db_to_lin(params.ceiling_db)),
            gr_db: 0.0,
            fresh: true,
            old_look: 0,
            fade: 1.0,
            fade_step: 1.0,
        };
        l.set_sample_rate(sample_rate);
        l
    }

    fn capacity(&self) -> usize {
        (self.sample_rate * MAX_LOOKAHEAD_MS * 0.001).ceil() as usize + 2
    }

    fn wanted_look(&self) -> usize {
        let want = (self.params.lookahead.ms() * 0.001 * self.sample_rate).round() as usize;
        want.min(self.cap - 2)
    }

    fn apply_lookahead(&mut self) {
        let look = self.wanted_look();
        if look == self.look {
            return;
        }
        if self.fresh {
            self.look = look;
            self.reset();
            return;
        }
        self.old_look = self.look;
        self.look = look;
        self.fade = 0.0;
        let n = look + 1;
        let cap = self.cap;
        self.box_sum = (1..=n).map(|k| self.boxes[(self.pos + cap - k) % cap] as f64).sum();
    }
}

impl Module for Limiter {
    type Params = LimiterParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let cap = self.capacity();
        self.cap = cap;
        self.hist = vec![0.0; cap];
        self.need = vec![1.0; cap];
        self.boxes = vec![1.0; cap];
        self.ceiling.set_time(GLIDE_MS, sample_rate);
        self.release = one_pole_coef(self.params.release_ms, sample_rate);
        self.fade_step = 1.0 / (SWITCH_MS * 0.001 * sample_rate).max(1.0);
        self.look = self.wanted_look();
        self.reset();
    }

    fn set_params(&mut self, p: &LimiterParams) {
        let look_changed = p.lookahead != self.params.lookahead;
        self.params = LimiterParams {
            ceiling_db: clamp_or(p.ceiling_db, -24.0, 0.0, -1.0),
            release_ms: clamp_or(p.release_ms, 1.0, 1000.0, 50.0),
            lookahead: p.lookahead,
        };
        self.ceiling.set_target(db_to_lin(self.params.ceiling_db));
        self.release = one_pole_coef(self.params.release_ms, self.sample_rate);
        if look_changed {
            self.apply_lookahead();
        }
    }

    fn params(&self) -> LimiterParams {
        self.params
    }

    fn reset(&mut self) {
        let n = self.look + 1;
        self.hist.iter_mut().for_each(|v| *v = 0.0);
        self.need.iter_mut().for_each(|v| *v = 1.0);
        self.boxes.iter_mut().for_each(|v| *v = 1.0);
        self.pos = 0;
        self.box_sum = n as f64;
        self.prev = [0.0; 5];
        self.env = 1.0;
        self.ceiling.snap();
        self.gr_db = 0.0;
        self.fresh = true;
        self.old_look = self.look;
        self.fade = 1.0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        if buf.is_empty() {
            return;
        }
        self.fresh = false;
        let cap = self.cap;
        let n = self.look + 1;
        let inv_n = 1.0 / n as f64;
        let mut min_gain = 1.0f32;
        for x in buf.iter_mut() {
            let c = self.ceiling.next();
            let input = *x;
            let [h1, h2, h3, h4, h5] = self.prev;
            let pts = [h5, h4, h3, h2, h1, input];
            let mut peak = input.abs();
            for w in ISP.iter() {
                let v: f32 = w.iter().zip(pts.iter()).map(|(k, s)| k * s).sum();
                peak = peak.max(v.abs());
            }
            self.prev = [if input.is_finite() { input } else { 0.0 }, h1, h2, h3, h4];
            let need = if peak > c { c / peak } else { 1.0 };

            let pos = self.pos;
            self.need[pos] = need;
            self.hist[pos] = input;
            let m = ring_min(&self.need, pos, n);

            if m < self.env {
                self.env = m;
            } else {
                self.env += (m - self.env) * self.release;
            }

            let leaving = self.boxes[back(pos, n, cap)];
            self.box_sum += (self.env - leaving) as f64;
            self.boxes[pos] = self.env;
            let g = (self.box_sum * inv_n) as f32;

            let delayed = if self.fade < 1.0 {
                let a = self.hist[back(pos, self.old_look, cap)];
                let b = self.hist[back(pos, self.look, cap)];
                let t = self.fade;
                self.fade = (self.fade + self.fade_step).min(1.0);
                a + (b - a) * t
            } else if self.look == 0 {
                input
            } else {
                self.hist[back(pos, self.look, cap)]
            };
            self.pos = if pos + 1 == cap { 0 } else { pos + 1 };

            min_gain = min_gain.min(g);
            *x = (delayed * g).clamp(-c, c);
        }
        if self.env > 1.0 - 1e-7 {
            self.env = 1.0;
        }
        self.env = flush(self.env);
        self.gr_db = -lin_to_db(min_gain.min(1.0));
    }

    fn latency_samples(&self) -> usize {
        self.look
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_db
    }
}
