//! Drift resampler for the virtual cable whose target fill follows the measured jitter.
//!
//! Same Hermite interpolation and PI clock loop as `voicechain_bridge::DriftResampler`, but the
//! loop works on the fill error in frames rather than relative to the target, so the target can
//! move while audio runs. The target only slews slower than the loop's correction range, so a
//! change is absorbed as a pitch shift below 0.1 % (inaudible) instead of a skip or a gap.

use voicechain_bridge::{Consumer, RenderStats, SincInterp};

const CHUNK: usize = 256;
const MAX_CORR: f64 = 0.001;
const FILL_TAU: f64 = 0.5;
// Loop natural frequency (rad/s), critically damped: settles in ~15 s, far slower than block jitter.
const OMEGA: f64 = 0.3;
const FADE_SECONDS: f64 = 0.005;

/// Window of the mean fill that deviations are measured against.
const MEAN_TAU: f64 = 1.0;
/// Window of the jitter variance.
const VAR_TAU: f64 = 4.0;
/// Statistics must cover this long before the target may move.
const WARMUP_S: f64 = 2.0;
/// Target slew as a share of the input rate per second. Both stay well below MAX_CORR, so the
/// clock loop (type 2: tracks a ramp without error) follows without hitting its limit.
const RISE: f64 = 0.0005;
const FALL: f64 = 0.0003;
/// After an underrun the target is not lowered again for this long.
const HOLD_S: f64 = 10.0;
const SIGMAS: f64 = 3.0;

fn smoothing(dt: f64, tau: f64) -> f64 {
    1.0 - (-dt / tau).exp()
}

/// Target fill = frames pulled per callback + 3 sigma of the fill seen at the callbacks,
/// clamped to [min, max]. Starts at `max` (the old fixed margin) and comes down slowly.
pub(crate) struct JitterTarget {
    rate: f64,
    pull: f64,
    min: f64,
    max: f64,
    target: f64,
    mean: f64,
    var: f64,
    fresh: bool,
    seen: f64,
    hold: f64,
}

impl JitterTarget {
    /// All sizes in input frames: `pull` is what one render callback consumes.
    pub fn new(in_rate: u32, pull: usize, min: usize, max: usize) -> Self {
        let min = min.max(1) as f64;
        let max = (max as f64).max(min);
        Self {
            rate: in_rate.max(1) as f64,
            pull: pull as f64,
            min,
            max,
            target: max,
            mean: 0.0,
            var: 0.0,
            fresh: true,
            seen: 0.0,
            hold: 0.0,
        }
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    /// One render callback while running: `fill` is the input frames buffered just before it,
    /// `dt` the callback length in seconds.
    pub fn observe(&mut self, fill: f64, dt: f64) {
        if self.fresh {
            self.fresh = false;
            self.mean = fill;
        }
        let d = fill - self.mean;
        self.mean += d * smoothing(dt, MEAN_TAU);
        self.var += (d * d - self.var) * smoothing(dt, VAR_TAU);
        self.seen += dt;
        self.hold = (self.hold - dt).max(0.0);
        if self.seen < WARMUP_S {
            return;
        }
        let want = (self.pull + SIGMAS * self.var.sqrt()).clamp(self.min, self.max);
        if want > self.target {
            self.target = want.min(self.target + RISE * self.rate * dt);
        } else if self.hold <= 0.0 {
            self.target = want.max(self.target - FALL * self.rate * dt);
        }
    }

    /// The ring ran dry: raise at once (output is already fading out, so the step is silent),
    /// and keep the spread at least as large as the new target implies so it is not undone.
    pub fn underrun(&mut self) {
        let step = (0.5 * self.pull).max(0.002 * self.rate);
        self.target = (self.target + step).min(self.max);
        let sigma = ((self.target - self.pull) / SIGMAS).max(0.0);
        self.var = self.var.max(sigma * sigma);
        self.hold = HOLD_S;
        self.fresh = true;
        self.seen = 0.0;
    }
}

pub(crate) struct CableDrift {
    out_rate: u32,
    jitter: JitterTarget,
    base: f64,
    kp: f64,
    ki: f64,
    corr: f64,
    integ: f64,
    fill_lp: f64,
    running: bool,
    interp: SincInterp,
    frac: f64,
    inbuf: Vec<f32>,
    in_r: usize,
    in_w: usize,
    fade_len: usize,
    fade_pos: usize,
    decay_val: f32,
    decay_left: usize,
}

impl CableDrift {
    pub fn new(in_rate: u32, out_rate: u32, jitter: JitterTarget) -> Self {
        let in_rate = in_rate.max(1);
        let out_rate = out_rate.max(1);
        let base = in_rate as f64 / out_rate as f64;
        // The plant integrates the rate error: d(fill)/dt = -in_rate * corr.
        let g = in_rate as f64;
        let cap = (CHUNK as f64 * base * (1.0 + 2.0 * MAX_CORR)).ceil() as usize + 8;
        Self {
            out_rate,
            fill_lp: jitter.target(),
            jitter,
            base,
            kp: 2.0 * OMEGA / g,
            ki: OMEGA * OMEGA / g,
            corr: 0.0,
            integ: 0.0,
            running: false,
            interp: SincInterp::new(base),
            frac: 0.0,
            inbuf: vec![0.0; cap],
            in_r: 0,
            in_w: 0,
            fade_len: ((out_rate as f64 * FADE_SECONDS) as usize).max(1),
            fade_pos: 0,
            decay_val: 0.0,
            decay_left: 0,
        }
    }

