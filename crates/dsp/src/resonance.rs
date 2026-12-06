use crate::util::{bandpass, db_to_amp40, one_pole_coef, peaking_amp, power_to_db, Angle, Biquad, Smoother};
use crate::Module;

pub const RES_BANDS: usize = 6;
const CTRL: usize = 16;
const GLIDE_MS: f32 = 25.0;
/// The detector averages over a few periods of its own bandwidth: narrow low bands need longer
/// to tell a steady resonance from noise that happens to land there.
const ENV_PERIODS: f32 = 3.0;
const ENV_MIN_MS: f32 = 5.0;
const ENV_MAX_MS: f32 = 60.0;
const MAX_DEPTH_DB: f32 = 24.0;
const MIN_Q: f32 = 1.0;
const MAX_Q: f32 = 20.0;
const MIN_HZ: f32 = 40.0;
const MAX_HZ: f32 = 18_000.0;
/// The reference band is this many times wider than the detector band.
const WIDE: f32 = 4.0;
/// For a flat spectrum the narrow band holds 1/(WIDE-1) of what lies around it.
const FLAT_DB: f32 = 4.771_212_5;
/// Cut grows from nothing at the threshold to full depth this many dB above it.
const RAMP_DB: f32 = 9.0;
/// Bands quieter than this are left alone, whatever their shape.
const SILENT_DB: f32 = -72.0;
const COEF_EPS_DB: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResBand {
    pub enabled: bool,
    pub freq_hz: f32,
    pub q: f32,
}

pub const DEFAULT_RES_FREQS: [f32; RES_BANDS] = [250.0, 450.0, 800.0, 1500.0, 2800.0, 4500.0];

/// Dynamic narrow cuts: each enabled band dips only while its frequency sticks out of
/// its neighbourhood by more than the sensitivity threshold, up to `depth_db`.
/// `sensitivity` and `speed` are 0…1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResonanceParams {
    pub depth_db: f32,
    pub sensitivity: f32,
    pub speed: f32,
    pub bands: [ResBand; RES_BANDS],
}

impl Default for ResonanceParams {
    fn default() -> Self {
        Self {
            depth_db: 6.0,
            sensitivity: 0.5,
            speed: 0.5,
            bands: std::array::from_fn(|i| ResBand { enabled: false, freq_hz: DEFAULT_RES_FREQS[i], q: 6.0 }),
        }
    }
}

#[derive(Clone, Copy)]
struct BandState {
    enabled: bool,
    q: f32,
    log_f: Smoother,
    narrow: Biquad,
    wide: Biquad,
    cut: Biquad,
    n_pow: f32,
    w_pow: f32,
    env: f32,
    cos: f64,
    alpha: f64,
    target_db: f32,
    cut_db: f32,
    applied_db: f32,
    running: bool,
}

impl Default for BandState {
    fn default() -> Self {
        Self {
            enabled: false,
            q: 6.0,
            log_f: Smoother::new(1000f32.log2()),
            narrow: Biquad::default(),
            wide: Biquad::default(),
            cut: Biquad::default(),
            n_pow: 0.0,
            w_pow: 0.0,
            env: 1.0,
            cos: 1.0,
            alpha: 0.0,
            target_db: 0.0,
            cut_db: 0.0,
            applied_db: 0.0,
            running: false,
        }
    }
}

pub struct Resonance {
    params: ResonanceParams,
    sample_rate: f32,
    bands: [BandState; RES_BANDS],
    attack: f32,
    release: f32,
    threshold_db: f32,
    left: usize,
}

impl Resonance {
    pub fn new(sample_rate: f32) -> Self {
        let mut r = Self {
            params: ResonanceParams::default(),
            sample_rate,
            bands: [BandState::default(); RES_BANDS],
            attack: 1.0,
            release: 1.0,
            threshold_db: 7.5,
            left: CTRL,
        };
        let p = r.params;
        r.set_params(&p);
        r.set_sample_rate(sample_rate);
        r
    }

    /// Current cut of every band in dB (positive), zero for bands that are off.
    pub fn band_gain_reduction_db(&self) -> [f32; RES_BANDS] {
        std::array::from_fn(|i| self.bands[i].applied_db)
    }

    fn top_hz(&self) -> f32 {
        MAX_HZ.min(self.sample_rate * 0.45)
    }

    fn design(&mut self, i: usize) {
        let sr = self.sample_rate;
        let b = &mut self.bands[i];
        let f = b.log_f.value().exp2();
        let a = Angle::new(sr, f);
        b.cos = a.cos;
        b.alpha = a.alpha(b.q);
        let env_ms = (ENV_PERIODS * 1000.0 * b.q / f).clamp(ENV_MIN_MS, ENV_MAX_MS);
        b.env = one_pole_coef(env_ms, sr);
        b.narrow.set(bandpass(a, b.q));
        b.wide.set(bandpass(a, (b.q / WIDE).max(0.25)));
        b.cut.set(peaking_amp(b.cos, b.alpha, db_to_amp40(-b.applied_db)));
    }

