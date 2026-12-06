use std::f64::consts::PI;

const LN10_OVER_20: f32 = 0.115_129_255;

#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    (db * LN10_OVER_20).exp()
}

#[inline]
pub fn lin_to_db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

#[inline]
pub fn power_to_db(p: f32) -> f32 {
    10.0 * p.max(1e-24).log10()
}

pub fn one_pole_coef(ms: f32, rate: f32) -> f32 {
    if ms <= 0.0 || rate <= 0.0 {
        1.0
    } else {
        1.0 - (-1000.0 / (ms * rate)).exp()
    }
}

/// `v` clamped to `lo..=hi`, or `default` when `v` is NaN or infinite
/// (`f32::clamp` passes NaN through, and one NaN poisons a filter for good).
#[inline]
pub fn clamp_or(v: f32, lo: f32, hi: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    }
}

#[inline]
pub fn flush(x: f32) -> f32 {
    if x.abs() < 1e-15 {
        0.0
    } else {
        x
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    cur: f32,
    target: f32,
    coef: f32,
}

impl Smoother {
    pub fn new(value: f32) -> Self {
        Self { cur: value, target: value, coef: 1.0 }
    }

    pub fn set_time(&mut self, ms: f32, rate: f32) {
        self.coef = one_pole_coef(ms, rate);
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self) {
        self.cur = self.target;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.cur != self.target {
            let d = self.target - self.cur;
            if d.abs() <= 1e-5 * (1.0 + self.target.abs()) {
                self.cur = self.target;
            } else {
                self.cur += d * self.coef;
            }
        }
        self.cur
    }

    pub fn value(&self) -> f32 {
        self.cur
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_settled(&self) -> bool {
        self.cur == self.target
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Coefs {
    pub const IDENTITY: Coefs = Coefs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        let inv = 1.0 / a0;
        Coefs {
            b0: (b0 * inv) as f32,
            b1: (b1 * inv) as f32,
            b2: (b2 * inv) as f32,
            a1: (a1 * inv) as f32,
            a2: (a2 * inv) as f32,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Angle {
    pub cos: f64,
    pub sin: f64,
}

impl Angle {
    pub fn new(sample_rate: f32, freq: f32) -> Self {
        let sr = sample_rate as f64;
        let f = (freq as f64).clamp(1.0, sr * 0.49);
        let w = 2.0 * PI * f / sr;
        Angle { cos: w.cos(), sin: w.sin() }
    }

    pub fn alpha(&self, q: f32) -> f64 {
        self.sin / (2.0 * (q as f64).max(0.05))
    }
}

pub fn lowpass(a: Angle, q: f32) -> Coefs {
    let al = a.alpha(q);
    let c = a.cos;
    Coefs::normalized((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
}

pub fn highpass(a: Angle, q: f32) -> Coefs {
    let al = a.alpha(q);
    let c = a.cos;
    Coefs::normalized((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
}

pub fn bandpass(a: Angle, q: f32) -> Coefs {
    let al = a.alpha(q);
    Coefs::normalized(al, 0.0, -al, 1.0 + al, -2.0 * a.cos, 1.0 - al)
}

/// Second-order allpass; with Q = 1/√2 it equals the sum of a Linkwitz-Riley 4 low/high pair at the same frequency.
pub fn allpass(a: Angle, q: f32) -> Coefs {
    let al = a.alpha(q);
    let c = a.cos;
    Coefs::normalized(1.0 - al, -2.0 * c, 1.0 + al, 1.0 + al, -2.0 * c, 1.0 - al)
}

pub fn highpass1(sample_rate: f32, freq: f32) -> Coefs {
    let sr = sample_rate as f64;
    let f = (freq as f64).clamp(1.0, sr * 0.49);
    let k = (PI * f / sr).tan();
    let b0 = 1.0 / (1.0 + k);
    Coefs {
        b0: b0 as f32,
        b1: -b0 as f32,
        b2: 0.0,
        a1: ((k - 1.0) / (k + 1.0)) as f32,
        a2: 0.0,
    }
}

/// Bell filter (gain `amp`² at the centre). Above ~1 kHz it is matched to the analog bell
/// (M. Vicanek, «Matched Second Order Digital Filters», 2016): poles by impulse invariance,
/// zeros fitted for unity gain at DC and an exact, flat-topped peak at the centre. The
/// bilinear (RBJ) bell squeezes towards Nyquist, so a presence or air bell at 8–12 kHz came
/// out narrower than set and fell off early; the matched one keeps the analog width.
/// Lower down both are the same within 0.01 dB, and the bilinear one is better conditioned.
pub fn peaking_amp(cos: f64, alpha: f64, amp: f64) -> Coefs {
    let w0 = cos.clamp(-1.0, 1.0).acos();
    if w0 >= MATCHED_MIN_W0 {
        let q = w0.sin() / (2.0 * alpha);
        if let Some(c) = peaking_matched(w0, q, amp) {
            return c;
        }
    }
    peaking_bilinear(cos, alpha, amp)
}

/// Below this angular frequency (≈1.1 kHz at 48 kHz) the bilinear bell is already analog-exact.
const MATCHED_MIN_W0: f64 = 0.15;

/// Matched bell for the RBJ prototype H(s) = (s² + s·A/Q + 1) / (s² + s/(A·Q) + 1), A = `amp`.
/// `None` when the fit has no real solution (then the caller falls back to the bilinear bell).
pub fn peaking_matched(w0: f64, q: f64, amp: f64) -> Option<Coefs> {
    if !(w0 > 0.0 && w0 < PI && q > 0.0 && amp > 0.0 && w0.is_finite() && q.is_finite() && amp.is_finite()) {
        return None;
    }
    let g2 = amp.powi(4);
    let zeta = 1.0 / (2.0 * q * amp);
    let e = (-zeta * w0).exp();
    let a1 = if zeta <= 1.0 {
        -2.0 * e * ((1.0 - zeta * zeta).sqrt() * w0).cos()
    } else {
        -2.0 * e * ((zeta * zeta - 1.0).sqrt() * w0).cosh()
    };
    let a2 = e * e;
    // |A(e^jw)|² = A0·φ0 + A1·φ1 + A2·φ2 with φ1 = sin²(w/2), φ0 = 1 − φ1, φ2 = 4·φ0·φ1.
    let (ca0, ca1, ca2) = ((1.0 + a1 + a2).powi(2), (1.0 - a1 + a2).powi(2), -4.0 * a2);
    let phi1 = (w0 / 2.0).sin().powi(2);
    let phi0 = 1.0 - phi1;
    let phi2 = 4.0 * phi0 * phi1;
    let r1 = (ca0 * phi0 + ca1 * phi1 + ca2 * phi2) * g2;
    let r2 = (-ca0 + ca1 + 4.0 * (phi0 - phi1) * ca2) * g2;
    let cb0 = ca0;
    let cb2 = (r1 - r2 * phi1 - cb0) / (4.0 * phi1 * phi1);
    let cb1 = r2 + cb0 + 4.0 * (phi1 - phi0) * cb2;
    if !(cb1 >= 0.0) {
        return None;
    }
    let w = 0.5 * (cb0.sqrt() + cb1.sqrt());
    let disc = w * w + cb2;
    if !(disc >= 0.0) {
        return None;
    }
    let b0 = 0.5 * (w + disc.sqrt());
    if !(b0 > 0.0) {
        return None;
    }
    let b1 = 0.5 * (cb0.sqrt() - cb1.sqrt());
    let b2 = -cb2 / (4.0 * b0);
    let c = Coefs::normalized(b0, b1, b2, 1.0, a1, a2);
    [c.b0, c.b1, c.b2, c.a1, c.a2].iter().all(|v| v.is_finite()).then_some(c)
}

/// The bilinear-transform (RBJ cookbook) bell.
pub fn peaking_bilinear(cos: f64, alpha: f64, amp: f64) -> Coefs {
    Coefs::normalized(
        1.0 + alpha * amp,
        -2.0 * cos,
        1.0 - alpha * amp,
        1.0 + alpha / amp,
        -2.0 * cos,
        1.0 - alpha / amp,
    )
}

pub fn low_shelf_amp(cos: f64, alpha: f64, amp: f64) -> Coefs {
    let a = amp;
    let s = 2.0 * a.sqrt() * alpha;
    Coefs::normalized(
        a * ((a + 1.0) - (a - 1.0) * cos + s),
        2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
        a * ((a + 1.0) - (a - 1.0) * cos - s),
        (a + 1.0) + (a - 1.0) * cos + s,
        -2.0 * ((a - 1.0) + (a + 1.0) * cos),
        (a + 1.0) + (a - 1.0) * cos - s,
    )
}

pub fn high_shelf_amp(cos: f64, alpha: f64, amp: f64) -> Coefs {
    let a = amp;
    let s = 2.0 * a.sqrt() * alpha;
    Coefs::normalized(
        a * ((a + 1.0) + (a - 1.0) * cos + s),
        -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
        a * ((a + 1.0) + (a - 1.0) * cos - s),
        (a + 1.0) - (a - 1.0) * cos + s,
        2.0 * ((a - 1.0) - (a + 1.0) * cos),
        (a + 1.0) - (a - 1.0) * cos - s,
    )
}

#[inline]
pub fn db_to_amp40(db: f32) -> f64 {
    10f64.powf(db as f64 / 40.0)
}

#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    c: Coefs,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::new(Coefs::IDENTITY)
    }
}

impl Biquad {
    pub fn new(c: Coefs) -> Self {
        Self { c, z1: 0.0, z2: 0.0 }
    }

    pub fn set(&mut self, c: Coefs) {
        self.c = c;
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let c = self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }

    pub fn flush(&mut self) {
        self.z1 = flush(self.z1);
        self.z2 = flush(self.z2);
    }
}
