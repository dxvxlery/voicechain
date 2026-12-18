//! Zero-latency noise reduction "like NS1": no FFT. A bank of band detectors drives a
//! cascade of dynamic cuts (peaking filters, shelves at the ends), so the audio path is a
//! chain of biquads and adds no delay.
//!
//! Per band (32 bands, ERB-spaced) and per control tick (16 samples):
//! - noise estimate: MCRA-style recursive averaging gated by a speech-presence probability
//!   from minimum statistics, with a capped rise so a held vowel is not learned as noise;
//! - gain: decision-directed a-priori SNR (Ephraim–Malah) into a Wiener gain, mixed with the
//!   floor by the conditional speech-presence probability (OM-LSA style), so noise-only bands
//!   sit steadily on the floor instead of burbling;
//! - optional neural hint (RNNoise on a worker thread, see `neural.rs`) that may only deepen
//!   the cut, and never at a word onset before the network has heard it.
//!
//! State is struct-of-arrays in fixed-size arrays so the per-band loops vectorise.

use crate::deepfilter::{DeepFilter, DF_RATE, LATENCY as DF_LATENCY};
use crate::neural::{Neural, NEURAL_RATE};
use crate::spectral::Spectral;
use crate::util::{
    bandpass, clamp_or, flush, high_shelf_bilinear, highpass, low_shelf_bilinear, lowpass, one_pole_coef, Angle,
    Coefs, Smoother,
};
use crate::Module;

/// Bands reported by `band_reduction_db` (each is a pair of internal bands).
pub const BANDS: usize = 16;
/// Internal analysis/cut bands.
pub const NR_BANDS: usize = 32;
/// Control tick (0.67 ms at 48 kHz); the detectors themselves run per sample.
const CTRL: usize = 32;
const LOW_HZ: f32 = 80.0;
const HIGH_HZ: f32 = 16_000.0;
const EDGE_Q: f32 = 0.7071;
const SHELF_Q: f32 = 0.9;
/// Cut width relative to the band spacing; 1.3 keeps the ripple of a uniform cut under 1 dB.
const CUT_WIDTH: f32 = 1.3;
/// Floor at amount 100. The cuts are normalised to the band spacing, so this is the real
/// depth on steady noise (the 16-band version reached about the same through overlap).
const MAX_REDUCTION_DB: f32 = 40.0;
/// Overlapping bells deepen faster than their gains add up, so the per-band scale is
/// calibrated on a grid of depths (0, −5 … −40 dB) and interpolated.
const GRID_STEP_DB: f32 = 5.0;
const GRID: usize = 9;

const WARMUP_MS: f32 = 100.0;
const SUB_WINDOWS: usize = 8;
const SUB_WINDOW_MS: f32 = 150.0;
/// Minimum statistics: smoothed power this far above the window minimum means speech.
const PRESENCE_RATIO: f32 = 5.0;
const PRESENCE_RISE_MS: f32 = 10.0;
const PRESENCE_FALL_MS: f32 = 80.0;
const NOISE_MS: f32 = 200.0;
/// After the first windows the noise estimate may climb at most this fast, so a vowel or
/// hum held longer than the minimum window is not learned as noise in a moment; a real rise
/// of the noise (a fan speeding up) is still followed within a few seconds.
const NOISE_RISE_DB_PER_S: f32 = 4.0;
const CAP_AFTER_ROTATIONS: usize = 2 * SUB_WINDOWS;
/// The window minimum of smoothed noise sits about this far under its mean; the estimate is
/// pulled down to it at once when the noise drops.
const MIN_BIAS_DB: f32 = 3.0;
/// The minimum is searched on an envelope of its own that settles within this time at most, so
/// the noise level of a pause shows inside the pause. On the level envelope (up to 300 ms in
/// the narrow low bands) a 0.4 s pause brings a baritone's harmonics down only ~7 dB: the voice
/// itself became the noise floor and its lows were cut by up to 10 dB.
const FLOOR_MAX_MS: f32 = 100.0;
/// The faster envelope's minimum sits lower on steady noise; it is lifted by Martin's bias ratio
/// to this power. 1 would be the theory; on the test scene (tests/denoise_quality.rs) a fan
/// that gets 10 dB louder is then learned ~1 s later, 2.5 learns it as soon as before while a
/// baritone's lows keep within 0.3 dB (chainstate tests/baritone_presets.rs).
const FLOOR_BIAS_POWER: f32 = 2.5;

/// How far the minimum of a smoothed noise envelope sits below its mean (a power ratio ≥ 1):
/// Martin's approximation 1 + (D − 1)·2/Q, with Q ≈ 4·B·T degrees of freedom for a one-pole of
/// time constant `t_s` on a band `bw_hz` wide and D ≈ window/(2·T) independent values.
fn min_bias(bw_hz: f32, t_s: f32) -> f32 {
    let window_s = SUB_WINDOWS as f32 * SUB_WINDOW_MS * 0.001;
    let q = (4.0 * bw_hz * t_s).max(2.0);
    let d = (window_s / (2.0 * t_s)).max(1.0);
    1.0 + (d - 1.0) * 2.0 / q
}
const NOISE_MIN: f32 = 1e-14;

const DD_MS: f32 = 20.0;
const XI_MIN: f32 = 0.003;
/// Bounds of the a-priori speech-absence probability fed to the presence estimate.
const Q_MIN: f32 = 0.1;
const Q_MAX: f32 = 0.95;
/// Onset path: a 1 ms envelope this far (13 dB) above both the noise estimate and the
/// band's 60 ms average opens the band at once. Noise alone almost never gets there (an
/// exponential tail of e^−20), and a steady rise of the noise does not either, because the
/// average rises with it; a word onset stays far above the average for several ms.
const PUNCH_GAMMA: f32 = 20.0;
const PUNCH_ATTACK_MS: f32 = 1.0;
const PUNCH_RELEASE_MS: f32 = 8.0;
const BASE_MS: f32 = 60.0;
/// An open band holds its neighbours at most this much lower, so the skirts of their
/// cuts do not eat into a harmonic sitting between two centres.
const SPREAD_DB: f32 = 12.0;
const OPEN_MS: f32 = 1.5;
const CLOSE_MS: f32 = 40.0;
const AMOUNT_GLIDE_MS: f32 = 50.0;