    fn times(&mut self) {
        let ctrl_rate = self.sample_rate / CTRL as f32;
        let s = self.params.speed;
        let att_ms = 40.0 * (3.0f32 / 40.0).powf(s);
        let rel_ms = 400.0 * (40.0f32 / 400.0).powf(s);
        self.attack = one_pole_coef(att_ms, ctrl_rate);
        self.release = one_pole_coef(rel_ms, ctrl_rate);
        self.threshold_db = 12.0 - 9.0 * self.params.sensitivity;
    }

    fn update(&mut self) {
        let depth = self.params.depth_db;
        let thr = self.threshold_db;
        for i in 0..RES_BANDS {
            let gliding = {
                let b = &mut self.bands[i];
                let before = b.log_f.value();
                for _ in 0..CTRL {
                    b.log_f.next();
                }
                b.log_f.value() != before
            };
            let b = &mut self.bands[i];
            b.target_db = if b.enabled {
                let n = b.n_pow;
                let skirt = (b.w_pow - n).max(b.w_pow * 0.02).max(1e-24);
                let excess = power_to_db(n / skirt) + FLAT_DB;
                if power_to_db(n) > SILENT_DB {
                    ((excess - thr) / RAMP_DB).clamp(0.0, 1.0) * depth
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let coef = if b.target_db > b.cut_db { self.attack } else { self.release };
            b.cut_db += (b.target_db - b.cut_db) * coef;
            if b.cut_db < 0.01 && b.target_db == 0.0 {
                b.cut_db = 0.0;
            }
            let moved = (b.cut_db - b.applied_db).abs() > COEF_EPS_DB || (b.cut_db == 0.0 && b.applied_db != 0.0);
            if moved {
                b.applied_db = b.cut_db;
            }
            let run = b.enabled || b.applied_db > 0.0;
            if !run && b.running {
                b.narrow.reset();
                b.wide.reset();
                b.cut.reset();
                b.n_pow = 0.0;
                b.w_pow = 0.0;
            }
            b.running = run;
            if gliding {
                self.design(i);
            } else if moved {
                let b = &mut self.bands[i];
                b.cut.set(peaking_amp(b.cos, b.alpha, db_to_amp40(-b.applied_db)));
            }
        }
    }
}

impl Module for Resonance {
    type Params = ResonanceParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        let top = self.top_hz();
        for i in 0..RES_BANDS {
            let b = &mut self.bands[i];
            b.log_f.set_time(GLIDE_MS, self.sample_rate);
            b.log_f.set_target(self.params.bands[i].freq_hz.clamp(MIN_HZ, top).log2());
        }
        self.times();
        self.reset();
    }

    fn set_params(&mut self, p: &ResonanceParams) {
        let top = self.top_hz();
        let d = ResonanceParams::default();
        let fin = |v: f32, dv: f32| if v.is_finite() { v } else { dv };
        let mut next = ResonanceParams {
            depth_db: fin(p.depth_db, d.depth_db).clamp(0.0, MAX_DEPTH_DB),
            sensitivity: fin(p.sensitivity, d.sensitivity).clamp(0.0, 1.0),
            speed: fin(p.speed, d.speed).clamp(0.0, 1.0),
            bands: d.bands,
        };
        for i in 0..RES_BANDS {
            let src = p.bands[i];
            next.bands[i] = ResBand {
                enabled: src.enabled,
                freq_hz: fin(src.freq_hz, d.bands[i].freq_hz).clamp(MIN_HZ, MAX_HZ),
                q: fin(src.q, d.bands[i].q).clamp(MIN_Q, MAX_Q),
            };
        }
        self.params = next;
        self.times();
        for i in 0..RES_BANDS {
            let nb = next.bands[i];
            self.bands[i].enabled = nb.enabled;
            self.bands[i].log_f.set_target(nb.freq_hz.min(top).log2());
            if nb.q != self.bands[i].q {
                self.bands[i].q = nb.q;
                self.design(i);
            }
        }
    }

    fn params(&self) -> ResonanceParams {
        self.params
    }

    fn reset(&mut self) {
        for i in 0..RES_BANDS {
            let b = &mut self.bands[i];
            b.log_f.snap();
            b.narrow.reset();
            b.wide.reset();
            b.cut.reset();
            b.n_pow = 0.0;
            b.w_pow = 0.0;
            b.target_db = 0.0;
            b.cut_db = 0.0;
            b.applied_db = 0.0;
            b.running = b.enabled;
            self.design(i);
        }
        self.left = CTRL;
    }

    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let dry = *x;
            let mut y = dry;
            for b in self.bands.iter_mut() {
                if !b.running {
                    continue;
                }
                let n = b.narrow.tick(dry);
                let w = b.wide.tick(dry);
                b.n_pow += (n * n - b.n_pow) * b.env;
                b.w_pow += (w * w - b.w_pow) * b.env;
                y = b.cut.tick(y);
            }
            *x = y;
            self.left -= 1;
            if self.left == 0 {
                self.left = CTRL;
                self.update();
            }
        }
        for b in self.bands.iter_mut() {
            b.narrow.flush();
            b.wide.flush();
            b.cut.flush();
            if b.w_pow < 1e-24 {
                b.n_pow = 0.0;
                b.w_pow = 0.0;
            }
        }
    }

    fn gain_reduction_db(&self) -> f32 {
        self.bands.iter().fold(0.0, |m, b| m.max(b.applied_db))
    }
}
