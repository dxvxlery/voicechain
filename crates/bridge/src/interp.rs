//! Windowed-sinc fractional-delay interpolator shared by the drift resamplers.
//!
//! A 4-point cubic loses up to 8 dB at 20 kHz, and the loss swings with the fractional phase:
//! with two clocks a few ppm apart the phase sweeps several times a second and the top end
//! flutters. This one is flat to 18 kHz at every phase (-0.13 dB at 20 kHz at 48 kHz) for
//! [`DELAY`] samples of latency.

/// Kernel length in input samples.
pub const TAPS: usize = 32;
/// Input samples between the newest one and the point read at `frac` 0.
pub const DELAY: usize = TAPS / 2;
const PHASES: usize = 256;
const BETA: f64 = 7.0;
/// Passband edge as a fraction of the lower of the two sample rates.
const CUTOFF: f64 = 0.47;

pub struct SincInterp {
    /// `PHASES + 1` kernels of `TAPS` coefficients; the last one equals the first shifted by a sample.
    table: Vec<f32>,
    /// Every sample is written twice, so `hist[pos..pos + TAPS]` is always oldest → newest.
    hist: [f32; 2 * TAPS],
    pos: usize,
}

impl SincInterp {
    /// `ratio` is input samples per output sample: above 1 the band is narrowed to the output's
    /// Nyquist so downsampling does not alias. Allocates: build it outside the audio thread.
    pub fn new(ratio: f64) -> Self {
        let fc = CUTOFF / ratio.max(1.0);
        let centre = (TAPS / 2 - 1) as f64;
        let half = TAPS as f64 / 2.0;
        let i0_beta = bessel_i0(BETA);
        let mut table = vec![0.0f32; (PHASES + 1) * TAPS];
        for (p, kernel) in table.chunks_exact_mut(TAPS).enumerate() {
            let t = p as f64 / PHASES as f64;
            let h: Vec<f64> = (0..TAPS)
                .map(|k| {
                    let x = k as f64 - centre - t;
                    let r = (1.0 - (x / half).powi(2)).max(0.0);
                    2.0 * fc * sinc(2.0 * fc * x) * bessel_i0(BETA * r.sqrt()) / i0_beta
                })
                .collect();
            // Unity gain at DC for every phase, so a steady level never ripples with the phase.
            let sum: f64 = h.iter().sum();
            for (c, v) in kernel.iter_mut().zip(h) {
                *c = (v / sum) as f32;
            }
        }
        Self { table, hist: [0.0; 2 * TAPS], pos: 0 }
    }

    pub fn clear(&mut self) {
        self.hist = [0.0; 2 * TAPS];
        self.pos = 0;
    }

    #[inline]
    pub fn push(&mut self, s: f32) {
        self.hist[self.pos] = s;
        self.hist[self.pos + TAPS] = s;
        self.pos = (self.pos + 1) % TAPS;
    }

    /// The signal `frac` (0..1) of a sample after the point [`DELAY`] samples before the newest.
    #[inline]
    pub fn sample(&self, frac: f64) -> f32 {
        let p = frac.clamp(0.0, 1.0) * PHASES as f64;
        let i = (p as usize).min(PHASES - 1);
        let w = (p - i as f64) as f32;
        let a = &self.table[i * TAPS..(i + 1) * TAPS];
        let b = &self.table[(i + 1) * TAPS..(i + 2) * TAPS];
        let h = &self.hist[self.pos..self.pos + TAPS];
        let mut acc = 0.0f32;
        for k in 0..TAPS {
            acc += (a[k] + (b[k] - a[k]) * w) * h[k];
        }
        acc
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// Modified Bessel function of the first kind, order 0 (series; converges fast for the BETA used).
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, q) = (1.0, 1.0, x * x / 4.0);
    for k in 1..50 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gain at `f` (fraction of the sample rate) for a fractional phase, from the kernel itself.
    fn gain(it: &SincInterp, f: f64, frac: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * f;
        let (mut re, mut im) = (0.0, 0.0);
        let mut probe = SincInterp { table: it.table.clone(), hist: [0.0; 2 * TAPS], pos: 0 };
        for k in 0..TAPS {
            probe.clear();
            for j in 0..TAPS {
                probe.push(if j == k { 1.0 } else { 0.0 });
            }
            let c = probe.sample(frac) as f64;
            let x = k as f64 - (TAPS / 2 - 1) as f64 - frac;
            re += c * (w * x).cos();
            im -= c * (w * x).sin();
        }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn flat_top_end_at_every_phase() {
        let it = SincInterp::new(1.0);
        for frac in [0.0, 0.13, 0.25, 0.5, 0.71, 0.99] {
            for (hz, tol_db) in [(1000.0, 0.01), (10000.0, 0.02), (15000.0, 0.05), (18000.0, 0.1), (20000.0, 0.3)] {
                let db = 20.0 * gain(&it, hz / 48000.0, frac).log10();
                assert!(db.abs() < tol_db, "{hz} Гц при фазе {frac}: {db:.3} дБ");
            }
        }
    }

    #[test]
    fn phase_zero_reads_the_delayed_sample() {
        let mut it = SincInterp::new(1.0);
        let input: Vec<f32> = (0..200).map(|i| ((i as f32) * 0.37).sin()).collect();
        for (n, &s) in input.iter().enumerate() {
            it.push(s);
            if n >= TAPS {
                let want = input[n - DELAY];
                assert!((it.sample(0.0) - want).abs() < 5e-3, "сэмпл {n}");
            }
        }
    }

    #[test]
    fn downsampling_narrows_the_band() {
        let it = SincInterp::new(48000.0 / 44100.0);
        let at_out_nyquist = gain(&it, 22050.0 / 48000.0, 0.5);
        assert!(at_out_nyquist < 0.5, "{at_out_nyquist}");
    }
}
