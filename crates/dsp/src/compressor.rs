use crate::util::{clamp_or, db_to_lin, flush, one_pole_coef, power_to_db, Smoother};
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

pub struct Compressor {
    params: CompressorParams,
    sample_rate: f32,
    attack: f32,
    release: f32,
    slow_release: f32,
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
    makeup: Smoother,
    mix: Smoother,
}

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
            sample_rate,
            attack: 1.0,
            release: 1.0,
            slow_release: 1.0,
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
            makeup: Smoother::new(params.makeup_db),
            mix: Smoother::new(params.mix),
        };
        c.set_sample_rate(sample_rate);
        c
    }

    fn update(&mut self) {
        let sr = self.sample_rate;
        self.attack = one_pole_coef(self.params.attack_ms, sr);
        self.release = one_pole_coef(self.params.release_ms * FAST_RELEASE, sr);
        self.slow_release = one_pole_coef(self.params.release_ms * SLOW_RELEASE, sr);
    }
}

impl Module for Compressor {
    type Params = CompressorParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.makeup.set_time(GLIDE_MS, sample_rate);
        self.mix.set_time(GLIDE_MS, sample_rate);
        self.charge = one_pole_coef(CHARGE_MS, sample_rate);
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
        self.makeup.snap();
        self.mix.snap();
    }

    fn process(&mut self, buf: &mut [f32]) {
        let p = self.params;
        let slope = 1.0 - 1.0 / p.ratio;
        let knee = p.knee_db;
        let quiet = db_to_lin(p.threshold_db - knee * 0.5);
        let quiet4 = quiet * quiet * quiet * quiet;
        let mut gain = db_to_lin(self.makeup.value() - self.gr_db);
        for x in buf.iter_mut() {
            let a = if x.is_finite() { x.abs() } else { 0.0 };
            if a >= self.peak {
                self.peak = a;
                self.hold_left = self.hold_len;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.peak *= self.peak_decay;
            }
            self.mean_sq += (a * a - self.mean_sq) * self.rms_coef;
            if !self.mean_sq.is_finite() {
                self.mean_sq = 0.0;
            }
            // Fourth power of the blended level: peak² · (√2 · rms)².
            let level4 = 2.0 * self.peak * self.peak * self.mean_sq;
            let target = if level4 > quiet4 {
                static_reduction(0.5 * power_to_db(level4), p.threshold_db, knee, slope)
            } else {
                0.0
            };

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
            let wanted = self.fast_gr.max(self.slow_gr);

            let makeup_settled = self.makeup.is_settled();
            let makeup = self.makeup.next();
            if wanted != self.gr_db {
                self.gr_db = if wanted > self.gr_db {
                    self.gr_db + (wanted - self.gr_db) * self.attack
                } else {
                    wanted
                };
                if self.gr_db < 1e-6 {
                    self.gr_db = 0.0;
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
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr_db
    }
}
