use crate::ring::Consumer;

const CHUNK: usize = 256;
const MAX_CORR: f64 = 0.001;
const FILL_TAU: f64 = 0.5;
// Loop natural frequency (rad/s), critically damped: settles in ~15 s, far slower than block jitter.
const OMEGA: f64 = 0.3;
const FADE_SECONDS: f64 = 0.005;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderStats {
    pub underrun: bool,
    pub fill: usize,
    pub ratio: f64,
}

pub struct DriftResampler {
    out_rate: u32,
    target: usize,
    base: f64,
    kp: f64,
    ki: f64,
    corr: f64,
    integ: f64,
    fill_lp: f64,
    running: bool,
    hist: [f32; 4],
    frac: f64,
    inbuf: Vec<f32>,
    in_r: usize,
    in_w: usize,
    fade_len: usize,
    fade_pos: usize,
    decay_val: f32,
    decay_left: usize,
}

impl DriftResampler {
    pub fn new(in_rate: u32, out_rate: u32, target_fill: usize) -> Self {
        let in_rate = in_rate.max(1);
        let out_rate = out_rate.max(1);
        let base = in_rate as f64 / out_rate as f64;
        // Fill error is normalised by target, so the plant gain is in_rate / target.
        let g = in_rate as f64 / target_fill.max(1) as f64;
        let cap = (CHUNK as f64 * base * (1.0 + 2.0 * MAX_CORR)).ceil() as usize + 8;
        Self {
            out_rate,
            target: target_fill,
            base,
            kp: 2.0 * OMEGA / g,
            ki: OMEGA * OMEGA / g,
            corr: 0.0,
            integ: 0.0,
            fill_lp: target_fill as f64,
            running: false,
            hist: [0.0; 4],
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

    pub fn reset(&mut self) {
        self.running = false;
        self.hist = [0.0; 4];
        self.frac = 0.0;
        self.in_r = 0;
        self.in_w = 0;
        self.integ = 0.0;
        self.corr = 0.0;
        self.fill_lp = self.target as f64;
        self.fade_pos = 0;
        self.decay_left = 0;
    }

    pub fn render(&mut self, src: &mut Consumer, out: &mut [f32]) -> RenderStats {
        let fill = src.len() + self.pending();
        if out.is_empty() {
            return self.stats(false, fill);
        }
        if !self.running {
            if fill < self.target.max(1) || self.decay_left > 0 {
                self.write_decay(out);
                return self.stats(false, fill);
            }
            self.start(fill);
        }

        self.update_control(fill as f64, out.len() as f64 / self.out_rate as f64);
        let step = self.ratio();
        let block_need = (out.len() as f64 * step).ceil() as usize;
        let resync = fill > self.target.saturating_mul(4) + block_need;

        let mut pos = 0;
        let mut starved = false;
        while pos < out.len() && !starved {
            let end = (pos + CHUNK).min(out.len());
            let need = (self.frac + (end - pos) as f64 * step).floor() as usize + 2;
            self.refill(src, need);
            for j in pos..end {
                let [a, b, c, d] = self.hist;
                let mut y = hermite(a, b, c, d, self.frac as f32);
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
                    self.hist = [self.hist[1], self.hist[2], self.hist[3], s];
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
            // Hold the last sample and ramp it down instead of jumping to zero: the
            // starvation point can fall on the first sample of a block, too late to fade
            // what was already sent.
            self.decay_val = out[pos - 1];
            self.decay_left = self.fade_len;
            self.write_decay(&mut out[pos..]);
            self.running = false;
            self.hist = [0.0; 4];
            self.frac = 0.0;
            self.fade_pos = 0;
            return self.stats(true, fill);
        }

        if resync {
            fade_out_tail(out, self.fade_len);
            let mut excess = (src.len() + self.pending()).saturating_sub(self.target);
            let local = excess.min(self.pending());
            self.in_r += local;
            excess -= local;
            src.skip(excess);
            self.hist = [0.0; 4];
            self.frac = 0.0;
            self.fade_pos = 0;
            self.fill_lp = self.target as f64;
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
        self.hist = [0.0; 4];
        self.frac = 0.0;
        self.fade_pos = 0;
        self.fill_lp = fill as f64;
    }

    fn update_control(&mut self, fill: f64, dt: f64) {
        let a = 1.0 - (-dt / FILL_TAU).exp();
        self.fill_lp += a * (fill - self.fill_lp);
        let e = (self.fill_lp - self.target as f64) / self.target.max(1) as f64;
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

#[inline]
fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c = (x1 - xm1) * 0.5;
    let v = x0 - x1;
    let w = c + v;
    let a = w + v + (x2 - x0) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x0
}
