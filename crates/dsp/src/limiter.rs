use crate::util::{clamp_or, db_to_lin, flush, lin_to_db, one_pole_coef, Smoother};
use crate::Module;

const GLIDE_MS: f32 = 20.0;
/// A lookahead change while audio is running fades between the old and the new read
/// position instead of wiping the delay line.
const SWITCH_MS: f32 = 5.0;

/// True-peak sidechain: 4× polyphase windowed-sinc interpolation, `TP_TAPS` taps per
/// phase. The three in-between points of the two middle samples are estimated, which
/// puts the estimate `TP_DELAY` samples behind the input; with enough lookahead the
/// sidechain is delayed by the same amount so the estimate is still ahead of the audio.
const TP_TAPS: usize = 12;
const TP_DELAY: usize = TP_TAPS / 2;
const TP_KAISER_BETA: f64 = 6.0;

/// The longest look-ahead; the rings are sized for it.
pub const MAX_LOOKAHEAD_MS: f32 = 7.0;
/// The longest hold of the gain computer.
pub const MAX_HOLD_MS: f32 = 20.0;

/// Zero-lookahead soft clipper: linear up to `CLIP_KNEE_DB` under the ceiling, then a
/// tanh curve that reaches the ceiling only asymptotically. In that mode the gain stage
/// aims at the knee and gets `CLIP_ATTACK_MS` of attack, so it no longer bends the
/// waveform inside a cycle; what the attack lets through is rounded off by the clipper.
const CLIP_KNEE_DB: f32 = 1.0;
const CLIP_ATTACK_MS: f32 = 0.5;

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

/// Settings kept apart from `LimiterParams` so its literals stay valid. The defaults
/// give the earlier sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimiterOptions {
    /// Also limit the peaks between samples (4× interpolated sidechain; the audio is not
    /// oversampled). Off: sample peaks only.
    pub true_peak: bool,
    /// The gain stays down this long after a peak before the release starts, ms (0–20).
    /// Bridges the gaps between waveform peaks of low notes, so the gain does not ripple
    /// (distort) at twice their pitch.
    pub hold_ms: f32,
    /// Without lookahead only: a gentler gain stage followed by an anti-aliased soft
    /// clipper, instead of a gain that snaps down on every peak.
    pub soft_clip: bool,
}

impl Default for LimiterOptions {
    fn default() -> Self {
        Self { true_peak: true, hold_ms: 0.0, soft_clip: false }
    }
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0f64, 1.0f64);
    for k in 1..32 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// Kaiser-windowed sinc weights for the points ¼, ½ and ¾ of the way between taps
/// `TP_DELAY - 1` and `TP_DELAY` of the newest `TP_TAPS` samples (oldest first),
/// each phase normalised to unity at DC.
fn tp_weights() -> [[f32; TP_TAPS]; 3] {
    let half = TP_TAPS as f64 / 2.0;
    let mut out = [[0.0f32; TP_TAPS]; 3];
    for (p, row) in out.iter_mut().enumerate() {
        let frac = (p + 1) as f64 / 4.0;
        let mut w = [0.0f64; TP_TAPS];
        for (i, v) in w.iter_mut().enumerate() {
            let d = i as f64 - (TP_DELAY as f64 - 1.0) - frac;
            let sinc = if d.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d) };
            let r = (d / half).clamp(-1.0, 1.0);
            *v = sinc * bessel_i0(TP_KAISER_BETA * (1.0 - r * r).sqrt()) / bessel_i0(TP_KAISER_BETA);
        }
        let sum: f64 = w.iter().sum();
        for (o, v) in row.iter_mut().zip(w.iter()) {
            *o = (v / sum) as f32;
        }
    }
    out
}

/// Excess of the soft clipper over the identity, d(x) = f(x) − x, and its antiderivative.
/// Both are zero in the linear part, so anti-aliasing them leaves clean signal untouched
/// (first-order ADAA on the whole curve would average every pair of samples, a treble loss).
#[inline]
fn clip_excess(x: f64, t: f64, w: f64) -> f64 {
    let u = x.abs();
    if u <= t {
        0.0
    } else {
        let e = t + w * ((u - t) / w).tanh() - u;
        if x < 0.0 {
            -e
        } else {
            e
        }
    }
}

#[inline]
fn ln_cosh(z: f64) -> f64 {
    let z = z.abs();
    z + (-2.0 * z).exp().ln_1p() - std::f64::consts::LN_2
}

#[inline]
fn clip_excess_integral(x: f64, t: f64, w: f64) -> f64 {
    let u = x.abs();
    if u <= t {
        0.0
    } else {
        let v = u - t;
        t * v + w * w * ln_cosh(v / w) - 0.5 * (u * u - t * t)
    }
}

