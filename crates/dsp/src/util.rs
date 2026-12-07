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
}

/// Biquad coefficients in f64. Low filters need them: at 20 Hz a1 ≈ −1.997 and a2 ≈ 0.997,
/// and rounding those to f32 already moves the poles audibly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs64 {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Coefs64 {
    pub const IDENTITY: Coefs64 = Coefs64 { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        let inv = 1.0 / a0;
        Coefs64 { b0: b0 * inv, b1: b1 * inv, b2: b2 * inv, a1: a1 * inv, a2: a2 * inv }
    }
}

impl From<Coefs64> for Coefs {
    fn from(c: Coefs64) -> Self {
        Coefs { b0: c.b0 as f32, b1: c.b1 as f32, b2: c.b2 as f32, a1: c.a1 as f32, a2: c.a2 as f32 }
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

pub fn lowpass_64(a: Angle, q: f32) -> Coefs64 {
    let al = a.alpha(q);
    let c = a.cos;
    Coefs64::normalized((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
}

pub fn highpass_64(a: Angle, q: f32) -> Coefs64 {
    let al = a.alpha(q);
    let c = a.cos;
    Coefs64::normalized((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
}

pub fn bandpass_64(a: Angle, q: f32) -> Coefs64 {
    let al = a.alpha(q);
    Coefs64::normalized(al, 0.0, -al, 1.0 + al, -2.0 * a.cos, 1.0 - al)
}

/// Second-order allpass; with Q = 1/√2 it equals the sum of a Linkwitz-Riley 4 low/high pair at the same frequency.
pub fn allpass_64(a: Angle, q: f32) -> Coefs64 {
    let al = a.alpha(q);
    let c = a.cos;
    Coefs64::normalized(1.0 - al, -2.0 * c, 1.0 + al, 1.0 + al, -2.0 * c, 1.0 - al)
}

pub fn highpass1_64(sample_rate: f32, freq: f32) -> Coefs64 {
    let sr = sample_rate as f64;
    let f = (freq as f64).clamp(1.0, sr * 0.49);
    let k = (PI * f / sr).tan();
    let b0 = 1.0 / (1.0 + k);
    Coefs64 { b0, b1: -b0, b2: 0.0, a1: (k - 1.0) / (k + 1.0), a2: 0.0 }
}

/// Bell filter (gain `amp`² at the centre). Above ~1 kHz it is matched to the analog bell
/// (M. Vicanek, «Matched Second Order Digital Filters», 2016): poles by impulse invariance,
/// zeros fitted for unity gain at DC and an exact, flat-topped peak at the centre. The
/// bilinear (RBJ) bell squeezes towards Nyquist, so a presence or air bell at 8–12 kHz came
/// out narrower than set and fell off early; the matched one keeps the analog width.
/// Lower down both are the same within 0.01 dB, and the bilinear one is better conditioned.
pub fn peaking_amp_64(cos: f64, alpha: f64, amp: f64) -> Coefs64 {
    let w0 = cos.clamp(-1.0, 1.0).acos();
    if w0 >= MATCHED_MIN_W0 {
        let q = w0.sin() / (2.0 * alpha);
        if let Some(c) = peaking_matched_64(w0, q, amp) {
            return c;
        }
    }
    peaking_bilinear_64(cos, alpha, amp)
}

/// Below this angular frequency (≈1.1 kHz at 48 kHz) the bilinear bell is already analog-exact.
const MATCHED_MIN_W0: f64 = 0.15;

/// Matched bell for the RBJ prototype H(s) = (s² + s·A/Q + 1) / (s² + s/(A·Q) + 1), A = `amp`.
/// `None` when the fit has no real solution (then the caller falls back to the bilinear bell).
pub fn peaking_matched_64(w0: f64, q: f64, amp: f64) -> Option<Coefs64> {
    if !(w0 > 0.0 && w0 < PI && q > 0.0 && amp > 0.0 && w0.is_finite() && q.is_finite() && amp.is_finite()) {
        return None;
    }
    let g2 = amp.powi(4);
    let (a1, a2) = impulse_invariant_poles(w0, 1.0 / (2.0 * q * amp));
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
    zeros_from_squared(cb0, cb1, cb2, a1, a2)
}

/// The bilinear-transform (RBJ cookbook) bell.
pub fn peaking_bilinear_64(cos: f64, alpha: f64, amp: f64) -> Coefs64 {
    Coefs64::normalized(
        1.0 + alpha * amp,
        -2.0 * cos,
        1.0 - alpha * amp,
        1.0 + alpha / amp,
        -2.0 * cos,
        1.0 - alpha / amp,
    )
}

/// Low shelf (gain `amp`² below the corner). Matched to the analog shelf where that is
/// better (see `shelf_matched`), otherwise the bilinear (RBJ) one.
pub fn low_shelf_amp_64(cos: f64, alpha: f64, amp: f64) -> Coefs64 {
    shelf(false, cos, alpha, amp).unwrap_or_else(|| low_shelf_bilinear_64(cos, alpha, amp))
}

/// High shelf (gain `amp`² above the corner), matched like `low_shelf_amp`.
pub fn high_shelf_amp_64(cos: f64, alpha: f64, amp: f64) -> Coefs64 {
    shelf(true, cos, alpha, amp).unwrap_or_else(|| high_shelf_bilinear_64(cos, alpha, amp))
}

fn shelf(high: bool, cos: f64, alpha: f64, amp: f64) -> Option<Coefs64> {
    let w0 = cos.clamp(-1.0, 1.0).acos();
    if w0 < MATCHED_MIN_W0 || !(alpha > 0.0) {
        return None;
    }
    shelf_matched_64(high, w0, w0.sin() / (2.0 * alpha), amp)
}

/// Above this Q the shelf overshoots so sharply that three matched points miss the bump;
/// past this pole angle impulse invariance folds the pole back from beyond Nyquist.
/// In both cases the bilinear shelf is the closer one.
const SHELF_MATCHED_MAX_Q: f64 = 2.0;
const SHELF_MATCHED_MAX_POLE: f64 = 2.6;

/// Matched shelf for the RBJ prototypes
/// high: H(s) = A·(A·s² + s·√A/Q + 1) / (s² + s·√A/Q + A), low: the mirror image, A = `amp`.
/// Poles by impulse invariance (M. Vicanek, «Matched Second Order Digital Filters», 2016);
/// zeros fitted to the analog magnitude at DC, at Nyquist and at the analog zero frequency.
/// The bilinear shelf squeezes towards Nyquist, so a 10 kHz air shelf rose later and steeper
/// than set; the matched one keeps the analog slope. `None` where the bilinear one is better.
pub fn shelf_matched_64(high: bool, w0: f64, q: f64, amp: f64) -> Option<Coefs64> {
    if !(w0 > 0.0 && w0 < PI && q > 0.0 && amp > 0.0 && w0.is_finite() && q.is_finite() && amp.is_finite()) {
        return None;
    }
    let s = amp.sqrt();
    let (wp, wz) = if high { (w0 * s, w0 / s) } else { (w0 / s, w0 * s) };
    if q > SHELF_MATCHED_MAX_Q || wp > SHELF_MATCHED_MAX_POLE {
        return None;
    }
    let analog = |w: f64| {
        let x2 = (w / w0).powi(2);
        let k = amp * x2 / (q * q);
        let (num, den) = ((1.0 - amp * x2).powi(2) + k, (amp - x2).powi(2) + k);
        amp * amp * if high { num / den } else { den / num }
    };
    let (a1, a2) = impulse_invariant_poles(wp, 1.0 / (2.0 * q));
    let ca = [(1.0 + a1 + a2).powi(2), (1.0 - a1 + a2).powi(2), -4.0 * a2];
    let cb0 = analog(0.0) * ca[0];
    let cb1 = analog(PI) * ca[1];
    let wm = wz.min(SHELF_MATCHED_MAX_POLE);
    let p1 = (wm / 2.0).sin().powi(2);
    let p0 = 1.0 - p1;
    let p2 = 4.0 * p0 * p1;
    let cb2 = (analog(wm) * (ca[0] * p0 + ca[1] * p1 + ca[2] * p2) - cb0 * p0 - cb1 * p1) / p2;
    zeros_from_squared(cb0, cb1, cb2, a1, a2)
}

/// Denominator 1 + a1·z⁻¹ + a2·z⁻² for an analog pole pair at `wp` rad/sample with damping `zeta`.
fn impulse_invariant_poles(wp: f64, zeta: f64) -> (f64, f64) {
    let e = (-zeta * wp).exp();
    let a1 = if zeta <= 1.0 {
        -2.0 * e * ((1.0 - zeta * zeta).sqrt() * wp).cos()
    } else {
        -2.0 * e * ((zeta * zeta - 1.0).sqrt() * wp).cosh()
    };
    (a1, e * e)
}

/// Numerator from |B(e^jw)|² = B0·φ0 + B1·φ1 + B2·φ2 (φ1 = sin²(w/2), φ0 = 1 − φ1, φ2 = 4·φ0·φ1).
fn zeros_from_squared(cb0: f64, cb1: f64, cb2: f64, a1: f64, a2: f64) -> Option<Coefs64> {
    if !(cb0 >= 0.0 && cb1 >= 0.0) {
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
    let c = Coefs64::normalized(b0, 0.5 * (cb0.sqrt() - cb1.sqrt()), -cb2 / (4.0 * b0), 1.0, a1, a2);
    [c.b0, c.b1, c.b2, c.a1, c.a2].iter().all(|v| v.is_finite()).then_some(c)
}

/// The bilinear-transform (RBJ cookbook) low shelf.
pub fn low_shelf_bilinear_64(cos: f64, alpha: f64, amp: f64) -> Coefs64 {
    let a = amp;
    let s = 2.0 * a.sqrt() * alpha;
    Coefs64::normalized(
        a * ((a + 1.0) - (a - 1.0) * cos + s),
        2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
        a * ((a + 1.0) - (a - 1.0) * cos - s),
        (a + 1.0) + (a - 1.0) * cos + s,
        -2.0 * ((a - 1.0) + (a + 1.0) * cos),
        (a + 1.0) + (a - 1.0) * cos - s,
    )
}

/// The bilinear-transform (RBJ cookbook) high shelf.
pub fn high_shelf_bilinear_64(cos: f64, alpha: f64, amp: f64) -> Coefs64 {
    let a = amp;
    let s = 2.0 * a.sqrt() * alpha;
    Coefs64::normalized(
        a * ((a + 1.0) + (a - 1.0) * cos + s),
        -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
        a * ((a + 1.0) + (a - 1.0) * cos - s),
        (a + 1.0) - (a - 1.0) * cos + s,
        2.0 * ((a - 1.0) - (a + 1.0) * cos),
        (a + 1.0) - (a - 1.0) * cos - s,
    )
}


// f32 coefficients for the plain `Biquad`; the designs above work in f64.

pub fn lowpass(a: Angle, q: f32) -> Coefs {
    lowpass_64(a, q).into()
}

pub fn highpass(a: Angle, q: f32) -> Coefs {
    highpass_64(a, q).into()
}

pub fn bandpass(a: Angle, q: f32) -> Coefs {
    bandpass_64(a, q).into()
}

pub fn allpass(a: Angle, q: f32) -> Coefs {
    allpass_64(a, q).into()
}

pub fn highpass1(sample_rate: f32, freq: f32) -> Coefs {
    highpass1_64(sample_rate, freq).into()
}

pub fn peaking_amp(cos: f64, alpha: f64, amp: f64) -> Coefs {
    peaking_amp_64(cos, alpha, amp).into()
}

pub fn peaking_matched(w0: f64, q: f64, amp: f64) -> Option<Coefs> {
    peaking_matched_64(w0, q, amp).map(Into::into)
}

pub fn peaking_bilinear(cos: f64, alpha: f64, amp: f64) -> Coefs {
    peaking_bilinear_64(cos, alpha, amp).into()
}

pub fn low_shelf_amp(cos: f64, alpha: f64, amp: f64) -> Coefs {
    low_shelf_amp_64(cos, alpha, amp).into()
}

pub fn high_shelf_amp(cos: f64, alpha: f64, amp: f64) -> Coefs {
    high_shelf_amp_64(cos, alpha, amp).into()
}

pub fn shelf_matched(high: bool, w0: f64, q: f64, amp: f64) -> Option<Coefs> {
    shelf_matched_64(high, w0, q, amp).map(Into::into)
}

pub fn low_shelf_bilinear(cos: f64, alpha: f64, amp: f64) -> Coefs {
    low_shelf_bilinear_64(cos, alpha, amp).into()
}

pub fn high_shelf_bilinear(cos: f64, alpha: f64, amp: f64) -> Coefs {
    high_shelf_bilinear_64(cos, alpha, amp).into()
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

/// Any stable biquad as a trapezoidal (TPT) state-variable filter, in f64.
///
/// The state of a TPT SVF is the charge of two integrators, so it stays meaningful while the
/// coefficients move: a swept EQ band does not click or zipper the way a direct-form biquad
/// does, whose state only makes sense for the coefficients that produced it. Low filters also
/// keep their precision (the integrators do not sum nearly equal terms the way a1·y and a2·y do).
/// Coefficients: a1..a3 are the SVF gains, c0..c2 mix input, band and low outputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TptCoefs([f64; 6]);

impl TptCoefs {
    pub const IDENTITY: TptCoefs = TptCoefs([0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// Exact conversion of a biquad H(z) = B(z)/A(z). With g = tan(w/2) and k = 1/Q for the
    /// equivalent analog poles, the high/band/low outputs have numerators (1−z⁻¹)²,
    /// g(1−z⁻²) and g²(1+z⁻¹)², which span every second-order numerator.
    pub fn from_biquad(c: Coefs64) -> Self {
        let lo = 1.0 + c.a1 + c.a2;
        let hi = 1.0 - c.a1 + c.a2;
        if !(lo > 0.0 && hi > 0.0 && lo.is_finite() && hi.is_finite()) {
            return Self::IDENTITY;
        }
        let g = (lo / hi).sqrt();
        let k = 2.0 * (1.0 - c.a2) / (hi * g);
        let m0 = (c.b0 - c.b1 + c.b2) / hi;
        let m1 = 2.0 * (c.b0 - c.b2) / (g * hi);
        let m2 = (c.b0 + c.b1 + c.b2) / lo;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let v = [a1, a2, g * a2, m0, m1 - m0 * k, m2 - m0];
        if v.iter().all(|x| x.is_finite()) {
            TptCoefs(v)
        } else {
            Self::IDENTITY
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TptBiquad {
    c: [f64; 6],
    target: [f64; 6],
    step: [f64; 6],
    left: u32,
    s1: f64,
    s2: f64,
}

impl Default for TptBiquad {
    fn default() -> Self {
        Self::new(TptCoefs::IDENTITY)
    }
}

impl TptBiquad {
    pub fn new(c: TptCoefs) -> Self {
        Self { c: c.0, target: c.0, step: [0.0; 6], left: 0, s1: 0.0, s2: 0.0 }
    }

    /// Jumps to new coefficients (for a reset or a fresh filter).
    pub fn set(&mut self, c: TptCoefs) {
        self.c = c.0;
        self.target = c.0;
        self.left = 0;
    }

    /// Moves to new coefficients linearly over `samples`, so a control-rate update has no steps.
    pub fn glide(&mut self, c: TptCoefs, samples: usize) {
        if samples <= 1 {
            self.set(c);
            return;
        }
        self.target = c.0;
        let inv = 1.0 / samples as f64;
        for i in 0..6 {
            self.step[i] = (self.target[i] - self.c[i]) * inv;
        }
        self.left = samples as u32;
    }

    pub fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            if self.left == 0 {
                self.c = self.target;
            } else {
                for i in 0..6 {
                    self.c[i] += self.step[i];
                }
            }
        }
        let [a1, a2, a3, c0, c1, c2] = self.c;
        let x = x as f64;
        let v3 = x - self.s2;
        let v1 = a1 * self.s1 + a2 * v3;
        let v2 = self.s2 + a2 * self.s1 + a3 * v3;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 = 2.0 * v2 - self.s2;
        (c0 * x + c1 * v1 + c2 * v2) as f32
    }

    pub fn flush(&mut self) {
        if self.s1.abs() < 1e-20 {
            self.s1 = 0.0;
        }
        if self.s2.abs() < 1e-20 {
            self.s2 = 0.0;
        }
    }
}