const NN_ATTACK_MS: f32 = 30.0;
const NN_RELEASE_MS: f32 = 1.0;
/// Network verdicts milder than this are ignored: it shaves a little off clean speech too.
const NN_DEAD_DB: f32 = 3.0;
/// Without new gains for this long the worker counts as stalled.
const NN_STALE_MS: f32 = 100.0;
/// Gains describing audio older than this are not used.
const NN_MAX_LAG_MS: f32 = 100.0;

const DB20_PER_LOG2: f32 = 6.020_6;
const LOG2_10_OVER_40: f32 = 0.083_048_2;
const LOG2_E: f32 = std::f32::consts::LOG2_E;

/// How much delay the noise reduction may add, and what it buys with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NrMode {
    /// The band cuts alone: no delay at all.
    #[default]
    Instant,
    /// The same, with `LOOK_MS` of look-ahead: a band opens before the word does, so onsets
    /// keep their first milliseconds.
    Lookahead,
    /// Short-time spectrum, `SPECTRAL_CLEAN_MS` frames: noise between the harmonics is cut.
    Clean,
    /// Short-time spectrum, `SPECTRAL_STUDIO_MS` frames: resolves a low voice's harmonics.
    Studio,
    /// DeepFilterNet3 on a worker thread (~55 ms, 48 kHz only, feature `deepfilter`); anywhere
    /// else it falls back to `Studio`.
    Neural,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DenoiseParams {
    pub amount: f32,
    pub sensitivity_db: f32,
    pub mode: NrMode,
}

impl Default for DenoiseParams {
    fn default() -> Self {
        Self { amount: 40.0, sensitivity_db: 12.0, mode: NrMode::Instant }
    }
}

/// Frames of the spectral modes (rounded up to a power of two: 512 and 1024 at 48 kHz).
const SPECTRAL_CLEAN_MS: f32 = 10.0;
const SPECTRAL_STUDIO_MS: f32 = 20.0;

/// Look-ahead of `NrMode::Lookahead`, rounded up to whole control ticks.
const LOOK_MS: f32 = 5.0;
/// A mode switch changes the delay: fade out, switch, fade back in, each half this long.
const MODE_FADE_MS: f32 = 5.0;

/// Biquad coefficients for all bands, one array per coefficient.
#[derive(Clone, Copy)]
pub(crate) struct BankCoefs {
    pub b0: [f32; NR_BANDS],
    pub b1: [f32; NR_BANDS],
    pub b2: [f32; NR_BANDS],
    pub a1: [f32; NR_BANDS],
    pub a2: [f32; NR_BANDS],
}

impl BankCoefs {
    const IDENTITY: Self = Self {
        b0: [1.0; NR_BANDS],
        b1: [0.0; NR_BANDS],
        b2: [0.0; NR_BANDS],
        a1: [0.0; NR_BANDS],
        a2: [0.0; NR_BANDS],
    };

    fn set(&mut self, b: usize, c: Coefs) {
        self.b0[b] = c.b0;
        self.b1[b] = c.b1;
        self.b2[b] = c.b2;
        self.a1[b] = c.a1;
        self.a2[b] = c.a2;
    }
}

fn erb_number(f: f32) -> f32 {
    21.4 * (1.0 + 0.004_37 * f).log10()
}

fn erb_to_hz(e: f32) -> f32 {
    (10f32.powf(e / 21.4) - 1.0) / 0.004_37
}

/// Band centres, edges and detectors at one sample rate (shared with the neural worker).
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub center: [f32; NR_BANDS],
    pub lo: [f32; NR_BANDS],
    pub hi: [f32; NR_BANDS],
    pub detector: BankCoefs,
}

impl Layout {
    pub fn new(sample_rate: f32) -> Self {
        let top = HIGH_HZ.min(sample_rate * 0.45).max(LOW_HZ * 4.0);
        let (e0, e1) = (erb_number(LOW_HZ), erb_number(top));
        let step = (e1 - e0) / (NR_BANDS - 1) as f32;
        let at = |b: usize, d: f32| erb_to_hz(e0 + step * (b as f32 + d));
        let mut l = Layout {
            center: std::array::from_fn(|b| at(b, 0.0)),
            lo: std::array::from_fn(|b| at(b, -0.5)),
            hi: std::array::from_fn(|b| at(b, 0.5)),
            detector: BankCoefs::IDENTITY,
        };
        for b in 0..NR_BANDS {
            let c = if b == 0 {
                lowpass(Angle::new(sample_rate, l.hi[0]), EDGE_Q)
            } else if b == NR_BANDS - 1 {
                highpass(Angle::new(sample_rate, l.lo[b]), EDGE_Q)
            } else {
                bandpass(Angle::new(sample_rate, l.center[b]), l.center[b] / (l.hi[b] - l.lo[b]))
            };
            l.detector.set(b, c);
        }
        l
    }

    /// Where a band's cut is calibrated: the centre, or well inside the shelf at the ends.
    fn calibration_hz(&self, b: usize, sample_rate: f32) -> f32 {
        match b {
            0 => self.lo[0],
            _ if b == NR_BANDS - 1 => self.hi[b].min(sample_rate * 0.45),
            _ => self.center[b],
        }
    }

    fn bandwidth(&self, b: usize, sample_rate: f32) -> f32 {
        match b {
            0 => self.hi[0],
            _ if b == NR_BANDS - 1 => (sample_rate * 0.5 - self.lo[b]).max(self.lo[b]),
            _ => self.hi[b] - self.lo[b],
        }
    }
}

/// log2 for positive finite input, about 1e-6 accurate; plain arithmetic so loops vectorise.
#[inline(always)]
fn fast_log2(x: f32) -> f32 {
    let bits = x.max(1e-30).to_bits();
    let e = ((bits >> 23) & 0xff) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    // ln(m) = 2·atanh(s), s = (m − 1)/(m + 1) ∈ [0, 1/3).
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let ln = 2.0 * s * (1.0 + s2 * (1.0 / 3.0 + s2 * (0.2 + s2 * (1.0 / 7.0 + s2 * (1.0 / 9.0)))));
    e as f32 + ln * LOG2_E
}

/// 2^x for x in about ±125, about 1e-6 accurate.
#[inline(always)]
fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-125.0, 125.0);
    let t = x + 0.5;
    let mut i = t as i32;
    if (i as f32) > t {
        i -= 1;
    }
    let f = (x - i as f32) * std::f32::consts::LN_2;
    let p = 1.0 + f * (1.0 + f * (0.5 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0)))));
    p * f32::from_bits(((i + 127) as u32) << 23)
}

