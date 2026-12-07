use crate::util::{clamp_or, db_to_lin, flush, highpass, one_pole_coef, power_to_db, Angle, Biquad, Smoother};
use crate::Module;

const GLIDE_MS: f32 = 20.0;
/// Level detector: a held peak blended half and half (in dB) with an RMS level scaled
/// to read the same as the peak on a sine, so the static curve is unchanged for steady
/// tones while short spikes in speech push the gain less than sustained loudness does.
const RMS_MS: f32 = 10.0;
/// Covers the gap between waveform peaks down to about 80 Hz, so low voices
/// do not make the gain ripple at twice their pitch.
const PEAK_HOLD_MS: f32 = 6.0;
const PEAK_DECAY_MS: f32 = 15.0;
/// Program-dependent release: a short burst recovers at half the set release; once the
/// reduction has lasted a while a slower tail takes over, as an optical cell does.
const FAST_RELEASE: f32 = 0.5;
const SLOW_RELEASE: f32 = 3.0;
const CHARGE_MS: f32 = 250.0;
/// At full auto release: snappier recovery after short peaks, a longer optical-style tail
/// once the reduction has lasted (LA-2A: ~60 ms for the first half, seconds for the rest).
const FAST_RELEASE_MAX: f32 = 0.25;
const SLOW_RELEASE_MAX: f32 = 8.0;
const CHARGE_MAX_MS: f32 = 500.0;
const SC_HPF_MIN_HZ: f32 = 20.0;
const SC_HPF_MAX_HZ: f32 = 300.0;
/// 24 dB/oct Butterworth: rumble at 80 Hz drops ~8 dB with the corner at 100 Hz while a
/// 120 Hz voice fundamental loses under 1 dB.
const BUTTERWORTH4_Q: [f32; 2] = [0.541_196_1, 1.306_563];

/// Two allpass chains whose outputs stay 90° apart from ~20 Hz to ~22 kHz at 48 kHz
/// (O. Niemitalo's 8-coefficient Hilbert pair; coefficients are a, sections use a²).
const HILBERT_A: [f32; 4] = [0.692_387_8, 0.936_065_4, 0.988_229_5, 0.998_748_8];
const HILBERT_B: [f32; 4] = [0.402_192_1, 0.856_171_1, 0.972_291, 0.995_288_5];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub knee_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub mix: f32,
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 3.0,
            knee_db: 6.0,
            attack_ms: 5.0,
            release_ms: 120.0,
            makeup_db: 0.0,
            mix: 1.0,
        }
    }
}

/// Settings that change the sound of existing presets, kept apart from `CompressorParams`
/// so its literals stay valid. The defaults reproduce the earlier behaviour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressorOptions {
    /// Program-dependent release, 0–100 %. 0: one plain release; 50: the two-stage release
    /// used so far (short peaks recover at half the release, long stretches at three times
    /// it); 100: faster after peaks and a longer tail after sustained loudness.
    pub auto_release: f32,
    /// Corner of a 24 dB/oct high-pass in front of the detector, Hz (20–300); 0 = off.
    /// Plosives and rumble then stop pumping the voice; the audio itself is not filtered.
    pub sidechain_hpf_hz: f32,
}

impl Default for CompressorOptions {
    fn default() -> Self {
        Self { auto_release: 50.0, sidechain_hpf_hz: 0.0 }
    }
}

#[derive(Clone, Copy, Default)]
struct Allpass2 {
    c: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Allpass2 {
    /// (c − z⁻²) / (1 − c·z⁻²)
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.c * (x + self.y2) - self.x2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    fn flush(&mut self) {
        self.x1 = flush(self.x1);
        self.x2 = flush(self.x2);
        self.y1 = flush(self.y1);
        self.y2 = flush(self.y2);
    }
}

/// Squared envelope of the analytic signal: p² + q² of the Hilbert pair. On a sine it is
/// flat at amplitude², where |x| dips to zero twice a cycle — the dips are what made the
/// gain ripple (and distort) on low notes.
#[derive(Clone, Copy, Default)]
pub(crate) struct Quadrature {
    a: [Allpass2; 4],
    b: [Allpass2; 4],
    delayed: f32,
}

impl Quadrature {
    pub(crate) fn new() -> Self {
        let mut q = Self::default();
        for (s, &c) in q.a.iter_mut().zip(HILBERT_A.iter()) {
            s.c = c * c;
        }
        for (s, &c) in q.b.iter_mut().zip(HILBERT_B.iter()) {
            s.c = c * c;
        }
        q
    }

