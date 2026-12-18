//! Match EQ: a 1/3-octave graphic EQ that follows a target curve (reference voice matching).
//!
//! Neighbouring bells overlap, so setting each bell to its target gain overshoots wherever the
//! curve is broad. The filter gains are solved instead (accurate graphic EQ, after Välimäki and
//! Liski): the interaction matrix holds the dB response of every bell at every centre and
//! midpoint for a unit gain; a weighted least-squares pseudo-inverse of it maps the target to
//! filter gains, and a few refinement passes correct for the bell shape changing with gain.
//! Everything works on fixed-size arrays, so `set_params` is safe on the audio thread.

use crate::util::{clamp_or, peaking_amp_64, Angle, Coefs64, Smoother, TptBiquad, TptCoefs};
use crate::Module;

/// Number of bands: 1/3 octave from 62.5 Hz to 16 kHz.
pub const MATCH_BANDS: usize = 25;
/// Accepted target range per band, dB.
pub const MATCH_MAX_DB: f32 = 12.0;

/// Evaluation points: every centre and the log-midpoint between neighbours.
const POINTS: usize = 2 * MATCH_BANDS - 1;
const BAND_Q: f32 = 2.5;
/// Gain of the prototype bell the interaction matrix is measured with, dB.
const PROTO_DB: f64 = 6.0;
const MID_WEIGHT: f64 = 0.5;
const RIDGE: f64 = 1e-4;
const REFINE: usize = 4;
const FILTER_MAX_DB: f64 = 24.0;
/// Bands above this fraction of the sample rate are left out.
const TOP_FRACTION: f32 = 0.45;
const CTRL: usize = 32;
const GLIDE_MS: f32 = 30.0;

/// Band centres, Hz: 1000·2^(k/3) for k = −12..12.
pub fn match_centres() -> [f32; MATCH_BANDS] {
    std::array::from_fn(|i| 1000.0 * ((i as f32 - 12.0) / 3.0).exp2())
}

fn point_hz(p: usize) -> f32 {
    1000.0 * ((p as f32 - 24.0) / 6.0).exp2()
}

fn point_weight(p: usize) -> f64 {
    if p % 2 == 0 {
        1.0
    } else {
        MID_WEIGHT
    }
}

/// `gains_db`: target curve per band (as from the reference analysis). `amount`: 0..100 %,
/// scales the curve in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchEqParams {
    pub gains_db: [f32; MATCH_BANDS],
    pub amount: f32,
}

impl Default for MatchEqParams {
    fn default() -> Self {
        Self { gains_db: [0.0; MATCH_BANDS], amount: 100.0 }
    }
}

/// |H(e^jw)|² of a biquad; `t` = [cos w, sin w, cos 2w, sin 2w].
#[inline]
fn power(c: &Coefs64, t: &[f64; 4]) -> f64 {
    let [c1, s1, c2, s2] = *t;
    let (nr, ni) = (c.b0 + c.b1 * c1 + c.b2 * c2, c.b1 * s1 + c.b2 * s2);
    let (dr, di) = (1.0 + c.a1 * c1 + c.a2 * c2, c.a1 * s1 + c.a2 * s2);
    (nr * nr + ni * ni) / (dr * dr + di * di).max(1e-300)
}

pub struct MatchEq {
    params: MatchEqParams,
    sample_rate: f32,
    /// Bands below the Nyquist guard; the rest stay at 0 dB.
    active: usize,
    trig: [[f64; 4]; POINTS],
    /// (cos w0, alpha) per band.
    bands: [(f64, f64); MATCH_BANDS],
    /// Least-squares pseudo-inverse: filter gains = solver · point targets.
    solver: [[f64; POINTS]; MATCH_BANDS],
    target: [f32; MATCH_BANDS],
    gains: [Smoother; MATCH_BANDS],
    filters: [TptBiquad; MATCH_BANDS],
    live: [bool; MATCH_BANDS],
    pos: usize,
}