/// Cut shapes per band: peaking in the middle, shelves at both ends.
struct Cuts {
    cos: [f32; NR_BANDS],
    alpha: [f32; NR_BANDS],
    /// Per-band scale per grid depth, so a uniform cut reaches its depth at every centre
    /// despite the overlap.
    scale: [[f32; NR_BANDS]; GRID],
    coefs: BankCoefs,
    z1: [f32; NR_BANDS],
    z2: [f32; NR_BANDS],
}

impl Cuts {
    fn new(layout: &Layout, sample_rate: f32) -> Self {
        let mut c = Cuts {
            cos: [0.0; NR_BANDS],
            alpha: [0.0; NR_BANDS],
            scale: [[1.0; NR_BANDS]; GRID],
            coefs: BankCoefs::IDENTITY,
            z1: [0.0; NR_BANDS],
            z2: [0.0; NR_BANDS],
        };
        for b in 0..NR_BANDS {
            // Shelf corners sit on the end centres: a wider shelf would swamp the next band.
            let (freq, alpha) = if b == 0 || b == NR_BANDS - 1 {
                let a = Angle::new(sample_rate, layout.center[b]);
                (layout.center[b], a.alpha(SHELF_Q))
            } else {
                // RBJ bandwidth in octaves, pre-warped so high bands keep their width.
                let a = Angle::new(sample_rate, layout.center[b]);
                let w0 = a.sin.atan2(a.cos);
                let bw = ((layout.hi[b] / layout.lo[b]).log2() * CUT_WIDTH) as f64;
                (layout.center[b], a.sin * (std::f64::consts::LN_2 / 2.0 * bw * w0 / a.sin).sinh())
            };
            c.cos[b] = Angle::new(sample_rate, freq).cos as f32;
            c.alpha[b] = alpha as f32;
        }
        c.normalise(layout, sample_rate);
        c
    }

    fn scale_at(&self, b: usize, gain_db: f32) -> f32 {
        let x = (-gain_db / GRID_STEP_DB).clamp(0.0, (GRID - 1) as f32 - 1e-3);
        let i = x as usize;
        let f = x - i as f32;
        self.scale[i][b] + (self.scale[i + 1][b] - self.scale[i][b]) * f
    }

    fn design(&self, b: usize, gain_db: f32) -> Coefs {
        self.design_scaled(b, gain_db * self.scale_at(b, gain_db))
    }

    fn design_scaled(&self, b: usize, applied_db: f32) -> Coefs {
        let amp = fast_exp2(applied_db * LOG2_10_OVER_40);
        let (cos, alpha) = (self.cos[b], self.alpha[b]);
        if b == 0 {
            low_shelf_bilinear(cos as f64, alpha as f64, amp as f64)
        } else if b == NR_BANDS - 1 {
            high_shelf_bilinear(cos as f64, alpha as f64, amp as f64)
        } else {
            peaking(cos, alpha, amp)
        }
    }

    /// For each grid depth, a few fixed-point passes scale each band so a uniform cut hits
    /// that depth at every centre.
    fn normalise(&mut self, layout: &Layout, sample_rate: f32) {
        let w: [f64; NR_BANDS] =
            std::array::from_fn(|b| 2.0 * std::f64::consts::PI * layout.calibration_hz(b, sample_rate) as f64 / sample_rate as f64);
        let mut scale = [1.0f32; NR_BANDS];
        for g in 1..GRID {
            let depth = -(g as f32) * GRID_STEP_DB;
            for _ in 0..24 {
                let coefs: [Coefs; NR_BANDS] = std::array::from_fn(|b| self.design_scaled(b, depth * scale[b]));
                let mut worst = 0.0f64;
                for b in 0..NR_BANDS {
                    // Every band counts: far skirts are small but there are many of them.
                    let total: f64 = coefs.iter().map(|c| response_db(c, w[b])).sum();
                    worst = worst.max((total - depth as f64).abs());
                    if total < -1e-3 {
                        // Damped: neighbours pull on each other, a full step overshoots at the shelves.
                        let step = (depth as f64 / total).sqrt();
                        scale[b] = (scale[b] as f64 * step).clamp(0.05, 2.0) as f32;
                    }
                }
                if worst < 0.1 {
                    break;
                }
            }
            self.scale[g] = scale;
        }
        self.scale[0] = self.scale[1];
    }

    fn reset(&mut self) {
        self.coefs = BankCoefs::IDENTITY;
        self.z1 = [0.0; NR_BANDS];
        self.z2 = [0.0; NR_BANDS];
    }
}

/// RBJ bell with `amp`² gain at the centre (bilinear, cheap enough to redesign every tick).
#[inline(always)]
fn peaking(cos: f32, alpha: f32, amp: f32) -> Coefs {
    let inv = 1.0 / (1.0 + alpha / amp);
    let a1 = -2.0 * cos * inv;
    Coefs {
        b0: (1.0 + alpha * amp) * inv,
        b1: a1,
        b2: (1.0 - alpha * amp) * inv,
        a1,
        a2: (1.0 - alpha / amp) * inv,
    }
}

fn response_db(c: &Coefs, w: f64) -> f64 {
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let (b0, b1, b2, a1, a2) = (c.b0 as f64, c.b1 as f64, c.b2 as f64, c.a1 as f64, c.a2 as f64);
    let nr = b0 + b1 * c1 + b2 * c2;
    let ni = -(b1 * s1 + b2 * s2);
    let dr = 1.0 + a1 * c1 + a2 * c2;
    let di = -(a1 * s1 + a2 * s2);
    10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).max(1e-30).log10()
}

/// Per-band detector and estimator state.
struct Bands {
    det: BankCoefs,
    dz1: [f32; NR_BANDS],
    dz2: [f32; NR_BANDS],
    fast_c: [f32; NR_BANDS],
    /// The level envelope falls twice as fast as it rises, so a band closes soon after a word.
    fast_rc: [f32; NR_BANDS],
    slow_c: [f32; NR_BANDS],
    floor_c: [f32; NR_BANDS],
    /// Lifts a minimum of `floor` to where a minimum of `slow` would sit on steady noise, so the
    /// faster envelope reaches the floor of a pause without biasing the estimate on steady noise.
    floor_bias: [f32; NR_BANDS],
    punch_a: f32,
    punch_r: f32,
    base_c: f32,
    fast: [f32; NR_BANDS],
    punch: [f32; NR_BANDS],
    base: [f32; NR_BANDS],
    slow: [f32; NR_BANDS],
    /// Envelope for the minimum search (`FLOOR_MAX_MS`).
    floor: [f32; NR_BANDS],
    sub_min: [f32; NR_BANDS],
    hist_min: [f32; NR_BANDS],
    history: [[f32; NR_BANDS]; SUB_WINDOWS],
    presence: [f32; NR_BANDS],
    noise: [f32; NR_BANDS],
    xi_mem: [f32; NR_BANDS],
    loud: [bool; NR_BANDS],
    target: [f32; NR_BANDS],
    gain_db: [f32; NR_BANDS],
    extra_db: [f32; NR_BANDS],
    out_db: [f32; NR_BANDS],
}