/// O(1) sliding-window minimum: a monotonic deque over a preallocated ring.
struct MinQueue {
    idx: Vec<u64>,
    val: Vec<f32>,
    head: usize,
    len: usize,
}

impl MinQueue {
    fn new(cap: usize) -> Self {
        Self { idx: vec![0; cap], val: vec![1.0; cap], head: 0, len: 0 }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// Adds sample `t` and drops everything older than the newest `window` samples.
    #[inline]
    fn push(&mut self, t: u64, v: f32, window: usize) -> f32 {
        let cap = self.val.len();
        while self.len > 0 {
            let back = (self.head + self.len - 1) % cap;
            if self.val[back] >= v {
                self.len -= 1;
            } else {
                break;
            }
        }
        let slot = (self.head + self.len) % cap;
        self.idx[slot] = t;
        self.val[slot] = v;
        self.len += 1;
        while self.idx[self.head] + window as u64 <= t {
            self.head = (self.head + 1) % cap;
            self.len -= 1;
        }
        self.val[self.head]
    }
}

/// Gain = two cascaded moving averages (together `W` = lookahead + 1 − sidechain delay
/// samples: an S-shaped ramp close to a raised cosine) of a release-smoothed sliding
/// minimum (lookahead + 1 samples, or the hold if longer) of the required gain. With the
/// audio delayed by the lookahead this never lets a peak through, and the gain is fully
/// down when the peak arrives.
/// All rings span the largest lookahead, so the lookahead can change without losing history.
pub struct Limiter {
    params: LimiterParams,
    options: LimiterOptions,
    sample_rate: f32,
    look: usize,
    /// Samples the sidechain runs behind the input (true-peak estimate), 0 or `TP_DELAY`.
    sc_delay: usize,
    /// Span of the running minimum (lookahead + 1, or the hold if longer).
    min_window: usize,
    /// Lengths of the two cascaded moving averages; together they span the lookahead
    /// minus the sidechain delay.
    n1: usize,
    n2: usize,
    hold_len: usize,
    cap: usize,
    need_cap: usize,
    hist: Vec<f32>,
    need: Vec<f32>,
    box1: Vec<f32>,
    box2: Vec<f32>,
    queue: MinQueue,
    pos: usize,
    t: u64,
    sum1: f64,
    sum2: f64,
    tp_hist: [f32; 2 * TP_TAPS],
    tp_pos: usize,
    tp_w: [[f32; TP_TAPS]; 3],
    env: f32,
    release: f32,
    smooth_gain: f32,
    clip_attack: f32,
    clip_prev: f32,
    /// Start of the soft clipper curve relative to the ceiling.
    knee: f32,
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
            options: LimiterOptions::default(),
            sample_rate,
            look: 0,
            sc_delay: 0,
            min_window: 1,
            n1: 1,
            n2: 1,
            hold_len: 0,
            cap: 0,
            need_cap: 0,
            hist: Vec::new(),
            need: Vec::new(),
            box1: Vec::new(),
            box2: Vec::new(),
            queue: MinQueue::new(1),
            pos: 0,
            t: 0,
            sum1: 1.0,
            sum2: 1.0,
            tp_hist: [0.0; 2 * TP_TAPS],
            tp_pos: 0,
            tp_w: tp_weights(),
            env: 1.0,
            release: 1.0,
            smooth_gain: 1.0,
            clip_attack: 1.0,
            clip_prev: 0.0,
            knee: db_to_lin(-CLIP_KNEE_DB),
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

    pub fn options(&self) -> LimiterOptions {
        self.options
    }

    /// Safe on the audio thread: no allocation; the gain computer is rebuilt from history.
    pub fn set_options(&mut self, o: &LimiterOptions) {
        let hold_ms = clamp_or(o.hold_ms, 0.0, MAX_HOLD_MS, 0.0);
        let next = LimiterOptions { true_peak: o.true_peak, hold_ms, soft_clip: o.soft_clip };
        if next == self.options {
            return;
        }
        self.options = next;
        self.hold_len = (hold_ms * 0.001 * self.sample_rate).round() as usize;
        self.configure();
    }

    fn capacity(&self) -> usize {
        (self.sample_rate * MAX_LOOKAHEAD_MS * 0.001).ceil() as usize + 2
    }

    fn wanted_look(&self) -> usize {
        let want = (self.params.lookahead.ms() * 0.001 * self.sample_rate).round() as usize;
        want.min(self.cap - 2)
    }

