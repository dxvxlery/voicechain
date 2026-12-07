//! Runs a nonlinear module at 2× or 4× the sample rate.
//!
//! A saturator makes harmonics far above the input; those above Nyquist fold back as
//! inharmonic tones (a 9 kHz «с» driven hard comes back with whistles at 3 and 15 kHz).
//! Running the curve at a higher rate leaves room for those harmonics, and the
//! half-band filters remove them before the rate comes back down.
//!
//! The filters are polyphase IIR half-bands (two chains of first-order allpasses,
//! elliptic coefficients after L. de Soras' «hiir»): minimum-phase, flat to well under
//! 0.001 dB up to 20 kHz, and ≈3 samples of group delay at 48 kHz for the whole round
//! trip. That is no reportable latency, so `latency_samples` stays zero. Dry/wet mixing
//! happens inside the oversampled module, so dry and wet go through the same filters
//! and never comb against each other.

use crate::util::flush;
use crate::Module;

/// 48 → 96 kHz: passes 0–20 kHz, stops from 29.8 kHz at −85 dB.
const STAGE1: [f32; 6] = [
    0.054_217_525, 0.196_797_97, 0.383_087_33, 0.573_136_4, 0.748_720_94, 0.914_293_7,
];
/// 96 → 192 kHz: the signal is already band-limited to ~30 kHz, so a wider transition
/// (−85 dB from 66 kHz) is enough.
const STAGE2: [f32; 5] = [0.056_107_493, 0.205_599_39, 0.407_654_7, 0.629_568_5, 0.866_865_9];

/// Base-rate samples per inner `process` call.
const BLOCK: usize = 64;
const MAX_FACTOR: usize = 4;

#[derive(Clone, Copy)]
struct Halfband<const N: usize> {
    c: [f32; N],
    x: [f32; N],
    y: [f32; N],
}

impl<const N: usize> Halfband<N> {
    fn new(c: [f32; N]) -> Self {
        Self { c, x: [0.0; N], y: [0.0; N] }
    }

    fn reset(&mut self) {
        self.x = [0.0; N];
        self.y = [0.0; N];
    }

    fn flush(&mut self) {
        for v in self.x.iter_mut().chain(self.y.iter_mut()) {
            *v = flush(*v);
        }
    }

    /// Even coefficients form the first allpass chain, odd ones the second.
    #[inline]
    fn chains(&mut self, mut a: f32, mut b: f32) -> (f32, f32) {
        for i in 0..N {
            let s = if i % 2 == 0 { &mut a } else { &mut b };
            let t = (*s - self.y[i]) * self.c[i] + self.x[i];
            self.x[i] = *s;
            self.y[i] = t;
            *s = t;
        }
        (a, b)
    }

    /// One input sample → two output samples at twice the rate.
    #[inline]
    fn up(&mut self, s: f32) -> [f32; 2] {
        let (a, b) = self.chains(s, s);
        [a, b]
    }

    /// Two input samples → one output sample at half the rate.
    #[inline]
    fn down(&mut self, s: [f32; 2]) -> f32 {
        let (a, b) = self.chains(s[1], s[0]);
        0.5 * (a + b)
    }
}

pub struct Oversampled<M> {
    inner: M,
    factor: usize,
    up1: Halfband<6>,
    down1: Halfband<6>,
    up2: Halfband<5>,
    down2: Halfband<5>,
    buf: [f32; BLOCK * MAX_FACTOR],
}

impl<M: Module> Oversampled<M> {
    /// `inner` is built for `sample_rate`; it is switched to the oversampled rate here.
    /// `factor` is 2 or 4.
    pub fn new(inner: M, sample_rate: f32, factor: usize) -> Self {
        assert!(factor == 2 || factor == 4, "oversampling factor must be 2 or 4");
        let mut o = Self {
            inner,
            factor,
            up1: Halfband::new(STAGE1),
            down1: Halfband::new(STAGE1),
            up2: Halfband::new(STAGE2),
            down2: Halfband::new(STAGE2),
            buf: [0.0; BLOCK * MAX_FACTOR],
        };
        o.set_sample_rate(sample_rate);
        o
    }

    pub fn inner(&self) -> &M {
        &self.inner
    }

    fn reset_filters(&mut self) {
        self.up1.reset();
        self.down1.reset();
        self.up2.reset();
        self.down2.reset();
    }
}

impl<M: Module> Module for Oversampled<M> {
    type Params = M::Params;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.inner.set_sample_rate(sample_rate * self.factor as f32);
        self.reset_filters();
    }

    fn set_params(&mut self, params: &M::Params) {
        self.inner.set_params(params);
    }

    fn params(&self) -> M::Params {
        self.inner.params()
    }

    fn reset(&mut self) {
        self.inner.reset();
        self.reset_filters();
    }

    fn process(&mut self, buf: &mut [f32]) {
        let f = self.factor;
        for chunk in buf.chunks_mut(BLOCK) {
            let os = &mut self.buf[..chunk.len() * f];
            for (i, &s) in chunk.iter().enumerate() {
                let two = self.up1.up(s);
                if f == 2 {
                    os[2 * i..2 * i + 2].copy_from_slice(&two);
                } else {
                    os[4 * i..4 * i + 2].copy_from_slice(&self.up2.up(two[0]));
                    os[4 * i + 2..4 * i + 4].copy_from_slice(&self.up2.up(two[1]));
                }
            }
            self.inner.process(os);
            for (i, out) in chunk.iter_mut().enumerate() {
                let two = if f == 2 {
                    [os[2 * i], os[2 * i + 1]]
                } else {
                    [self.down2.down([os[4 * i], os[4 * i + 1]]), self.down2.down([os[4 * i + 2], os[4 * i + 3]])]
                };
                *out = self.down1.down(two);
            }
        }
        self.up1.flush();
        self.down1.flush();
        self.up2.flush();
        self.down2.flush();
    }

    fn latency_samples(&self) -> usize {
        self.inner.latency_samples() / self.factor
    }

    fn gain_reduction_db(&self) -> f32 {
        self.inner.gain_reduction_db()
    }
}

/// A public module that is `$core` run through `Oversampled`.
macro_rules! oversampled_module {
    ($(#[$meta:meta])* $name:ident($core:ty, $params:ty, factor $factor:expr)) => {
        $(#[$meta])*
        pub struct $name(crate::oversample::Oversampled<$core>);

        impl $name {
            pub fn new(sample_rate: f32) -> Self {
                Self::with_oversampling(sample_rate, $factor)
            }

            /// The same module at another oversampling factor (2 or 4), for measurements.
            #[doc(hidden)]
            pub fn with_oversampling(sample_rate: f32, factor: usize) -> Self {
                Self(crate::oversample::Oversampled::new(<$core>::new(sample_rate), sample_rate, factor))
            }
        }

        impl crate::Module for $name {
            type Params = $params;

            fn set_sample_rate(&mut self, sample_rate: f32) {
                crate::Module::set_sample_rate(&mut self.0, sample_rate)
            }
            fn set_params(&mut self, params: &$params) {
                crate::Module::set_params(&mut self.0, params)
            }
            fn params(&self) -> $params {
                crate::Module::params(&self.0)
            }
            fn reset(&mut self) {
                crate::Module::reset(&mut self.0)
            }
            fn process(&mut self, buf: &mut [f32]) {
                crate::Module::process(&mut self.0, buf)
            }
            fn latency_samples(&self) -> usize {
                crate::Module::latency_samples(&self.0)
            }
            fn gain_reduction_db(&self) -> f32 {
                crate::Module::gain_reduction_db(&self.0)
            }
        }
    };
}
pub(crate) use oversampled_module;
