//! Trapezoidal (TPT) state-variable filter after A. Simper, «Linear Trapezoidal Integrated
//! SVF» (Cytomic, 2013). The state lives in the two integrators, so the coefficients can
//! jump every few samples (a dynamic EQ moving its gain or frequency) without the zipper
//! noise and transients a direct-form biquad produces when its poles move under its state.

use std::f64::consts::PI;

use crate::util::Coefs;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvfCoefs {
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

impl SvfCoefs {
    /// Passes the input through unchanged (the integrators stay at zero).
    pub const IDENTITY: SvfCoefs = SvfCoefs { a1: 1.0, a2: 0.0, a3: 0.0, m0: 1.0, m1: 0.0, m2: 0.0 };

    /// `g` = tan(π·f/fs), `k` = 1/Q; output = m0·input + m1·band + m2·low.
    pub fn from_gk(g: f64, k: f64, m0: f64, m1: f64, m2: f64) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        SvfCoefs { a1: a1 as f32, a2: a2 as f32, a3: a3 as f32, m0: m0 as f32, m1: m1 as f32, m2: m2 as f32 }
    }

    fn gk(sample_rate: f32, freq: f32, q: f32) -> (f64, f64) {
        let sr = sample_rate as f64;
        let f = (freq as f64).clamp(1.0, sr * 0.49);
        ((PI * f / sr).tan(), 1.0 / (q as f64).max(0.05))
    }

    pub fn lowpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let (g, k) = Self::gk(sample_rate, freq, q);
        Self::from_gk(g, k, 0.0, 0.0, 1.0)
    }

    /// Band-pass with 0 dB at the centre (same response as the RBJ constant-peak band-pass).
    pub fn bandpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let (g, k) = Self::gk(sample_rate, freq, q);
        Self::from_gk(g, k, 0.0, k, 0.0)
    }

    pub fn highpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let (g, k) = Self::gk(sample_rate, freq, q);
        Self::from_gk(g, k, 1.0, -k, -1.0)
    }

    /// Bilinear bell, `gain_db` at the centre, same response as the RBJ peaking filter.
    pub fn bell(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (g, k0) = Self::gk(sample_rate, freq, q);
        let k = k0 / a;
        Self::from_gk(g, k, 1.0, k * (a * a - 1.0), 0.0)
    }

    /// The SVF with exactly the transfer function of a stable biquad, so any design
    /// (matched bells and shelves included) can run in the modulation-safe topology.
    /// `None` for an unstable or degenerate denominator.
    pub fn from_biquad(c: &Coefs) -> Option<Self> {
        let (a1, a2) = (c.a1 as f64, c.a2 as f64);
        let (b0, b1, b2) = (c.b0 as f64, c.b1 as f64, c.b2 as f64);
        let lo = 1.0 + a1 + a2; // A(z = 1)
        let hi = 1.0 - a1 + a2; // A(z = -1)
        if !(lo > 0.0 && hi > 0.0 && a2 < 1.0) {
            return None;
        }
        // The SVF denominator over d0 = 1 + g·k + g² is 1 + a1·z⁻¹ + a2·z⁻², which gives:
        let g = (lo / hi).sqrt();
        let d0 = 4.0 / hi;
        let k = (1.0 - a2) * d0 / (2.0 * g);
        // Numerator: m0·D + m1·g·(1 − z⁻²) + m2·g²·(1 + z⁻¹)², matched at z = −1, z = 1 and odd part.
        let (n0, n1, n2) = (b0 * d0, b1 * d0, b2 * d0);
        let m0 = (n0 - n1 + n2) / 4.0;
        let m2 = (n0 + n1 + n2) / (4.0 * g * g) - m0;
        let m1 = (n0 - n2) / (2.0 * g) - k * m0;
        let s = Self::from_gk(g, k, m0, m1, m2);
        [s.a1, s.a2, s.a3, s.m0, s.m1, s.m2].iter().all(|v| v.is_finite()).then_some(s)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Svf {
    c: SvfCoefs,
    ic1: f32,
    ic2: f32,
}

impl Default for Svf {
    fn default() -> Self {
        Self::new(SvfCoefs::IDENTITY)
    }
}

impl Svf {
    pub fn new(c: SvfCoefs) -> Self {
        Self { c, ic1: 0.0, ic2: 0.0 }
    }

    pub fn set(&mut self, c: SvfCoefs) {
        self.c = c;
    }

    pub fn coefs(&self) -> SvfCoefs {
        self.c
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, v0: f32) -> f32 {
        let c = self.c;
        let v3 = v0 - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        c.m0 * v0 + c.m1 * v1 + c.m2 * v2
    }

    /// Clears denormals, and the state as a whole if a NaN or infinity got in.
    pub fn flush(&mut self) {
        if !(self.ic1.is_finite() && self.ic2.is_finite()) {
            self.reset();
        }
        if self.ic1.abs() < 1e-15 {
            self.ic1 = 0.0;
        }
        if self.ic2.abs() < 1e-15 {
            self.ic2 = 0.0;
        }
    }
}