    fn soft_clipping(&self) -> bool {
        self.options.soft_clip && self.look == 0
    }

    /// Recomputes the window lengths for the current lookahead and options and rebuilds
    /// the running minimum and sums from the history rings, so nothing jumps.
    fn configure(&mut self) {
        self.sc_delay = if self.options.true_peak && self.look >= TP_DELAY { TP_DELAY } else { 0 };
        let window = self.look + 1 - self.sc_delay;
        // The minimum spans the whole lookahead even when the sidechain is delayed: that
        // covers the in-between points just before each output sample too, and keeps the
        // gain flat over a cycle of anything above 1 / (2 · lookahead).
        let span = self.look + 1;
        self.min_window = span.max(self.hold_len).min(self.need_cap - 1);
        self.n1 = window.div_ceil(2);
        self.n2 = window + 1 - self.n1;
        if self.fresh {
            self.reset();
            return;
        }
        self.queue.clear();
        let nc = self.need_cap as u64;
        for k in (1..=self.min_window as u64).rev() {
            if self.t >= k {
                let i = self.t - k;
                self.queue.push(i, self.need[(i % nc) as usize], self.min_window);
            }
        }
        let cap = self.cap;
        self.sum1 = (1..=self.n1).map(|k| self.box1[(self.pos + cap - k) % cap] as f64).sum();
        self.sum2 = (1..=self.n2).map(|k| self.box2[(self.pos + cap - k) % cap] as f64).sum();
    }

    fn apply_lookahead(&mut self) {
        let look = self.wanted_look();
        if look == self.look {
            return;
        }
        if !self.fresh {
            self.old_look = self.look;
            self.fade = 0.0;
        }
        self.look = look;
        self.configure();
    }

    /// Largest of the three interpolated points between taps `TP_DELAY - 1` and `TP_DELAY`.
    #[inline]
    fn inter_sample_peak(&self) -> f32 {
        let h = &self.tp_hist[self.tp_pos..self.tp_pos + TP_TAPS];
        let mut peak = 0.0f32;
        for w in self.tp_w.iter() {
            let v: f32 = w.iter().zip(h.iter()).map(|(k, s)| k * s).sum();
            peak = peak.max(v.abs());
        }
        peak
    }