impl Bands {
    fn new(layout: &Layout, sample_rate: f32) -> Self {
        let mut fast_c = [0.0; NR_BANDS];
        let mut fast_rc = [0.0; NR_BANDS];
        let mut slow_c = [0.0; NR_BANDS];
        let mut floor_c = [0.0; NR_BANDS];
        let mut floor_bias = [1.0; NR_BANDS];
        for b in 0..NR_BANDS {
            // Narrow bands fluctuate more, so they average over longer windows.
            let bw = layout.bandwidth(b, sample_rate);
            let fast_ms = (4000.0 / bw).clamp(4.0, 80.0);
            fast_c[b] = one_pole_coef(fast_ms, sample_rate);
            fast_rc[b] = one_pole_coef(fast_ms * 0.5, sample_rate);
            let slow_ms = (16000.0 / bw).clamp(20.0, 300.0);
            slow_c[b] = one_pole_coef(slow_ms, sample_rate);
            let floor_ms = slow_ms.min(FLOOR_MAX_MS);
            floor_c[b] = one_pole_coef(floor_ms, sample_rate);
            floor_bias[b] = (min_bias(bw, floor_ms * 0.001) / min_bias(bw, slow_ms * 0.001)).powf(FLOOR_BIAS_POWER);
        }
        Bands {
            det: layout.detector,
            dz1: [0.0; NR_BANDS],
            dz2: [0.0; NR_BANDS],
            fast_c,
            fast_rc,
            slow_c,
            floor_c,
            floor_bias,
            punch_a: one_pole_coef(PUNCH_ATTACK_MS, sample_rate),
            punch_r: one_pole_coef(PUNCH_RELEASE_MS, sample_rate),
            base_c: one_pole_coef(BASE_MS, sample_rate),
            fast: [0.0; NR_BANDS],
            punch: [0.0; NR_BANDS],
            base: [0.0; NR_BANDS],
            slow: [0.0; NR_BANDS],
            floor: [0.0; NR_BANDS],
            sub_min: [f32::INFINITY; NR_BANDS],
            hist_min: [f32::INFINITY; NR_BANDS],
            history: [[f32::INFINITY; NR_BANDS]; SUB_WINDOWS],
            presence: [0.0; NR_BANDS],
            noise: [NOISE_MIN; NR_BANDS],
            xi_mem: [0.0; NR_BANDS],
            loud: [false; NR_BANDS],
            target: [0.0; NR_BANDS],
            gain_db: [0.0; NR_BANDS],
            extra_db: [0.0; NR_BANDS],
            out_db: [0.0; NR_BANDS],
        }
    }

    fn reset(&mut self) {
        self.dz1 = [0.0; NR_BANDS];
        self.dz2 = [0.0; NR_BANDS];
        self.fast = [0.0; NR_BANDS];
        self.punch = [0.0; NR_BANDS];
        self.base = [0.0; NR_BANDS];
        self.slow = [0.0; NR_BANDS];
        self.floor = [0.0; NR_BANDS];
        self.sub_min = [f32::INFINITY; NR_BANDS];
        self.hist_min = [f32::INFINITY; NR_BANDS];
        self.history = [[f32::INFINITY; NR_BANDS]; SUB_WINDOWS];
        self.presence = [0.0; NR_BANDS];
        self.noise = [NOISE_MIN; NR_BANDS];
        self.xi_mem = [0.0; NR_BANDS];
        self.loud = [false; NR_BANDS];
        self.target = [0.0; NR_BANDS];
        self.gain_db = [0.0; NR_BANDS];
        self.extra_db = [0.0; NR_BANDS];
        self.out_db = [0.0; NR_BANDS];
    }
}

/// Coefficients that depend only on the sample rate.
#[derive(Clone, Copy, Default)]
struct Rates {
    open: f32,
    close: f32,
    presence_rise: f32,
    presence_fall: f32,
    noise: f32,
    /// Allowed relative rise of the noise estimate per tick once capped.
    rise_cap: f32,
    dd: f32,
    nn_attack: f32,
    nn_release: f32,
    nn_stale: u32,
    nn_lag: u32,
}

pub struct Denoise {
    params: DenoiseParams,
    ai: f32,
    sample_rate: f32,
    bands: Bands,
    cuts: Cuts,
    amount: Smoother,
    rates: Rates,
    inv_mu: f32,
    rotations: usize,
    ctrl_left: usize,
    sub_len: usize,
    sub_ticks: usize,
    history_pos: usize,
    warmup_len: usize,
    warmup: usize,
    active: bool,
    reduction_db: f32,
    neural: Neural,
    neural_on: bool,
    neural_used: bool,
    /// Ring position of the last onset; the network's gains count only once they cover it.
    onset_pos: u32,
    /// The mode in use, and one waiting for the fade-out to finish.
    mode: NrMode,
    pending: Option<NrMode>,
    fade: f32,
    fade_step: f32,
    /// Look-ahead: control ticks of it (0 unless `Lookahead`), the targets of the last ticks,
    /// and the audio delayed by as many samples.
    look_ticks: usize,
    look_ring: Vec<[f32; NR_BANDS]>,
    look_pos: usize,
    look_delay: Vec<f32>,
    delay_pos: usize,
    clean: Spectral,
    studio: Spectral,
    deep: DeepFilter,
    deep_db: [f32; NR_BANDS],
}

fn spectral_size(ms: f32, sample_rate: f32) -> usize {
    ((ms * 0.001 * sample_rate).round() as usize).next_power_of_two().max(64)
}

