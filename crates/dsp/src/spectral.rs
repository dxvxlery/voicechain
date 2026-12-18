//! Short-time spectral noise reduction for the delayed modes of `Denoise` (`NrMode::Clean`,
//! `NrMode::Studio`). Where the band cuts can only lower a whole ERB band, this works per FFT
//! bin, so the noise between a voice's harmonics is cut while the harmonics stay: the price is
//! one frame of delay.
//!
//! Per hop (a quarter frame, sqrt-Hann windows, overlap-add):
//! - noise: per bin, power smoothed over neighbouring bins and in time; its minimum over a
//!   1.2 s window (eight sub-windows), lifted by Martin's bias, decides speech presence, and the
//!   noise follows the smoothed power wherever speech is absent (MCRA), capped near the minimum
//!   and rising at most `NOISE_RISE_DB_PER_S` once learned;
//! - gain: decision-directed a-priori SNR into the log-spectral amplitude estimator, weighted by
//!   the conditional speech presence (OM-LSA, Cohen 2002), with the amount as its floor.
//!
//! Everything is allocated in `new`; `process` does not allocate.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::denoise::{Layout, NR_BANDS};
use crate::util::one_pole_coef;

const SUB_WINDOWS: usize = 8;
const SUB_WINDOW_MS: f32 = 150.0;
/// Smoothing of the power for the minimum search and the noise update.
const SMOOTH_MS: f32 = 20.0;
const PRESENCE_RATIO: f32 = 4.0;
const PRESENCE_RISE_MS: f32 = 10.0;
const PRESENCE_FALL_MS: f32 = 80.0;
const NOISE_MS: f32 = 150.0;
const NOISE_RISE_DB_PER_S: f32 = 6.0;
/// The noise estimate may sit at most this far above the bias-corrected minimum.
const NOISE_CAP_DB: f32 = 3.0;
const WARMUP_MS: f32 = 100.0;
/// Decision-directed weight per 10 ms (the classic 0.98), scaled to the hop.
const DD_PER_10MS: f32 = 0.98;
const XI_MIN: f32 = 0.003;
const Q_MIN: f32 = 0.1;
const Q_MAX: f32 = 0.95;
const MAX_REDUCTION_DB: f32 = 40.0;
const FLOOR_GLIDE_MS: f32 = 50.0;
const POWER_MIN: f32 = 1e-20;
/// Martin's fast tracking: when the last `TRACK_WINDOWS` sub-window minima all sit above the
/// window minimum, by less than `TRACK_MAX_DB`, the noise rose: the window minimum jumps up.
/// Speech rarely holds a bin's floor that steady and that close above the noise for 300 ms.
const TRACK_WINDOWS: usize = 2;
const TRACK_MAX_DB: f32 = 8.0;

/// Exponential integral E1(x) for x > 0 (series below 1, Abramowitz–Stegun 5.1.56 above).
fn expint_e1(x: f32) -> f32 {
    let x = x.max(1e-10);
    if x < 1.0 {
        -0.577_215_7 - x.ln() + x * (1.0 - x * (0.25 - x * (1.0 / 18.0 - x * (1.0 / 96.0 - x / 600.0))))
    } else {
        let num = x * x + 2.334_733 * x + 0.250_621;
        let den = x * x + 3.330_657 * x + 1.681_534;
        (-x).exp() / x * num / den
    }
}

/// How far the minimum of a smoothed noise power sits below its mean (a power ratio ≥ 1):
/// Martin's approximation 1 + (D − 1)·2/Q with Q ≈ 4·B·T and D ≈ window/(2·T).
fn min_bias(bw_hz: f32, t_s: f32, window_s: f32) -> f32 {
    let q = (4.0 * bw_hz * t_s).max(2.0);
    let d = (window_s / (2.0 * t_s)).max(1.0);
    1.0 + (d - 1.0) * 2.0 / q
}