    #[inline]
    pub(crate) fn tick(&mut self, x: f32) -> f32 {
        let p = self.a.iter_mut().fold(x, |v, s| s.tick(v));
        let q = self.b.iter_mut().fold(x, |v, s| s.tick(v));
        let pd = self.delayed;
        self.delayed = p;
        pd * pd + q * q
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }

    pub(crate) fn flush(&mut self) {
        self.a.iter_mut().chain(self.b.iter_mut()).for_each(Allpass2::flush);
        self.delayed = flush(self.delayed);
    }
}

pub struct Compressor {
    params: CompressorParams,
    options: CompressorOptions,
    sample_rate: f32,
    attack: f32,
    release: f32,
    slow_release: f32,
    slow_weight: f32,
    charge: f32,
    rms_coef: f32,
    peak_decay: f32,
    hold_len: u32,
    peak: f32,
    hold_left: u32,
    mean_sq: f32,
    fast_gr: f32,
    slow_gr: f32,
    gr_db: f32,
    quad: Quadrature,
    sc_hpf: [Biquad; 2],
    makeup: Smoother,
    mix: Smoother,
}

/// Static curve with a quadratic soft knee (Giannoulis, Massberg & Reiss 2012): reduction
/// in dB for a level in dB.
#[inline]
pub(crate) fn static_reduction(level_db: f32, threshold: f32, knee: f32, slope: f32) -> f32 {
    let over = level_db - threshold;
    if 2.0 * over <= -knee {
        0.0
    } else if knee > 0.0 && 2.0 * over.abs() <= knee {
        let k = over + knee * 0.5;
        slope * k * k / (2.0 * knee)
    } else {
        over * slope
    }
}

impl Compressor {
    pub fn new(sample_rate: f32) -> Self {
        let params = CompressorParams::default();
        let mut c = Self {
            params,
            options: CompressorOptions::default(),
            sample_rate,
            attack: 1.0,
            release: 1.0,
            slow_release: 1.0,
            slow_weight: 1.0,
            charge: 1.0,
            rms_coef: 1.0,
            peak_decay: 0.0,
            hold_len: 0,
            peak: 0.0,
            hold_left: 0,
            mean_sq: 0.0,
            fast_gr: 0.0,
            slow_gr: 0.0,
            gr_db: 0.0,
            quad: Quadrature::new(),
            sc_hpf: [Biquad::default(); 2],
            makeup: Smoother::new(params.makeup_db),
            mix: Smoother::new(params.mix),
        };
        c.set_sample_rate(sample_rate);
        c
    }

    pub fn options(&self) -> CompressorOptions {
        self.options
    }

    /// Safe on the audio thread: no allocation, the gain carries on smoothly.
    pub fn set_options(&mut self, o: &CompressorOptions) {
        let d = CompressorOptions::default();
        let hpf = if o.sidechain_hpf_hz.is_finite() && o.sidechain_hpf_hz > 0.0 {
            o.sidechain_hpf_hz.clamp(SC_HPF_MIN_HZ, SC_HPF_MAX_HZ)
        } else {
            0.0
        };
        let was_on = self.options.sidechain_hpf_hz > 0.0;
        self.options = CompressorOptions { auto_release: clamp_or(o.auto_release, 0.0, 100.0, d.auto_release), sidechain_hpf_hz: hpf };
        if hpf > 0.0 && !was_on {
            self.sc_hpf.iter_mut().for_each(Biquad::reset);
        }
        self.update();
    }