/// The delay a denoiser mode adds at `sample_rate`, in samples. The denoiser itself reports
/// its latency from here, so the window can show the same number without running it.
pub fn denoise_latency_samples(mode: NrMode, sample_rate: f32) -> usize {
    let sr = clamp_or(sample_rate, 8_000.0, 768_000.0, 48_000.0);
    match mode {
        NrMode::Instant => 0,
        NrMode::Lookahead => ((LOOK_MS * 0.001 * sr / CTRL as f32).ceil() as usize).max(1) * CTRL,
        NrMode::Clean => spectral_size(SPECTRAL_CLEAN_MS, sr),
        NrMode::Studio => spectral_size(SPECTRAL_STUDIO_MS, sr),
        NrMode::Neural if DeepFilter::available() && (sr - DF_RATE).abs() < 1.0 => DF_LATENCY,
        NrMode::Neural => spectral_size(SPECTRAL_STUDIO_MS, sr),
    }
}

impl Denoise {
    /// Builds the denoiser and starts its (idle) neural worker; call off the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let layout = Layout::new(sample_rate);
        let params = DenoiseParams::default();
        let mut d = Self {
            params,
            ai: 0.0,
            sample_rate,
            bands: Bands::new(&layout, sample_rate),
            cuts: Cuts::new(&layout, sample_rate),
            amount: Smoother::new(params.amount),
            rates: Rates::default(),
            inv_mu: 1.0,
            rotations: 0,
            ctrl_left: CTRL,
            sub_len: 1,
            sub_ticks: 0,
            history_pos: 0,
            warmup_len: 1,
            warmup: 1,
            active: false,
            reduction_db: 0.0,
            neural: Neural::new(),
            neural_on: false,
            neural_used: false,
            onset_pos: 0,
            mode: NrMode::Instant,
            pending: None,
            fade: 1.0,
            fade_step: 1.0,
            look_ticks: 0,
            look_ring: Vec::new(),
            look_pos: 0,
            look_delay: Vec::new(),
            delay_pos: 0,
            clean: Spectral::new(sample_rate, spectral_size(SPECTRAL_CLEAN_MS, sample_rate)),
            studio: Spectral::new(sample_rate, spectral_size(SPECTRAL_STUDIO_MS, sample_rate)),
            deep: DeepFilter::new(),
            deep_db: [0.0; NR_BANDS],
        };
        d.set_sample_rate(sample_rate);
        d.set_params(&params);
        d
    }

    /// Cut per meter band (pairs of internal bands), dB ≥ 0.
    pub fn band_reduction_db(&self) -> [f32; BANDS] {
        let g = self.band_db();
        std::array::from_fn(|i| -0.5 * (g[2 * i] + g[2 * i + 1]))
    }

    /// Cut per internal band, dB ≥ 0.
    pub fn band_reduction_db_full(&self) -> [f32; NR_BANDS] {
        let g = self.band_db();
        std::array::from_fn(|i| -g[i])
    }

    /// Gain per internal band (dB ≤ 0) of the mode in use.
    fn band_db(&self) -> &[f32; NR_BANDS] {
        match self.mode {
            NrMode::Instant | NrMode::Lookahead => &self.bands.out_db,
            NrMode::Clean => self.clean.band_db(),
            NrMode::Studio => self.studio.band_db(),
            NrMode::Neural if self.deep_usable() => &self.deep_db,
            NrMode::Neural => self.studio.band_db(),
        }
    }

    /// The neural mode runs here: the model is built in and the rate is 48 kHz.
    fn deep_usable(&self) -> bool {
        DeepFilter::available() && (self.sample_rate - DF_RATE).abs() < 1.0
    }

    /// The mode that actually runs for `mode`.
    fn effective(&self, mode: NrMode) -> NrMode {
        if mode == NrMode::Neural && !self.deep_usable() { NrMode::Studio } else { mode }
    }

    /// True while DeepFilterNet's output is in use (the neural mode, model loaded).
    pub fn deep_active(&self) -> bool {
        self.effective(self.mode) == NrMode::Neural && self.deep.active()
    }

    /// The neural mode was chosen but its model could not be loaded.
    pub fn deep_failed(&self) -> bool {
        self.deep.failed()
    }

    /// How much the neural hint may deepen the cut, 0–100 %. 0 (the default) keeps the
    /// classic denoiser alone. Real-time safe. Only works at 48 kHz.
    pub fn set_ai_amount(&mut self, ai: f32) {
        self.ai = clamp_or(ai, 0.0, 100.0, 0.0);
        self.update_neural_enable();
    }

    pub fn ai_amount(&self) -> f32 {
        self.ai
    }

    /// True while fresh neural gains are being applied (false when off, at other sample
    /// rates, or when the worker has stalled and the classic gains took over).
    pub fn neural_active(&self) -> bool {
        self.neural_used
    }

    fn update_neural_enable(&mut self) {
        let on = self.ai > 0.0 && (self.sample_rate - NEURAL_RATE).abs() < 1.0;
        if on && !self.neural_on {
            self.neural.reset();
            self.onset_pos = self.neural.position();
        }
        self.neural_on = on;
        self.neural.set_enabled(on);
    }

    fn control(&mut self) {
        let amount = self.amount.next();
        let floor_db = -amount * 0.01 * MAX_REDUCTION_DB;
        let r = self.rates;
        let b = &mut self.bands;

        for v in b.fast.iter_mut().chain(b.slow.iter_mut()).chain(b.floor.iter_mut()).chain(b.punch.iter_mut()).chain(b.base.iter_mut()) {
            *v = flush(*v);
        }
        for v in b.dz1.iter_mut().chain(b.dz2.iter_mut()) {
            *v = flush(*v);
        }
        for v in self.cuts.z1.iter_mut().chain(self.cuts.z2.iter_mut()) {
            *v = flush(*v);
        }

        let warming = self.warmup > 0;
        if warming {
            self.warmup -= 1;
            if self.warmup == 0 {
                for i in 0..NR_BANDS {
                    b.noise[i] = b.slow[i].max(NOISE_MIN);
                }
            }
            b.target = [0.0; NR_BANDS];
        } else {
            let mut rotate = false;
            self.sub_ticks += 1;
            if self.sub_ticks >= self.sub_len {
                self.sub_ticks = 0;
                rotate = true;
            }
            // Until the first full window, presence has no real minimum to compare with:
            // learn freely. Until two windows, the minimum is still biased: no rise cap.
            let gate = if self.rotations >= SUB_WINDOWS { 1.0 } else { 0.0 };
            let rise_cap = if self.rotations >= CAP_AFTER_ROTATIONS { r.rise_cap } else { f32::INFINITY };
            let bias = crate::util::db_to_lin(MIN_BIAS_DB);
            let inv_mu = self.inv_mu;
            let mut onset = false;
            for i in 0..NR_BANDS {
                let s = b.slow[i];
                let f = b.fast[i];
                b.sub_min[i] = b.sub_min[i].min(b.floor[i] * b.floor_bias[i]);
                let smin = b.sub_min[i].min(b.hist_min[i]);

                // MCRA: speech presence from the ratio to the window minimum.
                let ind = if s > PRESENCE_RATIO * smin { 1.0 } else { 0.0 };
                let pc = if ind > b.presence[i] { r.presence_rise } else { r.presence_fall };
                b.presence[i] += (ind - b.presence[i]) * pc;

                let n = b.noise[i];
                let d = ((s - n) * r.noise * (1.0 - gate * b.presence[i])).min(n * rise_cap);
                let n = (n + d).min(smin * bias).max(NOISE_MIN);
                b.noise[i] = n;

                // Decision-directed a-priori SNR, Wiener gain with over-subtraction 1/inv_mu.
                // A sharp onset primes the estimate so the band opens within a millisecond.
                let burst = (b.punch[i] / n.max(b.base[i])).min(1e10);
                let sudden = burst > PUNCH_GAMMA;
                let gamma = if sudden { (b.punch[i] / n).max(f / n) } else { f / n }.min(1e10);
                if sudden {
                    b.xi_mem[i] = b.xi_mem[i].max(gamma);
                }
                let xi = (r.dd * b.xi_mem[i] + (1.0 - r.dd) * (gamma - 1.0).max(0.0)).max(XI_MIN);
                let xe = xi * inv_mu;
                let g = xe / (1.0 + xe);
                b.xi_mem[i] = g * g * gamma;

                // Conditional speech presence (Cohen): p = 1 / (1 + q/(1−q)·(1+ξ)·e^(−v)).
                let q = (1.0 - b.presence[i]).clamp(Q_MIN, Q_MAX);
                let v = (gamma * g).min(80.0);
                let p = 1.0 / (1.0 + q / (1.0 - q) * (1.0 + xe) * fast_exp2(-v * LOG2_E));

                let g_db = (DB20_PER_LOG2 * fast_log2(g)).max(floor_db);
                b.target[i] = p * g_db + (1.0 - p) * floor_db;

                // Any band turning to speech is an onset for the neural gating.
                let speechy = sudden || p > 0.5;
                onset |= speechy && !b.loud[i];
                b.loud[i] = speechy;
            }
            if rotate {
                let slot = self.history_pos;
                b.history[slot] = b.sub_min;
                b.sub_min = [f32::INFINITY; NR_BANDS];
                let mut m = [f32::INFINITY; NR_BANDS];
                for h in &b.history {
                    for i in 0..NR_BANDS {
                        m[i] = m[i].min(h[i]);
                    }
                }
                b.hist_min = m;
                self.history_pos = (self.history_pos + 1) % SUB_WINDOWS;
                if self.rotations < CAP_AFTER_ROTATIONS {
                    self.rotations += 1;
                }
            }
            // Spread: a strongly open band keeps its neighbours from cutting into it.
            let t = b.target;
            for i in 0..NR_BANDS {
                let lo = if i > 0 { t[i - 1] } else { f32::NEG_INFINITY };
                let hi = if i + 1 < NR_BANDS { t[i + 1] } else { f32::NEG_INFINITY };
                b.target[i] = t[i].max(lo.max(hi) - SPREAD_DB);
            }
            // Look-ahead: the analysis runs `look_ticks` ahead of the audio. A band opens as soon
            // as any target over that span opens it and closes only when the present one does.
            // The price: a click is no longer cut in its first millisecond, before the detector
            // saw it, so keyboard clicks come through 6–13 dB louder than with no delay.
            if self.look_ticks > 0 {
                self.look_ring[self.look_pos] = b.target;
                self.look_pos = (self.look_pos + 1) % self.look_ticks;
                for t in &self.look_ring[..self.look_ticks] {
                    for i in 0..NR_BANDS {
                        b.target[i] = b.target[i].max(t[i]);
                    }
                }
            }
            if onset && self.neural_on {
                // The network has not heard this yet: drop its extra cut at once.
                self.onset_pos = self.neural.position();
                b.extra_db = [0.0; NR_BANDS];
            }
        }

        // Neural hint: deepen only, and only once the network has heard past the last onset.
        let mut nn = [0.0f32; NR_BANDS];
        self.neural_used = false;
        if self.neural_on && !warming {
            self.neural.poll();
            if let Some((gains, cover)) = self.neural.fresh_gains(r.nn_stale, r.nn_lag) {
                self.neural_used = true;
                if cover.wrapping_sub(self.onset_pos) as i32 >= crate::neural::FRAME as i32 {
                    let w = self.ai * 0.01;
                    for i in 0..NR_BANDS {
                        nn[i] = (gains[i] + NN_DEAD_DB).min(0.0) * w;
                    }
                }
            }
        }

        let mut active = false;
        let mut total = 0.0;
        for i in 0..NR_BANDS {
            let t = b.target[i];
            let g = b.gain_db[i];
            if g != t {
                let d = t - g;
                let c = if d > 0.0 { r.open } else { r.close };
                b.gain_db[i] = if d.abs() < 1e-3 { t } else { g + d * c };
            }
            let g = b.gain_db[i];
            let ex_t = (nn[i] - g).min(0.0);
            let ex = b.extra_db[i];
            if ex != ex_t {
                let d = ex_t - ex;
                let c = if d < 0.0 { r.nn_attack } else { r.nn_release };
                b.extra_db[i] = if d.abs() < 1e-3 { ex_t } else { ex + d * c };
            }
            let out = (g + b.extra_db[i]).max(floor_db).min(0.0);
            // Redesigning is the costly part of a tick; steps under 0.01 dB are inaudible.
            let prev = b.out_db[i];
            if (out - prev).abs() > 0.01 || (out != prev && (out == 0.0 || out == floor_db)) {
                b.out_db[i] = out;
                let c = self.cuts.design(i, out);
                self.cuts.coefs.set(i, c);
            }
            active |= out != 0.0;
            total += out;
        }
        if self.active && !active {
            self.cuts.reset();
        }
        self.active = active;
        self.reduction_db = -total / NR_BANDS as f32;
    }
}