pub(crate) struct Spectral {
    n: usize,
    hop: usize,
    bins: usize,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    norm: f32,
    input: Vec<f32>,
    output: Vec<f32>,
    fill: usize,
    frame: Vec<f32>,
    spec: Vec<Complex32>,
    scratch_fwd: Vec<Complex32>,
    scratch_inv: Vec<Complex32>,
    // Per bin.
    smooth: Vec<f32>,
    sub_min: Vec<f32>,
    hist_min: Vec<f32>,
    history: Vec<Vec<f32>>,
    presence: Vec<f32>,
    noise: Vec<f32>,
    gain_h1: Vec<f32>,
    gamma_prev: Vec<f32>,
    /// NR band of each bin, for the meters and the neural hint.
    band_of: Vec<u8>,
    band_bins: [f32; NR_BANDS],
    band_db: [f32; NR_BANDS],
    // Per hop.
    smooth_c: f32,
    presence_rise: f32,
    presence_fall: f32,
    noise_c: f32,
    rise_cap: f32,
    dd: f32,
    bias: f32,
    floor_c: f32,
    floor_db: f32,
    sub_len: usize,
    sub_hops: usize,
    history_pos: usize,
    rotations: usize,
    warmup_len: usize,
    warmup: usize,
    reduction_db: f32,
}

impl Spectral {
    /// A frame of `n` samples (a power of two), hop `n / 4`. Allocates; call off the audio thread.
    pub fn new(sample_rate: f32, n: usize) -> Self {
        let n = n.next_power_of_two().max(64);
        let hop = n / 4;
        let bins = n / 2 + 1;
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(n);
        let window: Vec<f32> = (0..n).map(|i| (std::f32::consts::PI * i as f32 / n as f32).sin()).collect();
        // sqrt-Hann twice is Hann, which sums to 2 at 75 % overlap; the inverse FFT is unscaled.
        let norm = 0.5 / n as f32;
        let hop_rate = sample_rate / hop as f32;
        let bin_hz = sample_rate / n as f32;
        let window_s = SUB_WINDOWS as f32 * SUB_WINDOW_MS * 0.001;
        // A Hann bin is 1.5 bins wide, the three-bin smoothing about doubles it.
        let bias = min_bias(3.0 * bin_hz, SMOOTH_MS * 0.001, window_s);

        let layout = Layout::new(sample_rate);
        let band_of: Vec<u8> = (0..bins)
            .map(|k| {
                let f = k as f32 * bin_hz;
                (0..NR_BANDS).rev().find(|&b| f >= layout.lo[b]).unwrap_or(0) as u8
            })
            .collect();
        let mut band_bins = [0.0; NR_BANDS];
        for &b in &band_of {
            band_bins[b as usize] += 1.0;
        }

        let sub_len = ((SUB_WINDOW_MS * 0.001 * hop_rate) as usize).max(1);
        let warmup_len = ((WARMUP_MS * 0.001 * hop_rate) as usize).max(1);
        let mut s = Self {
            n,
            hop,
            bins,
            scratch_fwd: vec![Complex32::default(); fwd.get_scratch_len()],
            scratch_inv: vec![Complex32::default(); inv.get_scratch_len()],
            fwd,
            inv,
            window,
            norm,
            input: vec![0.0; n],
            output: vec![0.0; n],
            fill: 0,
            frame: vec![0.0; n],
            spec: vec![Complex32::default(); bins],
            smooth: vec![0.0; bins],
            sub_min: vec![f32::INFINITY; bins],
            hist_min: vec![f32::INFINITY; bins],
            history: vec![vec![f32::INFINITY; bins]; SUB_WINDOWS],
            presence: vec![0.0; bins],
            noise: vec![POWER_MIN; bins],
            gain_h1: vec![1.0; bins],
            gamma_prev: vec![1.0; bins],
            band_of,
            band_bins,
            band_db: [0.0; NR_BANDS],
            smooth_c: one_pole_coef(SMOOTH_MS, hop_rate),
            presence_rise: one_pole_coef(PRESENCE_RISE_MS, hop_rate),
            presence_fall: one_pole_coef(PRESENCE_FALL_MS, hop_rate),
            noise_c: one_pole_coef(NOISE_MS, hop_rate),
            rise_cap: 10f32.powf(NOISE_RISE_DB_PER_S / hop_rate / 10.0) - 1.0,
            dd: 1.0 - (1.0 - DD_PER_10MS) * (hop as f32 / sample_rate) / 0.01,
            bias,
            floor_c: one_pole_coef(FLOOR_GLIDE_MS, hop_rate),
            floor_db: 0.0,
            sub_len,
            sub_hops: 0,
            history_pos: 0,
            rotations: 0,
            warmup_len,
            warmup: warmup_len,
            reduction_db: 0.0,
        };
        s.reset();
        s
    }