    fn update(&mut self) {
        let sr = self.sample_rate;
        // 0..50 %: fades the slow stage in and the fast one from 1× to 0.5× of the release;
        // 50..100 %: spreads the two stages further apart.
        let a = self.options.auto_release / 100.0;
        let (fast, slow, charge, weight) = if a <= 0.5 {
            let t = a * 2.0;
            (1.0 + (FAST_RELEASE - 1.0) * t, SLOW_RELEASE, CHARGE_MS, t)
        } else {
            let t = a * 2.0 - 1.0;
            (
                FAST_RELEASE + (FAST_RELEASE_MAX - FAST_RELEASE) * t,
                SLOW_RELEASE + (SLOW_RELEASE_MAX - SLOW_RELEASE) * t,
                CHARGE_MS + (CHARGE_MAX_MS - CHARGE_MS) * t,
                1.0,
            )
        };
        self.attack = one_pole_coef(self.params.attack_ms, sr);
        self.release = one_pole_coef(self.params.release_ms * fast, sr);
        self.slow_release = one_pole_coef(self.params.release_ms * slow, sr);
        self.charge = one_pole_coef(charge, sr);
        self.slow_weight = weight;
        if self.options.sidechain_hpf_hz > 0.0 {
            let hz = self.options.sidechain_hpf_hz.min(sr * 0.25);
            let a = Angle::new(sr, hz);
            for (f, q) in self.sc_hpf.iter_mut().zip(BUTTERWORTH4_Q) {
                f.set(highpass(a, q));
            }
        }
    }
}

impl Module for Compressor {
    type Params = CompressorParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.makeup.set_time(GLIDE_MS, sample_rate);
        self.mix.set_time(GLIDE_MS, sample_rate);
        self.rms_coef = one_pole_coef(RMS_MS, sample_rate);
        self.peak_decay = (-1000.0 / (PEAK_DECAY_MS * sample_rate)).exp();
        self.hold_len = (PEAK_HOLD_MS * 0.001 * sample_rate) as u32;
        self.update();
        self.reset();
    }

    fn set_params(&mut self, p: &CompressorParams) {
        let d = CompressorParams::default();
        self.params = CompressorParams {
            threshold_db: clamp_or(p.threshold_db, -60.0, 0.0, d.threshold_db),
            ratio: clamp_or(p.ratio, 1.0, 30.0, d.ratio),
            knee_db: clamp_or(p.knee_db, 0.0, 24.0, d.knee_db),
            attack_ms: clamp_or(p.attack_ms, 0.05, 200.0, d.attack_ms),
            release_ms: clamp_or(p.release_ms, 5.0, 2000.0, d.release_ms),
            makeup_db: clamp_or(p.makeup_db, -12.0, 24.0, d.makeup_db),
            mix: clamp_or(p.mix, 0.0, 1.0, d.mix),
        };
        self.makeup.set_target(self.params.makeup_db);
        self.mix.set_target(self.params.mix);
        self.update();
    }

    fn params(&self) -> CompressorParams {
        self.params
    }

    fn reset(&mut self) {
        self.peak = 0.0;
        self.hold_left = 0;
        self.mean_sq = 0.0;
        self.fast_gr = 0.0;
        self.slow_gr = 0.0;
        self.gr_db = 0.0;
        self.quad.reset();
        self.sc_hpf.iter_mut().for_each(Biquad::reset);
        self.makeup.snap();
        self.mix.snap();
    }