impl MatchEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            params: MatchEqParams::default(),
            sample_rate: 48_000.0,
            active: 0,
            trig: [[1.0, 0.0, 1.0, 0.0]; POINTS],
            bands: [(1.0, 0.0); MATCH_BANDS],
            solver: [[0.0; POINTS]; MATCH_BANDS],
            target: [0.0; MATCH_BANDS],
            gains: [Smoother::new(0.0); MATCH_BANDS],
            filters: [TptBiquad::default(); MATCH_BANDS],
            live: [false; MATCH_BANDS],
            pos: 0,
        };
        eq.set_sample_rate(sample_rate);
        eq
    }

    /// Filter gains (dB) the solver chose for the current curve and amount.
    pub fn filter_gains_db(&self) -> [f32; MATCH_BANDS] {
        self.target
    }

    /// Designed magnitude response at `freq_hz` for the current targets, dB (for drawing).
    pub fn response_db(&self, freq_hz: f32) -> f32 {
        let a = Angle::new(self.sample_rate, freq_hz);
        let (c2, s2) = (2.0 * a.cos * a.cos - 1.0, 2.0 * a.sin * a.cos);
        let t = [a.cos, a.sin, c2, s2];
        let mut prod = 1.0f64;
        for m in 0..self.active {
            if self.target[m] != 0.0 {
                prod *= power(&self.coefs(m, self.target[m] as f64), &t);
            }
        }
        (10.0 * prod.max(1e-30).log10()) as f32
    }

    fn points(&self) -> usize {
        if self.active == 0 {
            0
        } else {
            2 * self.active - 1
        }
    }

    fn coefs(&self, m: usize, gain_db: f64) -> Coefs64 {
        let (cos, alpha) = self.bands[m];
        peaking_amp_64(cos, alpha, 10f64.powf(gain_db / 40.0))
    }

    fn response_at_points(&self, g: &[f64; MATCH_BANDS], out: &mut [f64; POINTS]) {
        let np = self.points();
        let mut prod = [1.0f64; POINTS];
        for (m, &gain) in g.iter().enumerate().take(self.active) {
            if gain == 0.0 {
                continue;
            }
            let c = self.coefs(m, gain);
            for p in 0..np {
                prod[p] *= power(&c, &self.trig[p]);
            }
        }
        for p in 0..np {
            out[p] = 10.0 * prod[p].max(1e-30).log10();
        }
    }

    fn apply_solver(&self, err: &[f64; POINTS], g: &mut [f64; MATCH_BANDS]) {
        let np = self.points();
        for (m, gm) in g.iter_mut().enumerate().take(self.active) {
            let row = &self.solver[m];
            let d: f64 = (0..np).map(|p| row[p] * err[p]).sum();
            let v = *gm + d;
            *gm = if v.is_finite() { v.clamp(-FILTER_MAX_DB, FILTER_MAX_DB) } else { 0.0 };
        }
    }

    /// Filter gains that make the cascade hit `t` at the centres (and its linear interpolation
    /// at the midpoints) in the least-squares sense.
    fn solve(&self, t: &[f64; MATCH_BANDS]) -> [f64; MATCH_BANDS] {
        let mut g = [0.0f64; MATCH_BANDS];
        let n = self.active;
        if t[..n].iter().all(|&x| x == 0.0) {
            return g;
        }
        let np = self.points();
        let mut tp = [0.0f64; POINTS];
        for (p, v) in tp.iter_mut().enumerate().take(np) {
            *v = if p % 2 == 0 { t[p / 2] } else { 0.5 * (t[p / 2] + t[p / 2 + 1]) };
        }
        self.apply_solver(&tp, &mut g);
        let mut resp = [0.0f64; POINTS];
        for _ in 0..REFINE {
            self.response_at_points(&g, &mut resp);
            let mut err = [0.0f64; POINTS];
            let mut worst = 0.0f64;
            for p in 0..np {
                err[p] = tp[p] - resp[p];
                worst = worst.max(err[p].abs());
            }
            if worst < 0.02 {
                break;
            }
            self.apply_solver(&err, &mut g);
        }
        g
    }

    /// Interaction matrix for the current sample rate and its regularised pseudo-inverse.
    fn build_solver(&mut self) {
        let n = self.active;
        let np = self.points();
        let mut b = [[0.0f64; MATCH_BANDS]; POINTS];
        for m in 0..n {
            let c = self.coefs(m, PROTO_DB);
            for (p, row) in b.iter_mut().enumerate().take(np) {
                row[m] = 10.0 * power(&c, &self.trig[p]).max(1e-30).log10() / PROTO_DB;
            }
        }
        let mut a = [[0.0f64; MATCH_BANDS]; MATCH_BANDS];
        let mut r = [[0.0f64; POINTS]; MATCH_BANDS];
        for i in 0..n {
            for j in 0..n {
                a[i][j] = (0..np).map(|p| point_weight(p) * b[p][i] * b[p][j]).sum();
            }
            a[i][i] += RIDGE;
            for p in 0..np {
                r[i][p] = point_weight(p) * b[p][i];
            }
        }
        // Gauss-Jordan with partial pivoting: a · solver = r.
        for col in 0..n {
            let piv = (col..n).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs())).unwrap_or(col);
            a.swap(col, piv);
            r.swap(col, piv);
            let d = a[col][col];
            if d.abs() < 1e-12 {
                a[col] = [0.0; MATCH_BANDS];
                r[col] = [0.0; POINTS];
                continue;
            }
            let inv = 1.0 / d;
            for j in 0..n {
                a[col][j] *= inv;
            }
            for p in 0..np {
                r[col][p] *= inv;
            }
            for row in 0..n {
                if row == col {
                    continue;
                }
                let f = a[row][col];
                if f == 0.0 {
                    continue;
                }
                for j in 0..n {
                    a[row][j] -= f * a[col][j];
                }
                for p in 0..np {
                    r[row][p] -= f * r[col][p];
                }
            }
        }
        self.solver = r;
    }

    fn retarget(&mut self) {
        let k = self.params.amount as f64 / 100.0;
        let t: [f64; MATCH_BANDS] =
            std::array::from_fn(|i| if i < self.active { self.params.gains_db[i] as f64 * k } else { 0.0 });
        let g = self.solve(&t);
        for i in 0..MATCH_BANDS {
            self.target[i] = g[i] as f32;
            self.gains[i].set_target(self.target[i]);
        }
    }

    fn control(&mut self) {
        for m in 0..self.active {
            if !self.gains[m].is_settled() {
                let v = self.gains[m].next();
                let c = TptCoefs::from_biquad(self.coefs(m, v as f64));
                self.filters[m].glide(c, CTRL);
            }
            let on = self.gains[m].value() != 0.0;
            if !on && self.live[m] {
                self.filters[m].reset();
            }
            self.live[m] = on;
        }
    }
}