    /// First-order antiderivative anti-aliasing of the clipper excess between the previous
    /// and the current sample.
    #[inline]
    fn soft_clip(&mut self, x: f32, c: f32) -> f32 {
        let (t, w) = ((c * self.knee) as f64, (c * (1.0 - self.knee)) as f64);
        let (a, b) = (self.clip_prev as f64, x as f64);
        self.clip_prev = x;
        if a.abs() <= t && b.abs() <= t {
            return x;
        }
        let d = if (b - a).abs() > 1e-6 {
            (clip_excess_integral(b, t, w) - clip_excess_integral(a, t, w)) / (b - a)
        } else {
            clip_excess(0.5 * (a + b), t, w)
        };
        (b + d) as f32
    }
}

#[inline]
fn back(pos: usize, k: usize, cap: usize) -> usize {
    if pos >= k {
        pos - k
    } else {
        pos + cap - k
    }
}

impl Module for Limiter {
    type Params = LimiterParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let cap = self.capacity();
        self.cap = cap;
        let hold_max = (MAX_HOLD_MS * 0.001 * sample_rate).ceil() as usize;
        self.need_cap = cap.max(hold_max) + 2;
        self.hist = vec![0.0; cap];
        self.need = vec![1.0; self.need_cap];
        self.box1 = vec![1.0; cap];
        self.box2 = vec![1.0; cap];
        self.queue = MinQueue::new(self.need_cap);
        self.ceiling.set_time(GLIDE_MS, sample_rate);
        self.release = one_pole_coef(self.params.release_ms, sample_rate);
        self.clip_attack = one_pole_coef(CLIP_ATTACK_MS, sample_rate);
        self.fade_step = 1.0 / (SWITCH_MS * 0.001 * sample_rate).max(1.0);
        self.hold_len = (self.options.hold_ms * 0.001 * sample_rate).round() as usize;
        self.look = self.wanted_look();
        self.fresh = true;
        self.configure();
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
        self.hist.iter_mut().for_each(|v| *v = 0.0);
        self.need.iter_mut().for_each(|v| *v = 1.0);
        self.box1.iter_mut().for_each(|v| *v = 1.0);
        self.box2.iter_mut().for_each(|v| *v = 1.0);
        self.queue.clear();
        self.pos = 0;
        self.t = 0;
        self.sum1 = self.n1 as f64;
        self.sum2 = self.n2 as f64;
        self.tp_hist = [0.0; 2 * TP_TAPS];
        self.tp_pos = 0;
        self.env = 1.0;
        self.smooth_gain = 1.0;
        self.clip_prev = 0.0;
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
        let need_cap = self.need_cap as u64;
        let (n1, n2) = (self.n1, self.n2);
        let (inv1, inv2) = (1.0 / n1 as f64, 1.0 / n2 as f64);
        let delayed_sc = self.sc_delay > 0;
        let true_peak = self.options.true_peak;
        let clip = self.soft_clipping();
        let aim = if clip { self.knee } else { 1.0 };
        let mut min_gain = 1.0f32;
        for x in buf.iter_mut() {
            let c = self.ceiling.next();
            let input = if x.is_finite() { *x } else { 0.0 };

            let tp = self.tp_pos;
            self.tp_hist[tp] = input;
            self.tp_hist[tp + TP_TAPS] = input;
            self.tp_pos = if tp + 1 == TP_TAPS { 0 } else { tp + 1 };
            let peak = if delayed_sc {
                // Sidechain TP_DELAY behind: the sample and the points just after it.
                let s = self.tp_hist[self.tp_pos + TP_DELAY - 1].abs();
                s.max(self.inter_sample_peak())
            } else if true_peak {
                // No room to look ahead: the in-between points arrive late, but they
                // still hold the gain down for the following peaks of a steady tone.
                input.abs().max(self.inter_sample_peak())
            } else {
                input.abs()
            };
            let target = c * aim;
            let need = if peak > target { target / peak } else { 1.0 };

            self.need[(self.t % need_cap) as usize] = need;
            let m = self.queue.push(self.t, need, self.min_window);
            self.t += 1;

            if m < self.env {
                self.env = m;
            } else {
                self.env += (m - self.env) * self.release;
            }

            let pos = self.pos;
            self.sum1 += (self.env - self.box1[back(pos, n1, cap)]) as f64;
            self.box1[pos] = self.env;
            let b1 = (self.sum1 * inv1) as f32;
            self.sum2 += (b1 - self.box2[back(pos, n2, cap)]) as f64;
            self.box2[pos] = b1;
            let mut g = (self.sum2 * inv2) as f32;
            if clip {
                self.smooth_gain = if g < self.smooth_gain { self.smooth_gain + (g - self.smooth_gain) * self.clip_attack } else { g };
                g = self.smooth_gain;
            }

            self.hist[pos] = input;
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
            let mut y = delayed * g;
            if clip {
                y = self.soft_clip(y, c);
            }
            *x = y.clamp(-c, c);
        }
        if !clip {
            self.smooth_gain = self.env;
            self.clip_prev = 0.0;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The interpolated points of a tone at fs/4 sampled 45° off its peaks find the peak.
    #[test]
    fn true_peak_weights_find_the_peak_between_samples() {
        let w = tp_weights();
        for (freq, phase) in [(12_000.0f64, std::f64::consts::FRAC_PI_4), (1000.0, 0.3), (17_000.0, 1.1)] {
            let mut best = 0.0f64;
            for n in 0..400 {
                let x: Vec<f32> =
                    (0..TP_TAPS).map(|i| ((2.0 * std::f64::consts::PI * freq * (n + i) as f64 / 48_000.0) + phase).sin() as f32).collect();
                for row in w.iter() {
                    let v: f32 = row.iter().zip(x.iter()).map(|(k, s)| k * s).sum();
                    best = best.max(v.abs() as f64);
                }
                best = best.max(x[TP_DELAY - 1].abs() as f64);
            }
            let err = 20.0 * best.log10();
            eprintln!("true-peak estimate at {freq} Hz: {err:+.3} dB");
            assert!(err.abs() < 0.2, "{freq} Hz: {err} dB");
        }
    }

    #[test]
    fn soft_clipper_stays_under_the_ceiling_and_is_transparent_below_the_knee() {
        let (t, w) = (0.8, 0.2);
        for &x in &[0.5f64, 0.8, 0.9, 1.0, 3.0, 100.0, -2.0] {
            let y = x + clip_excess(x, t, w);
            assert!(y.abs() <= 1.0 && (x.abs() <= t) == (y == x), "{x} -> {y}");
        }
        // The integral agrees with the excess.
        let (a, b) = (0.95f64, 0.95 + 1e-4);
        let d = (clip_excess_integral(b, t, w) - clip_excess_integral(a, t, w)) / (b - a);
        assert!((d - clip_excess(a, t, w)).abs() < 1e-3);
    }
}