    /// Current target fill in input frames.
    pub fn target(&self) -> usize {
        self.jitter.target().round() as usize
    }

    pub fn render(&mut self, src: &mut Consumer, out: &mut [f32]) -> RenderStats {
        let fill = src.len() + self.pending();
        if out.is_empty() {
            return self.stats(false, fill);
        }
        let dt = out.len() as f64 / self.out_rate as f64;
        if self.running {
            self.jitter.observe(fill as f64, dt);
        } else {
            if fill < self.target().max(1) || self.decay_left > 0 {
                self.write_decay(out);
                return self.stats(false, fill);
            }
            self.start(fill);
        }

        self.update_control(fill as f64, dt);
        let step = self.ratio();
        let block_need = (out.len() as f64 * step).ceil() as usize;
        let target = self.target();
        let resync = fill > target.saturating_mul(4) + block_need;

        let mut pos = 0;
        let mut starved = false;
        while pos < out.len() && !starved {
            let end = (pos + CHUNK).min(out.len());
            let need = (self.frac + (end - pos) as f64 * step).floor() as usize + 2;
            self.refill(src, need);
            for j in pos..end {
                let mut y = self.interp.sample(self.frac);
                if self.fade_pos < self.fade_len {
                    y *= self.fade_pos as f32 / self.fade_len as f32;
                    self.fade_pos += 1;
                }
                out[j] = y;
                self.frac += step;
                while self.frac >= 1.0 {
                    if self.in_r == self.in_w {
                        starved = true;
                        break;
                    }
                    let s = self.inbuf[self.in_r];
                    self.in_r += 1;
                    self.interp.push(s);
                    self.frac -= 1.0;
                }
                if starved {
                    pos = j + 1;
                    break;
                }
            }
            if !starved {
                pos = end;
            }
        }

        if starved {
            // Hold the last sample and ramp it down instead of jumping to zero.
            self.decay_val = out[pos - 1];
            self.decay_left = self.fade_len;
            self.write_decay(&mut out[pos..]);
            self.running = false;
            self.interp.clear();
            self.frac = 0.0;
            self.fade_pos = 0;
            self.jitter.underrun();
            return self.stats(true, fill);
        }

        if resync {
            fade_out_tail(out, self.fade_len);
            let mut excess = (src.len() + self.pending()).saturating_sub(target);
            let local = excess.min(self.pending());
            self.in_r += local;
            excess -= local;
            src.skip(excess);
            self.interp.clear();
            self.frac = 0.0;
            self.fade_pos = 0;
            self.fill_lp = target as f64;
        }

        self.stats(false, fill)
    }

    fn ratio(&self) -> f64 {
        self.base * (1.0 + self.corr)
    }

    fn pending(&self) -> usize {
        self.in_w - self.in_r
    }

    fn stats(&self, underrun: bool, fill: usize) -> RenderStats {
        RenderStats { underrun, fill, ratio: self.ratio() }
    }

    fn write_decay(&mut self, out: &mut [f32]) {
        for v in out.iter_mut() {
            if self.decay_left == 0 {
                *v = 0.0;
                continue;
            }
            self.decay_left -= 1;
            *v = self.decay_val * self.decay_left as f32 / self.fade_len as f32;
        }
    }

    fn start(&mut self, fill: usize) {
        self.running = true;
        self.interp.clear();
        self.frac = 0.0;
        self.fade_pos = 0;
        self.fill_lp = fill as f64;
        self.integ = 0.0;
        self.corr = 0.0;
    }

    fn update_control(&mut self, fill: f64, dt: f64) {
        let a = smoothing(dt, FILL_TAU);
        self.fill_lp += a * (fill - self.fill_lp);
        let e = self.fill_lp - self.jitter.target();
        let lim = MAX_CORR / self.ki;
        self.integ = (self.integ + e * dt).clamp(-lim, lim);
        self.corr = (self.kp * e + self.ki * self.integ).clamp(-MAX_CORR, MAX_CORR);
    }