impl Module for MatchEq {
    type Params = MatchEqParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = clamp_or(sample_rate, 8_000.0, 768_000.0, 48_000.0);
        self.sample_rate = sr;
        let top = sr * TOP_FRACTION;
        let centres = match_centres();
        self.active = centres.iter().take_while(|&&f| f <= top).count();
        for (m, b) in self.bands.iter_mut().enumerate() {
            let a = Angle::new(sr, centres[m]);
            *b = (a.cos, a.alpha(BAND_Q));
        }
        for (p, t) in self.trig.iter_mut().enumerate() {
            let a = Angle::new(sr, point_hz(p));
            *t = [a.cos, a.sin, 2.0 * a.cos * a.cos - 1.0, 2.0 * a.sin * a.cos];
        }
        for s in self.gains.iter_mut() {
            s.set_time(GLIDE_MS, sr / CTRL as f32);
        }
        self.build_solver();
        self.retarget();
        self.reset();
    }

    fn set_params(&mut self, p: &MatchEqParams) {
        let clean = MatchEqParams {
            gains_db: std::array::from_fn(|i| clamp_or(p.gains_db[i], -MATCH_MAX_DB, MATCH_MAX_DB, 0.0)),
            amount: clamp_or(p.amount, 0.0, 100.0, 100.0),
        };
        if clean == self.params {
            return;
        }
        self.params = clean;
        self.retarget();
    }

    fn params(&self) -> MatchEqParams {
        self.params
    }

    fn reset(&mut self) {
        for m in 0..MATCH_BANDS {
            self.gains[m].snap();
            let v = self.gains[m].value();
            let c = if m < self.active && v != 0.0 {
                TptCoefs::from_biquad(self.coefs(m, v as f64))
            } else {
                TptCoefs::IDENTITY
            };
            self.filters[m].set(c);
            self.filters[m].reset();
            self.live[m] = m < self.active && v != 0.0;
        }
        self.pos = 0;
    }

    fn process(&mut self, buf: &mut [f32]) {
        let mut i = 0;
        while i < buf.len() {
            if self.pos == 0 {
                self.control();
            }
            let n = (CTRL - self.pos).min(buf.len() - i);
            let chunk = &mut buf[i..i + n];
            for m in 0..self.active {
                if self.live[m] {
                    let f = &mut self.filters[m];
                    for x in chunk.iter_mut() {
                        *x = f.tick(*x);
                    }
                }
            }
            self.pos = (self.pos + n) % CTRL;
            i += n;
        }
        for f in self.filters.iter_mut().take(self.active) {
            f.flush();
        }
    }
}