impl Module for Denoise {
    type Params = DenoiseParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        let sample_rate = clamp_or(sample_rate, 8_000.0, 768_000.0, 48_000.0);
        self.sample_rate = sample_rate;
        let layout = Layout::new(sample_rate);
        self.bands = Bands::new(&layout, sample_rate);
        self.cuts = Cuts::new(&layout, sample_rate);
        let rate = sample_rate / CTRL as f32;
        self.amount.set_time(AMOUNT_GLIDE_MS, rate);
        self.rates = Rates {
            open: one_pole_coef(OPEN_MS, rate),
            close: one_pole_coef(CLOSE_MS, rate),
            presence_rise: one_pole_coef(PRESENCE_RISE_MS, rate),
            presence_fall: one_pole_coef(PRESENCE_FALL_MS, rate),
            noise: one_pole_coef(NOISE_MS, rate),
            rise_cap: crate::util::db_to_lin(NOISE_RISE_DB_PER_S / rate) - 1.0,
            dd: 1.0 - one_pole_coef(DD_MS, rate),
            nn_attack: one_pole_coef(NN_ATTACK_MS, rate),
            nn_release: one_pole_coef(NN_RELEASE_MS, rate),
            nn_stale: (NN_STALE_MS * 0.001 * sample_rate) as u32,
            nn_lag: (NN_MAX_LAG_MS * 0.001 * sample_rate) as u32,
        };
        self.sub_len = ((SUB_WINDOW_MS * 0.001 * rate) as usize).max(1);
        let look = ((LOOK_MS * 0.001 * rate).ceil() as usize).max(1);
        self.look_ring = vec![[0.0; NR_BANDS]; look];
        self.look_delay = vec![0.0; look * CTRL];
        self.fade_step = 1.0 / (MODE_FADE_MS * 0.001 * sample_rate).max(1.0);
        self.clean = Spectral::new(sample_rate, spectral_size(SPECTRAL_CLEAN_MS, sample_rate));
        self.studio = Spectral::new(sample_rate, spectral_size(SPECTRAL_STUDIO_MS, sample_rate));
        self.warmup_len = ((WARMUP_MS * 0.001 * rate) as usize).max(1);
        self.update_neural_enable();
        self.reset();
    }

    fn set_params(&mut self, p: &DenoiseParams) {
        self.params = DenoiseParams {
            amount: clamp_or(p.amount, 0.0, 100.0, 0.0),
            sensitivity_db: clamp_or(p.sensitivity_db, 3.0, 24.0, 12.0),
            mode: p.mode,
        };
        // A new delay is switched in silence: the fade-out runs in the old mode first.
        self.pending = if p.mode != self.mode { Some(p.mode) } else { None };
        self.amount.set_target(self.params.amount);
        self.deep.set_amount(self.params.amount);
        // Sensitivity is the SNR at which a band is fully open, as before; 12 dB = plain Wiener.
        self.inv_mu = fast_exp2(-(self.params.sensitivity_db - 12.0) / 20.0 * std::f32::consts::LOG2_10);
    }

    fn params(&self) -> DenoiseParams {
        self.params
    }

    fn reset(&mut self) {
        self.bands.reset();
        self.cuts.reset();
        self.amount.snap();
        self.ctrl_left = CTRL;
        self.sub_ticks = 0;
        self.history_pos = 0;
        self.rotations = 0;
        self.warmup = self.warmup_len;
        if let Some(m) = self.pending.take() {
            self.mode = m;
        }
        self.fade = 1.0;
        self.apply_mode();
        self.active = false;
        self.reduction_db = 0.0;
        self.neural_used = false;
        if self.neural_on {
            self.neural.reset();
            self.onset_pos = self.neural.position();
        }
    }

    fn latency_samples(&self) -> usize {
        self.mode_latency(self.mode)
    }

    fn process(&mut self, buf: &mut [f32]) {
        if self.pending.is_none() && self.fade == 1.0 {
            self.process_mode(buf);
            return;
        }
        // Fade out in the old mode, switch at silence, fade back in.
        let mut i = 0;
        while i < buf.len() {
            let n = (buf.len() - i).min(64);
            let seg = &mut buf[i..i + n];
            self.process_mode(seg);
            for x in seg.iter_mut() {
                self.fade = if self.pending.is_some() { (self.fade - self.fade_step).max(0.0) } else { (self.fade + self.fade_step).min(1.0) };
                *x *= self.fade;
            }
            if self.fade == 0.0 {
                if let Some(m) = self.pending.take() {
                    self.mode = m;
                    self.apply_mode();
                }
            }
            i += n;
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        self.reduction_db
    }
}