    /// The delay: one frame.
    pub fn latency(&self) -> usize {
        self.n
    }

    pub fn reset(&mut self) {
        self.input.iter_mut().for_each(|v| *v = 0.0);
        self.output.iter_mut().for_each(|v| *v = 0.0);
        self.fill = 0;
        self.smooth.iter_mut().for_each(|v| *v = 0.0);
        self.sub_min.iter_mut().for_each(|v| *v = f32::INFINITY);
        self.hist_min.iter_mut().for_each(|v| *v = f32::INFINITY);
        self.history.iter_mut().for_each(|h| h.iter_mut().for_each(|v| *v = f32::INFINITY));
        self.presence.iter_mut().for_each(|v| *v = 0.0);
        self.noise.iter_mut().for_each(|v| *v = POWER_MIN);
        self.gain_h1.iter_mut().for_each(|v| *v = 1.0);
        self.gamma_prev.iter_mut().for_each(|v| *v = 1.0);
        self.band_db = [0.0; NR_BANDS];
        self.sub_hops = 0;
        self.history_pos = 0;
        self.rotations = 0;
        self.warmup = self.warmup_len;
        self.reduction_db = 0.0;
    }

    /// Cut per NR band over the last hop, dB ≤ 0.
    pub fn band_db(&self) -> &[f32; NR_BANDS] {
        &self.band_db
    }

    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    /// `floor_db` (≤ 0) is the deepest cut; `inv_mu` scales the a-priori SNR (sensitivity);
    /// `nn_db` (≤ 0 per NR band) may only deepen the cut.
    pub fn process(&mut self, buf: &mut [f32], floor_db: f32, inv_mu: f32, nn_db: Option<&[f32; NR_BANDS]>) {
        let base = self.n - self.hop;
        for x in buf.iter_mut() {
            self.input[base + self.fill] = *x;
            *x = self.output[self.fill];
            self.fill += 1;
            if self.fill == self.hop {
                self.fill = 0;
                self.frame_step(floor_db, inv_mu, nn_db);
            }
        }
    }