    fn process(&mut self, buf: &mut [f32]) {
        let p = self.params;
        let slope = 1.0 - 1.0 / p.ratio;
        let knee = p.knee_db;
        let quiet = db_to_lin(p.threshold_db - knee * 0.5);
        let quiet4 = quiet * quiet * quiet * quiet;
        let hpf = self.options.sidechain_hpf_hz > 0.0;
        let slow_weight = self.slow_weight;
        let mut gain = db_to_lin(self.makeup.value() - self.gr_db);
        for x in buf.iter_mut() {
            let raw = if x.is_finite() { *x } else { 0.0 };
            let s = if hpf {
                let v = self.sc_hpf[0].tick(raw);
                self.sc_hpf[1].tick(v)
            } else {
                raw
            };
            let env2 = self.quad.tick(s);
            let a = s.abs();
            if a >= self.peak {
                self.peak = a;
                self.hold_left = self.hold_len;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                // Past the hold the peak only falls as far as the analytic envelope says
                // the level fell, so on notes below ~80 Hz (gaps longer than the hold) it
                // no longer sags between waveform peaks. It never rises above the last
                // waveform peak, so the reading on voice is the same as before.
                self.peak = (self.peak * self.peak_decay).max(self.peak.min(env2.sqrt()));
            }
            // Half the analytic power equals the signal's power on average, without the
            // ripple at twice the frequency that squaring the waveform has.
            self.mean_sq += (0.5 * env2 - self.mean_sq) * self.rms_coef;
            if !self.mean_sq.is_finite() || !self.peak.is_finite() {
                self.mean_sq = 0.0;
                self.peak = 0.0;
                self.quad.reset();
                self.sc_hpf.iter_mut().for_each(Biquad::reset);
            }
            // Fourth power of the blended level: peak² · (√2 · rms)².
            let level4 = 2.0 * self.peak * self.peak * self.mean_sq;
            let target = if level4 > quiet4 {
                static_reduction(0.5 * power_to_db(level4), p.threshold_db, knee, slope)
            } else {
                0.0
            };

            // Decoupled log-domain peak detector (Giannoulis et al. 2012): the release
            // stage jumps up at once and decays; the attack stage smooths it both ways.
            self.fast_gr = if target >= self.fast_gr {
                target
            } else {
                self.fast_gr + (target - self.fast_gr) * self.release
            };
            // The slow part charges only while the signal is actually over the curve.
            let c = if target > self.slow_gr { self.charge } else { self.slow_release };
            self.slow_gr += (target - self.slow_gr) * c;
            if self.fast_gr < 1e-6 {
                self.fast_gr = 0.0;
            }
            if self.slow_gr < 1e-6 {
                self.slow_gr = 0.0;
            }
            let wanted = self.fast_gr.max(self.slow_gr * slow_weight);

            let makeup_settled = self.makeup.is_settled();
            let makeup = self.makeup.next();
            if wanted != self.gr_db {
                self.gr_db += (wanted - self.gr_db) * self.attack;
                if (wanted - self.gr_db).abs() < 1e-6 {
                    self.gr_db = wanted;
                }
                gain = db_to_lin(makeup - self.gr_db);
            } else if !makeup_settled {
                gain = db_to_lin(makeup - self.gr_db);
            }
            let mix = self.mix.next();
            let dry = *x;
            *x = dry + (dry * gain - dry) * mix;
        }
        self.peak = flush(self.peak);
        self.mean_sq = flush(self.mean_sq);
        self.fast_gr = flush(self.fast_gr);
        self.slow_gr = flush(self.slow_gr);
        self.quad.flush();
        self.sc_hpf.iter_mut().for_each(Biquad::flush);
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Peak-to-peak ripple (dB) of the analytic envelope on a steady sine.
    fn ripple(freq: f32, sr: f32) -> f32 {
        let mut q = Quadrature::new();
        let n = (sr * 0.5) as usize;
        let (mut lo, mut hi) = (f32::MAX, 0.0f32);
        for i in 0..n {
            let x = (std::f32::consts::TAU * freq * i as f32 / sr).sin();
            let e = q.tick(x).sqrt();
            if i > n / 2 {
                lo = lo.min(e);
                hi = hi.max(e);
            }
        }
        20.0 * (hi / lo).log10()
    }

    #[test]
    fn analytic_envelope_is_flat_from_bass_to_treble() {
        for f in [30.0, 60.0, 100.0, 1000.0, 5000.0, 15000.0] {
            let r = ripple(f, 48_000.0);
            eprintln!("quadrature envelope ripple at {f} Hz: {r:.4} dB");
            assert!(r < 0.2, "{f} Hz: ripple {r} dB");
        }
    }
}