impl Denoise {
    fn mode_latency(&self, mode: NrMode) -> usize {
        denoise_latency_samples(mode, self.sample_rate)
    }

    /// Takes the mode in `self.mode` into use, with its delay lines cleared.
    fn apply_mode(&mut self) {
        self.look_ticks = if self.mode == NrMode::Lookahead { self.look_ring.len() } else { 0 };
        self.look_ring.iter_mut().for_each(|t| *t = [0.0; NR_BANDS]);
        self.look_pos = 0;
        self.look_delay.iter_mut().for_each(|v| *v = 0.0);
        self.delay_pos = 0;
        let mode = self.effective(self.mode);
        match mode {
            NrMode::Clean => self.clean.reset(),
            NrMode::Studio => self.studio.reset(),
            NrMode::Neural => self.deep.reset(),
            _ => {}
        }
        self.deep.set_enabled(mode == NrMode::Neural);
        self.deep_db = [0.0; NR_BANDS];
    }

    fn process_mode(&mut self, buf: &mut [f32]) {
        match self.effective(self.mode) {
            NrMode::Neural => {
                self.deep.process(buf);
                self.reduction_db = self.deep.reduction_db();
                self.deep_db = [self.reduction_db; NR_BANDS];
                self.neural_used = false;
            }
            NrMode::Clean | NrMode::Studio => self.process_spectral(buf),
            NrMode::Instant | NrMode::Lookahead => self.process_bank(buf),
        }
    }