    fn frame_step(&mut self, floor_db: f32, inv_mu: f32, nn_db: Option<&[f32; NR_BANDS]>) {
        let (n, hop, bins) = (self.n, self.hop, self.bins);
        for ((f, &x), &w) in self.frame.iter_mut().zip(&self.input).zip(&self.window) {
            *f = x * w;
        }
        // The lengths are fixed at construction, so the transforms cannot fail.
        let _ = self.fwd.process_with_scratch(&mut self.frame, &mut self.spec, &mut self.scratch_fwd);

        self.floor_db += (floor_db.clamp(-MAX_REDUCTION_DB, 0.0) - self.floor_db) * self.floor_c;
        let warming = self.warmup > 0;
        if warming {
            self.warmup -= 1;
        }
        let gate = if self.rotations >= SUB_WINDOWS { 1.0 } else { 0.0 };
        let rise_cap = if self.rotations >= 2 * SUB_WINDOWS { self.rise_cap } else { f32::INFINITY };
        let cap = 10f32.powf(NOISE_CAP_DB / 10.0);
        let mut band_sum = [0.0f32; NR_BANDS];

        let mut prev_p = self.spec[0].norm_sqr();
        for k in 0..bins {
            let p = self.spec[k].norm_sqr().max(POWER_MIN);
            let next = if k + 1 < bins { self.spec[k + 1].norm_sqr() } else { p };
            let pf = 0.25 * prev_p + 0.5 * p + 0.25 * next;
            prev_p = p;

            let s = self.smooth[k] + (pf - self.smooth[k]) * self.smooth_c;
            self.smooth[k] = s;
            self.sub_min[k] = self.sub_min[k].min(s);
            let smin = self.sub_min[k].min(self.hist_min[k]) * self.bias;

            let ind = if s > PRESENCE_RATIO * smin { 1.0 } else { 0.0 };
            let pc = if ind > self.presence[k] { self.presence_rise } else { self.presence_fall };
            self.presence[k] += (ind - self.presence[k]) * pc;

            let mut lambda = self.noise[k];
            if warming {
                lambda = s.max(POWER_MIN);
            } else {
                let d = ((s - lambda) * self.noise_c * (1.0 - gate * self.presence[k])).min(lambda * rise_cap);
                lambda = (lambda + d).min(smin * cap).max(POWER_MIN);
            }
            self.noise[k] = lambda;

            let gamma = (p / lambda).min(1e8);
            let xi = (self.dd * self.gain_h1[k] * self.gain_h1[k] * self.gamma_prev[k] + (1.0 - self.dd) * (gamma - 1.0).max(0.0))
                .max(XI_MIN)
                * inv_mu;
            let v = gamma * xi / (1.0 + xi);
            let g_h1 = (xi / (1.0 + xi) * (0.5 * expint_e1(v)).exp()).min(1.0);
            self.gain_h1[k] = g_h1;
            self.gamma_prev[k] = gamma;

            let q = (1.0 - self.presence[k]).clamp(Q_MIN, Q_MAX);
            let pres = 1.0 / (1.0 + q / (1.0 - q) * (1.0 + xi) * (-v.min(80.0)).exp());
            // OM-LSA: G = G_H1^p · G_min^(1−p), in the log domain.
            let mut g_db = if warming { 0.0 } else { pres * 20.0 * g_h1.max(1e-6).log10() + (1.0 - pres) * self.floor_db };
            g_db = g_db.max(self.floor_db).min(0.0);
            let band = self.band_of[k] as usize;
            if let Some(nn) = nn_db {
                g_db = (g_db.min(nn[band])).max(self.floor_db);
            }
            band_sum[band] += g_db;
            self.spec[k] *= 10f32.powf(g_db / 20.0);
        }
        let _ = self.inv.process_with_scratch(&mut self.spec, &mut self.frame, &mut self.scratch_inv);

        self.output.copy_within(hop..n, 0);
        self.output[n - hop..].iter_mut().for_each(|v| *v = 0.0);
        let norm = self.norm;
        for ((o, &f), &w) in self.output.iter_mut().zip(&self.frame).zip(&self.window) {
            *o += f * w * norm;
        }
        self.input.copy_within(hop..n, 0);

        let mut total = 0.0;
        for b in 0..NR_BANDS {
            self.band_db[b] = if self.band_bins[b] > 0.0 { band_sum[b] / self.band_bins[b] } else { 0.0 };
            total += self.band_db[b];
        }
        self.reduction_db = -total / NR_BANDS as f32;

        self.sub_hops += 1;
        if self.sub_hops >= self.sub_len {
            self.sub_hops = 0;
            let slot = self.history_pos;
            std::mem::swap(&mut self.history[slot], &mut self.sub_min);
            self.sub_min.iter_mut().for_each(|v| *v = f32::INFINITY);
            // Fast tracking against the minimum of the window before this sub-window.
            if self.rotations >= SUB_WINDOWS {
                let slope = 10f32.powf(TRACK_MAX_DB / 10.0);
                for k in 0..self.bins {
                    let old = self.hist_min[k];
                    let mut recent = f32::INFINITY;
                    for j in 0..TRACK_WINDOWS {
                        recent = recent.min(self.history[(slot + SUB_WINDOWS - j) % SUB_WINDOWS][k]);
                    }
                    if recent > old && recent < old * slope {
                        for h in self.history.iter_mut() {
                            h[k] = h[k].max(recent);
                        }
                    }
                }
            }
            self.hist_min.iter_mut().for_each(|v| *v = f32::INFINITY);
            for h in &self.history {
                for (m, &v) in self.hist_min.iter_mut().zip(h) {
                    *m = m.min(v);
                }
            }
            self.history_pos = (self.history_pos + 1) % SUB_WINDOWS;
            if self.rotations < 2 * SUB_WINDOWS {
                self.rotations += 1;
            }
        }
    }
}