    fn refill(&mut self, src: &mut Consumer, need: usize) {
        let have = self.pending();
        if have >= need {
            return;
        }
        if self.in_w + (need - have) > self.inbuf.len() {
            self.inbuf.copy_within(self.in_r..self.in_w, 0);
            self.in_r = 0;
            self.in_w = have;
        }
        let want = (need - have).min(self.inbuf.len() - self.in_w);
        let got = src.pop(&mut self.inbuf[self.in_w..self.in_w + want]);
        self.in_w += got;
    }
}

fn fade_out_tail(buf: &mut [f32], fade_len: usize) {
    let n = buf.len();
    let m = n.min(fade_len);
    for k in 0..m {
        buf[n - m + k] *= (m - k) as f32 / (m + 1) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voicechain_bridge::ring;

    #[test]
    fn steady_fill_lowers_target_to_floor() {
        let mut j = JitterTarget::new(48_000, 144, 200, 600);
        assert_eq!(j.target(), 600.0);
        for _ in 0..(60 * 333) {
            j.observe(400.0, 0.003);
        }
        assert!((j.target() - 200.0).abs() < 1.0, "target {}", j.target());
    }

    #[test]
    fn target_moves_slowly() {
        let mut j = JitterTarget::new(48_000, 144, 200, 600);
        for _ in 0..(3 * 333) {
            j.observe(400.0, 0.003);
        }
        // One second past warm-up at FALL = 0.03 %/s of 48 kHz: ~14 frames.
        assert!(j.target() > 580.0, "target {}", j.target());
    }

    #[test]
    fn underrun_raises_at_once_and_holds() {
        let mut j = JitterTarget::new(48_000, 144, 200, 600);
        for _ in 0..(60 * 333) {
            j.observe(400.0, 0.003);
        }
        let before = j.target();
        j.underrun();
        let after = j.target();
        assert!(after >= before + 72.0, "{before} -> {after}");
        for _ in 0..(5 * 333) {
            j.observe(after, 0.003);
        }
        assert!(j.target() >= after, "lowered during hold: {}", j.target());
    }

    #[test]
    fn jitter_keeps_target_above_spread() {
        let mut j = JitterTarget::new(48_000, 144, 200, 2000);
        let mut x = 1u32;
        for _ in 0..(120 * 333) {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (x >> 8) as f64 / (1u32 << 24) as f64 * 2.0 - 1.0;
            j.observe(800.0 + 200.0 * noise, 0.003);
        }
        // Uniform +-200 has sigma ~115: target ~ 144 + 3 * 115.
        let t = j.target();
        assert!(t > 144.0 + 2.5 * 115.0 && t < 144.0 + 3.5 * 115.0, "target {t}");
    }

    /// Producer pushes 10 ms blocks with up to 2 ms of jitter, the cable pulls 3 ms blocks at a
    /// slightly different clock. After the start there must be no underruns, no clicks, and the
    /// target must come down from the ceiling.
    #[test]
    fn adapts_without_clicks_or_underruns() {
        let in_rate = 48_000u32;
        let out_rate = 48_010u32;
        let (in_period, out_period) = (480usize, 144usize);
        let pull = (out_period as u64 * in_rate as u64).div_ceil(out_rate as u64) as usize;
        let (min, max) = (in_period + 34, in_period.max(480) + in_period);
        let mut d = CableDrift::new(in_rate, out_rate, JitterTarget::new(in_rate, pull, min, max));
        let (mut p, mut c) = ring(48_000);

        let freq = 220.0f64;
        let mut phase_in = 0usize;
        let mut block = vec![0.0f32; in_period];
        let mut out = vec![0.0f32; out_period];
        let mut x = 7u32;
        let secs = 90.0;
        let (mut t_in, mut t_out) = (0.0f64, 0.0f64);
        let mut next_in = 0.0f64;
        let mut underruns = 0;
        let mut prev = 0.0f32;
        let mut worst = 0.0f32;
        let mut started = false;
        let mut rendered = 0usize;
        while t_out < secs {
            if next_in <= t_out {
                for s in block.iter_mut() {
                    *s = (0.5 * (2.0 * std::f64::consts::PI * freq * phase_in as f64 / in_rate as f64).sin()) as f32;
                    phase_in += 1;
                }
                p.push(&block);
                t_in += in_period as f64 / in_rate as f64;
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let jitter = (x >> 8) as f64 / (1u32 << 24) as f64 * 0.002;
                next_in = t_in + jitter;
                continue;
            }
            let st = d.render(&mut c, &mut out);
            t_out += out_period as f64 / out_rate as f64;
            if st.underrun && started {
                underruns += 1;
            }
            for &s in &out {
                if started && rendered > out_rate as usize / 10 {
                    worst = worst.max((s - prev).abs());
                }
                prev = s;
                if s != 0.0 {
                    started = true;
                }
                if started {
                    rendered += 1;
                }
            }
        }
        assert_eq!(underruns, 0);
        // A 220 Hz sine at 0.5 moves at most 0.0144 per sample.
        assert!(worst < 0.02, "click: step {worst}");
        assert!(d.target() < max - 50, "target stuck at {} (max {max})", d.target());
        assert!(d.target() >= min);
    }
}