    fn process_spectral(&mut self, buf: &mut [f32]) {
        let mut nn = [0.0f32; NR_BANDS];
        let mut use_nn = false;
        if self.neural_on {
            self.neural.push(buf);
            self.neural.poll();
            if let Some((gains, _)) = self.neural.fresh_gains(self.rates.nn_stale, self.rates.nn_lag) {
                let w = self.ai * 0.01;
                for i in 0..NR_BANDS {
                    nn[i] = (gains[i] + NN_DEAD_DB).min(0.0) * w;
                }
                use_nn = true;
            }
        }
        self.neural_used = use_nn;
        let floor_db = -self.params.amount * 0.01 * MAX_REDUCTION_DB;
        let nn = if use_nn { Some(&nn) } else { None };
        let s = if self.mode == NrMode::Clean { &mut self.clean } else { &mut self.studio };
        s.process(buf, floor_db, self.inv_mu, nn);
        self.reduction_db = s.reduction_db();
    }

    fn process_bank(&mut self, buf: &mut [f32]) {
        let mut i = 0;
        while i < buf.len() {
            let n = self.ctrl_left.min(buf.len() - i);
            let chunk = &mut buf[i..i + n];
            if self.neural_on {
                self.neural.push(chunk);
            }
            let active = self.active;
            let look = self.look_ticks * CTRL;
            let b = &mut self.bands;
            let c = &mut self.cuts;
            for x in chunk.iter_mut() {
                let input = *x;
                for k in 0..NR_BANDS {
                    let y = b.det.b0[k] * input + b.dz1[k];
                    b.dz1[k] = b.det.b1[k] * input - b.det.a1[k] * y + b.dz2[k];
                    b.dz2[k] = b.det.b2[k] * input - b.det.a2[k] * y;
                    let p = y * y;
                    let cf = if p > b.fast[k] { b.fast_c[k] } else { b.fast_rc[k] };
                    b.fast[k] += (p - b.fast[k]) * cf;
                    let cp = if p > b.punch[k] { b.punch_a } else { b.punch_r };
                    b.punch[k] += (p - b.punch[k]) * cp;
                    b.base[k] += (p - b.base[k]) * b.base_c;
                    b.slow[k] += (p - b.slow[k]) * b.slow_c[k];
                    b.floor[k] += (p - b.floor[k]) * b.floor_c[k];
                }
                let audio = if look > 0 {
                    let d = &mut self.look_delay;
                    let out = d[self.delay_pos];
                    d[self.delay_pos] = input;
                    self.delay_pos = if self.delay_pos + 1 == look { 0 } else { self.delay_pos + 1 };
                    out
                } else {
                    input
                };
                *x = audio;
                if active {
                    let mut y = audio;
                    for k in 0..NR_BANDS {
                        let out = c.coefs.b0[k] * y + c.z1[k];
                        c.z1[k] = c.coefs.b1[k] * y - c.coefs.a1[k] * out + c.z2[k];
                        c.z2[k] = c.coefs.b2[k] * y - c.coefs.a2[k] * out;
                        y = out;
                    }
                    *x = y;
                }
            }
            i += n;
            self.ctrl_left -= n;
            if self.ctrl_left == 0 {
                self.ctrl_left = CTRL;
                self.control();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    /// Feeds `x` at about `speed` times real time so the worker can keep up.
    fn paced(d: &mut Denoise, x: &mut [f32], speed: f64, mut each: impl FnMut(&Denoise)) {
        let t0 = Instant::now();
        for (k, c) in x.chunks_mut(480).enumerate() {
            d.process(c);
            each(d);
            let due = Duration::from_secs_f64((k + 1) as f64 * 0.01 / speed);
            if let Some(wait) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }

    #[test]
    fn fast_math_is_accurate() {
        for i in 1..2000 {
            let x = i as f32 * 0.37e-3 * (i as f32).powi(2);
            assert!((fast_log2(x) - x.log2()).abs() < 2e-5, "log2 {x}");
        }
        for i in -1000..1000 {
            let x = i as f32 * 0.05;
            let rel = (fast_exp2(x) - x.exp2()).abs() / x.exp2();
            assert!(rel < 5e-6, "exp2 {x}: {rel}");
        }
    }

    #[test]
    fn uniform_cut_reaches_its_depth_at_the_centres() {
        let sr = 48_000.0;
        let layout = Layout::new(sr);
        let cuts = Cuts::new(&layout, sr);
        for depth in [-7.0f32, -10.0, -25.0, -40.0] {
            let coefs: Vec<Coefs> = (0..NR_BANDS).map(|b| cuts.design(b, depth)).collect();
            for b in 0..NR_BANDS {
                let w = 2.0 * std::f64::consts::PI * layout.calibration_hz(b, sr) as f64 / sr as f64;
                let total: f64 = coefs.iter().map(|c| response_db(c, w)).sum();
                let err = total - depth as f64;
                let tol = if b <= 1 || b >= NR_BANDS - 2 { 2.0 } else { 1.0 };
                assert!(err.abs() < tol, "{depth} dB, band {b} at {} Hz: {total:.1} dB", layout.center[b]);
            }
        }
    }

    /// Needs the network at full speed (it is not optimised in debug builds).
    #[test]
    #[cfg_attr(debug_assertions, ignore)]
    fn neural_falls_back_when_the_worker_stalls() {
        let mut d = Denoise::new(48_000.0);
        d.set_params(&DenoiseParams { amount: 100.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
        d.set_ai_amount(100.0);
        d.reset();
        let mut x = noise(3 * 48_000, 0.02, 5);
        let mut seen = 0;
        paced(&mut d, &mut x[..48_000], 3.0, |d| seen += d.neural_active() as usize);
        assert!(seen > 20, "neural gains never arrived ({seen} blocks)");
        d.neural.set_stall(true);
        let mut late = Vec::new();
        paced(&mut d, &mut x[48_000..], 3.0, |d| late.push(d.neural_active()));
        // 100 ms after the stall the hint is dropped and the extra cut is gone.
        assert!(late[20..].iter().all(|a| !a), "still using stale neural gains");
        assert!(d.bands.extra_db.iter().all(|&e| e == 0.0), "{:?}", d.bands.extra_db);
        d.neural.set_stall(false);
    }

    #[test]
    fn neural_is_off_at_other_rates_and_by_default() {
        let x = noise(48_000, 0.02, 9);
        let render = |sr: f32, ai: f32| {
            let mut d = Denoise::new(sr);
            d.set_params(&DenoiseParams { amount: 100.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
            d.set_ai_amount(ai);
            d.reset();
            let mut y = x.clone();
            for c in y.chunks_mut(128) {
                d.process(c);
                assert!(!d.neural_active());
            }
            y
        };
        assert_eq!(render(44_100.0, 100.0), render(44_100.0, 0.0));
        assert!(!Denoise::new(48_000.0).neural_on);
    }
}
