use crate::util::{
    bandpass, db_to_amp40, one_pole_coef, peaking_amp_64, power_to_db, Angle, Biquad, Smoother, TptBiquad, TptCoefs,
};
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

// Automatic ring finder (control path only; the audio path stays zero-latency notches).
/// Analysis window length; long enough to resolve 12 Hz at 48 kHz and to blur a moving pitch.
const AUTO_WINDOW_S: f32 = 0.08;
const AUTO_MIN_HZ: f32 = 60.0;
const AUTO_MAX_HZ: f32 = 12_000.0;
/// Q of a notch placed by the finder: narrow enough to spare the voice around a ring.
const AUTO_Q: f32 = 8.0;
/// A peak must stand this far (average dB) above its neighbourhood to take a band…
/// (a synthetic voice without rings stays below 3 dB, a Q 10 ring of +12 dB scores 6–8 dB)
const AUTO_ON_DB: f32 = 7.5;
/// …less this much per unit of sensitivity…
const AUTO_SENS_DB: f32 = 5.0;
/// …and keeps it until it falls this far below the take-over level.
const AUTO_HYST_DB: f32 = 2.0;
/// Persistence: average over 2.5 s at speed 0, 1 s at speed 1.
const AUTO_SLOW_S: f32 = 2.5;
const AUTO_FAST_S: f32 = 1.0;
/// Frames quieter than this (window RMS, dBFS) say nothing about rings and are skipped.
const AUTO_GATE_DB: f32 = -60.0;
/// A tracked ring follows a peak within this distance (octaves); new rings this close to a
/// manual band or another ring are left to that band.
const AUTO_MATCH_OCT: f32 = 0.06;
const AUTO_NEAR_OCT: f32 = 0.1;
/// Prominence above this is clipped, so one loud frame cannot make a ring on its own.
const AUTO_MAX_PROM_DB: f32 = 30.0;
const AUTO_CANDIDATES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResBand {
    pub enabled: bool,
    pub freq_hz: f32,
    pub q: f32,
}

fn cut_coefs(cos: f64, alpha: f64, cut_db: f32) -> TptCoefs {
    TptCoefs::from_biquad(peaking_amp_64(cos, alpha, db_to_amp40(-cut_db)))
}

pub const DEFAULT_RES_FREQS: [f32; RES_BANDS] = [250.0, 450.0, 800.0, 1500.0, 2800.0, 4500.0];

/// Dynamic narrow cuts: each enabled band dips only while its frequency sticks out of
/// its neighbourhood by more than the sensitivity threshold, up to `depth_db`.
/// `sensitivity` and `speed` are 0…1. With `auto` on, bands that are switched off are
/// placed on rings the suppressor finds by itself (steady narrow peaks of the room or
/// mic, not formants that move with the voice); enabled bands stay where they are set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResonanceParams {
    pub depth_db: f32,
    pub sensitivity: f32,
    pub speed: f32,
    pub bands: [ResBand; RES_BANDS],
    pub auto: bool,
}

impl Default for ResonanceParams {
    fn default() -> Self {
        Self {
            depth_db: 6.0,
            sensitivity: 0.5,
            speed: 0.5,
            bands: std::array::from_fn(|i| ResBand { enabled: false, freq_hz: DEFAULT_RES_FREQS[i], q: 6.0 }),
            auto: false,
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
    cut: TptBiquad,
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
            cut: TptBiquad::default(),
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
    finder: RingFinder,
    /// Frequency of the ring each band was given by the finder (only bands that are off).
    tracks: [Option<f32>; RES_BANDS],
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
            finder: RingFinder::new(sample_rate),
            tracks: [None; RES_BANDS],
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

    /// Frequency of every band the ring finder has placed, `None` for the others.
    pub fn auto_bands(&self) -> [Option<f32>; RES_BANDS] {
        self.tracks
    }

    /// The finder's strongest peaks right now (frequency, score dB), whatever the threshold.
    #[doc(hidden)]
    pub fn ring_candidates(&self) -> Vec<(f32, f32)> {
        let mut c = [(0.0f32, 0.0f32); AUTO_CANDIDATES];
        let n = self.finder.peaks(0.5, &mut c);
        c[..n].to_vec()
    }

    /// Where the band really sits now (the knob, or the ring the finder put it on).
    pub fn band_freqs_hz(&self) -> [f32; RES_BANDS] {
        std::array::from_fn(|i| self.bands[i].log_f.target().exp2())
    }

    fn top_hz(&self) -> f32 {
        MAX_HZ.min(self.sample_rate * 0.45)
    }

    /// The cut moves to new coefficients over one control block (`glide`), so a notch that
    /// deepens and releases all the time never steps.
    fn design(&mut self, i: usize, glide: usize) {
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
        b.cut.glide(cut_coefs(b.cos, b.alpha, b.applied_db), glide);
    }

    fn times(&mut self) {
        let ctrl_rate = self.sample_rate / CTRL as f32;
        let s = self.params.speed;
        let att_ms = 40.0 * (3.0f32 / 40.0).powf(s);
        let rel_ms = 400.0 * (40.0f32 / 400.0).powf(s);
        self.attack = one_pole_coef(att_ms, ctrl_rate);
        self.release = one_pole_coef(rel_ms, ctrl_rate);
        self.threshold_db = 12.0 - 9.0 * self.params.sensitivity;
        let t = AUTO_SLOW_S * (AUTO_FAST_S / AUTO_SLOW_S).powf(s);
        self.finder.set_time(t, self.sample_rate);
    }

    /// Applies the knobs, or the finder's ring for a band that is off, to every band.
    fn apply_bands(&mut self) {
        let top = self.top_hz();
        for i in 0..RES_BANDS {
            let manual = self.params.bands[i];
            if manual.enabled {
                self.tracks[i] = None;
            }
            let (enabled, freq, q) = match self.tracks[i] {
                Some(f) if !manual.enabled => (true, f, AUTO_Q),
                _ => (manual.enabled, manual.freq_hz, manual.q),
            };
            let b = &mut self.bands[i];
            b.enabled = enabled;
            b.log_f.set_target(freq.clamp(MIN_HZ, top).log2());
            let idle = !b.running && b.applied_db == 0.0;
            if idle {
                // Nothing audible yet: jump straight to the ring instead of sweeping to it.
                b.log_f.snap();
            }
            if q != b.q || idle {
                b.q = q;
                self.design(i, if idle { 0 } else { CTRL });
            }
        }
    }

    /// Matches the finder's peaks to the bands it already holds, frees bands whose ring has
    /// gone and gives free bands to new rings, strongest first.
    fn assign(&mut self) {
        let on = AUTO_ON_DB - AUTO_SENS_DB * self.params.sensitivity;
        let off = on - AUTO_HYST_DB;
        let mut cands = [(0.0f32, 0.0f32); AUTO_CANDIDATES];
        let n = self.finder.peaks(off, &mut cands);
        let cands = &cands[..n];
        let mut used = [false; AUTO_CANDIDATES];
        let near = |a: f32, b: f32, oct: f32| (a / b).log2().abs() < oct;
        for i in 0..RES_BANDS {
            let Some(f) = self.tracks[i] else { continue };
            let hit = (0..n).filter(|&c| !used[c] && near(cands[c].0, f, AUTO_MATCH_OCT)).max_by(|&a, &b| cands[a].1.total_cmp(&cands[b].1));
            self.tracks[i] = hit.map(|c| {
                used[c] = true;
                cands[c].0
            });
        }
        for c in 0..n {
            let (f, score) = cands[c];
            if used[c] || score < on {
                continue;
            }
            let taken = (0..RES_BANDS).any(|i| {
                let m = self.params.bands[i];
                (m.enabled && near(m.freq_hz, f, AUTO_NEAR_OCT)) || self.tracks[i].is_some_and(|t| near(t, f, AUTO_NEAR_OCT))
            });
            if taken {
                continue;
            }
            if let Some(i) = (0..RES_BANDS).find(|&i| !self.params.bands[i].enabled && self.tracks[i].is_none()) {
                self.tracks[i] = Some(f);
            }
        }
        self.apply_bands();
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
                self.design(i, CTRL);
            } else if moved {
                let b = &mut self.bands[i];
                b.cut.glide(cut_coefs(b.cos, b.alpha, b.applied_db), CTRL);
            }
        }
    }
}

impl Module for Resonance {
    type Params = ResonanceParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        for b in self.bands.iter_mut() {
            b.log_f.set_time(GLIDE_MS, self.sample_rate);
        }
        self.finder = RingFinder::new(self.sample_rate);
        self.tracks = [None; RES_BANDS];
        self.times();
        self.apply_bands();
        self.reset();
    }

    fn set_params(&mut self, p: &ResonanceParams) {
        let d = ResonanceParams::default();
        let fin = |v: f32, dv: f32| if v.is_finite() { v } else { dv };
        let mut next = ResonanceParams {
            depth_db: fin(p.depth_db, d.depth_db).clamp(0.0, MAX_DEPTH_DB),
            sensitivity: fin(p.sensitivity, d.sensitivity).clamp(0.0, 1.0),
            speed: fin(p.speed, d.speed).clamp(0.0, 1.0),
            bands: d.bands,
            auto: p.auto,
        };
        for i in 0..RES_BANDS {
            let src = p.bands[i];
            next.bands[i] = ResBand {
                enabled: src.enabled,
                freq_hz: fin(src.freq_hz, d.bands[i].freq_hz).clamp(MIN_HZ, MAX_HZ),
                q: fin(src.q, d.bands[i].q).clamp(MIN_Q, MAX_Q),
            };
        }
        if !next.auto {
            self.tracks = [None; RES_BANDS];
        }
        self.params = next;
        self.times();
        self.apply_bands();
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
            self.design(i, 0);
        }
        self.left = CTRL;
        self.finder.reset();
    }

    fn process(&mut self, buf: &mut [f32]) {
        let auto = self.params.auto;
        for x in buf.iter_mut() {
            let dry = *x;
            if auto && self.finder.push(dry) {
                self.assign();
            }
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

/// Finds steady narrow peaks (room and mic rings) on the control path.
///
/// Every half window it takes a Hann-windowed spectrum. A ring is a narrow bump in the
/// spectral envelope that stays put, so the finder measures how far each spectral line
/// stands above the envelope around it and averages that per frequency over a second or more:
/// - In voiced frames the lines are the voice harmonics (pitch found by a harmonic sieve).
///   Each harmonic is compared with its neighbouring harmonics, which sample the envelope;
///   the harmonic sitting on a ring stands out, the low harmonics themselves do not (the
///   source tilt cancels between symmetric neighbours), and a formant is a few harmonics wide.
/// - In unvoiced frames (breath, sibilants, noise) every bin is compared with the mean level of
///   its neighbourhood outside a guard zone, the way a CFAR detector does.
/// The average at a frequency only counts frames that measured it. Harmonics and formants
/// move with pitch and vowel, so the score at any one frequency stays low; a ring keeps it high.
struct RingFinder {
    n: usize,
    hop: usize,
    hist: Vec<f32>,
    pos: usize,
    since: usize,
    win: Vec<f32>,
    win_power: f32,
    fft: HalfFft,
    re: Vec<f32>,
    im: Vec<f32>,
    level: Vec<f32>,
    prefix: Vec<f64>,
    /// This frame's prominence of every bin over its neighbourhood.
    local: Vec<f32>,
    /// Decaying sums of prominence and of the weight of frames that measured each bin.
    num: Vec<f32>,
    den: Vec<f32>,
    bin_hz: f32,
    kmin: usize,
    kmax: usize,
    ktop: usize,
    coef: f32,
    frames: u32,
    warm_frames: u32,
}

const F0_MIN: f32 = 70.0;
const F0_MAX: f32 = 400.0;
const F0_STEP: f32 = 1.01;
/// Harmonics up to this frequency (at most `SIEVE_HARMONICS`) vote for a pitch.
const SIEVE_TOP_HZ: f32 = 2_500.0;
const SIEVE_HARMONICS: usize = 10;
/// A frame is voiced when the harmonics of its pitch stand this far (mean dB) above their
/// surroundings.
const VOICED_DB: f32 = 5.0;
/// A bin needs this much measured weight (frames, decaying) to have a score.
const MIN_WEIGHT: f32 = 1.5;

impl RingFinder {
    fn new(sample_rate: f32) -> Self {
        let n = ((sample_rate * AUTO_WINDOW_S) as usize).next_power_of_two().max(256);
        let m = n / 2;
        let win: Vec<f32> =
            (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()) as f32).collect();
        let win_power = win.iter().map(|w| w * w).sum::<f32>();
        let bin_hz = sample_rate / n as f32;
        let kmax = ((AUTO_MAX_HZ.min(sample_rate * 0.4) / bin_hz) as usize).min(m - 2);
        let ktop = kmax.max((SIEVE_TOP_HZ / bin_hz) as usize + 2).min(m - 2);
        let mut f = Self {
            n,
            hop: m,
            hist: vec![0.0; n],
            pos: 0,
            since: 0,
            win,
            win_power,
            fft: HalfFft::new(m),
            re: vec![0.0; m],
            im: vec![0.0; m],
            level: vec![0.0; m + 1],
            prefix: vec![0.0; m + 2],
            local: vec![0.0; m + 1],
            num: vec![0.0; m + 1],
            den: vec![0.0; m + 1],
            bin_hz,
            kmin: ((AUTO_MIN_HZ / bin_hz).ceil() as usize).max(4),
            kmax,
            ktop,
            coef: 1.0,
            frames: 0,
            warm_frames: 1,
        };
        f.set_time(1.5, sample_rate);
        f
    }

    fn set_time(&mut self, seconds: f32, sample_rate: f32) {
        let frame_s = self.hop as f32 / sample_rate;
        self.coef = 1.0 - (-frame_s / seconds).exp();
        self.warm_frames = ((0.5 * seconds / frame_s) as u32).max(1);
    }

    fn reset(&mut self) {
        self.hist.iter_mut().for_each(|v| *v = 0.0);
        self.num.iter_mut().for_each(|v| *v = 0.0);
        self.den.iter_mut().for_each(|v| *v = 0.0);
        self.pos = 0;
        self.since = 0;
        self.frames = 0;
    }

    /// Takes one input sample; true when a new analysis has just finished.
    #[inline]
    fn push(&mut self, x: f32) -> bool {
        self.hist[self.pos] = if x.is_finite() { x } else { 0.0 };
        self.pos += 1;
        if self.pos == self.n {
            self.pos = 0;
        }
        self.since += 1;
        if self.since < self.hop {
            return false;
        }
        self.since = 0;
        self.analyse()
    }

    /// Guard half-width (bins) around the bin under test: covers the window's main lobe and
    /// the skirt of a ring of about Q 15.
    fn guard(k: usize) -> usize {
        (k * 3 / 100).max(2)
    }

    /// Reference half-width (bins) on each side: about ±12 % of the frequency.
    fn reach(k: usize) -> usize {
        (k * 12 / 100).clamp(4, 48)
    }

    fn analyse(&mut self) -> bool {
        let m = self.n / 2;
        let mut energy = 0.0f32;
        for j in 0..m {
            let a = self.pos + 2 * j;
            let i0 = if a >= self.n { a - self.n } else { a };
            let i1 = if i0 + 1 == self.n { 0 } else { i0 + 1 };
            let (x0, x1) = (self.hist[i0] * self.win[2 * j], self.hist[i1] * self.win[2 * j + 1]);
            energy += x0 * x0 + x1 * x1;
            self.re[j] = x0;
            self.im[j] = x1;
        }
        if power_to_db(energy / self.win_power) < AUTO_GATE_DB {
            return false;
        }
        self.fft.power(&mut self.re, &mut self.im, &mut self.level);
        let mut acc = 0.0f64;
        self.prefix[0] = 0.0;
        for k in 0..=m {
            self.level[k] = power_to_db(self.level[k]);
            acc += self.level[k] as f64;
            self.prefix[k + 1] = acc;
        }
        for k in 2..=self.ktop {
            let (g, w) = (Self::guard(k), Self::reach(k));
            let lo = k.saturating_sub(g + w).max(1);
            let lo_end = k.saturating_sub(g).max(lo);
            let hi_start = (k + g + 1).min(m + 1);
            let hi = (k + g + w + 1).min(m + 1);
            let count = (lo_end - lo) + (hi - hi_start);
            let sum = (self.prefix[lo_end] - self.prefix[lo]) + (self.prefix[hi] - self.prefix[hi_start]);
            let env = if count > 0 { (sum / count as f64) as f32 } else { self.level[k] };
            self.local[k] = (self.level[k] - env).clamp(0.0, AUTO_MAX_PROM_DB);
        }
        let keep = 1.0 - self.coef;
        for k in self.kmin..=self.kmax {
            self.num[k] *= keep;
            self.den[k] *= keep;
        }
        match self.pitch() {
            Some(f0) => self.add_harmonics(f0),
            None => {
                for k in self.kmin..=self.kmax {
                    self.num[k] += self.local[k];
                    self.den[k] += 1.0;
                }
            }
        }
        self.frames = self.frames.saturating_add(1);
        true
    }

    /// Pitch by a harmonic sieve over this frame's bin prominences, or `None` when unvoiced.
    /// Of near-equal candidates the lowest wins, so the octave above the pitch (which hits
    /// every other harmonic just as well) is not taken.
    fn pitch(&self) -> Option<f32> {
        let vote = |f0: f32| {
            let count = ((SIEVE_TOP_HZ / f0) as usize).clamp(3, SIEVE_HARMONICS);
            let mut sum = 0.0;
            for h in 1..=count {
                let k = ((h as f32 * f0 / self.bin_hz).round() as usize).clamp(1, self.ktop - 1);
                sum += self.local[k - 1].max(self.local[k]).max(self.local[k + 1]);
            }
            sum / count as f32
        };
        let mut best = 0.0f32;
        let mut f0 = F0_MIN;
        while f0 < F0_MAX {
            best = best.max(vote(f0));
            f0 *= F0_STEP;
        }
        if best < VOICED_DB {
            return None;
        }
        let mut f0 = F0_MIN;
        while f0 < F0_MAX {
            if vote(f0) >= 0.8 * best {
                return Some(f0);
            }
            f0 *= F0_STEP;
        }
        None
    }

    /// Peak of the level spectrum near `hz` (within ±`span` Hz): sub-bin frequency and dB.
    fn peak_near(&self, hz: f32, span: f32) -> (f32, f32) {
        let lo = (((hz - span) / self.bin_hz).floor() as usize).max(1);
        let hi = (((hz + span) / self.bin_hz).ceil() as usize).min(self.n / 2 - 1).max(lo);
        let mut k = lo;
        for j in lo..=hi {
            if self.level[j] > self.level[k] {
                k = j;
            }
        }
        let (a, b, c) = (self.level[k - 1], self.level[k], self.level[k + 1]);
        let den = a - 2.0 * b + c;
        let d = if den < 0.0 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        ((k as f32 + d) * self.bin_hz, b - 0.25 * (a - c) * d)
    }

    /// Scores every harmonic against its symmetric neighbours and credits the bins it lies on.
    fn add_harmonics(&mut self, f0: f32) {
        const MAX_H: usize = 160;
        let mut hz = [0.0f32; MAX_H + 1];
        let mut db = [0.0f32; MAX_H + 1];
        let top = self.kmax as f32 * self.bin_hz;
        let mut pitch = f0;
        let mut count = 0;
        for h in 1..=MAX_H {
            let want = h as f32 * pitch;
            if want > top + pitch {
                break;
            }
            let (f, l) = self.peak_near(want, 0.3 * pitch);
            hz[h] = f;
            db[h] = l;
            count = h;
            // Follow the real harmonics, so the error of the sieve's grid does not add up.
            pitch = 0.7 * pitch + 0.3 * (f / h as f32);
        }
        for h in 1..count {
            // Neighbours in pairs, as in the bin detector: outside a ±3 % guard, within ±12 %
            // (at least the next harmonic on each side). Pairs cancel the source tilt.
            let near = ((0.03 * h as f32).ceil() as usize).max(1);
            let far = ((0.12 * h as f32) as usize).max(near);
            let (mut sum, mut n) = (0.0, 0.0);
            for d in near..=far {
                if d < h && h + d <= count {
                    sum += db[h - d] + db[h + d];
                    n += 2.0;
                }
            }
            // The fundamental has no pair; it is the voice itself, never a ring.
            let p = if n > 0.0 { (db[h] - sum / n).clamp(0.0, AUTO_MAX_PROM_DB) } else { 0.0 };
            let pos = hz[h] / self.bin_hz;
            let k = pos.floor() as usize;
            if k < self.kmin || k + 1 > self.kmax {
                continue;
            }
            let frac = pos - k as f32;
            self.num[k] += (1.0 - frac) * p;
            self.den[k] += 1.0 - frac;
            self.num[k + 1] += frac * p;
            self.den[k + 1] += frac;
        }
    }

    fn score(&self, k: usize) -> f32 {
        if self.den[k] >= MIN_WEIGHT {
            self.num[k] / self.den[k]
        } else {
            0.0
        }
    }

    /// Peaks of the averaged prominence above `min_db`, strongest first: (frequency, score).
    fn peaks(&self, min_db: f32, out: &mut [(f32, f32)]) -> usize {
        if self.frames < self.warm_frames {
            return 0;
        }
        let mut n = 0;
        for k in self.kmin + 2..self.kmax - 1 {
            let s = self.score(k);
            if s < min_db || s < self.score(k - 1) || s <= self.score(k + 1) || s < self.score(k - 2) || s <= self.score(k + 2) {
                continue;
            }
            let (a, c) = (self.score(k - 1), self.score(k + 1));
            let den = a - 2.0 * s + c;
            let d = if den < 0.0 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
            let item = ((k as f32 + d) * self.bin_hz, s);
            // Keep the strongest `out.len()` peaks, sorted.
            let mut i = n.min(out.len());
            if i == out.len() && out[i - 1].1 >= s {
                continue;
            }
            if i == out.len() {
                i -= 1;
            } else {
                n += 1;
            }
            while i > 0 && out[i - 1].1 < s {
                out[i] = out[i - 1];
                i -= 1;
            }
            out[i] = item;
        }
        n
    }
}

/// Power spectrum of a real signal of 2·m samples through one complex FFT of m points:
/// even samples in `re`, odd in `im`.
struct HalfFft {
    m: usize,
    rev: Vec<u32>,
    tw: Vec<(f32, f32)>,
    post: Vec<(f32, f32)>,
}

impl HalfFft {
    fn new(m: usize) -> Self {
        let bits = m.trailing_zeros();
        let rev = (0..m as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect();
        let tau = 2.0 * std::f64::consts::PI;
        let tw = (0..m / 2).map(|j| {
            let a = -tau * j as f64 / m as f64;
            (a.cos() as f32, a.sin() as f32)
        });
        let post = (0..m).map(|k| {
            let a = -tau * k as f64 / (2 * m) as f64;
            (a.cos() as f32, a.sin() as f32)
        });
        Self { m, rev, tw: tw.collect(), post: post.collect() }
    }

    /// `out[k]` = |X[k]|² for k = 0..=m. `re` and `im` are overwritten.
    fn power(&self, re: &mut [f32], im: &mut [f32], out: &mut [f32]) {
        let m = self.m;
        for i in 0..m {
            let j = self.rev[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= m {
            let half = len / 2;
            let stride = m / len;
            for start in (0..m).step_by(len) {
                for k in 0..half {
                    let (c, s) = self.tw[k * stride];
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * c - im[b] * s;
                    let ti = re[b] * s + im[b] * c;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
        for k in 0..=m {
            let (ar, ai) = (re[k % m], im[k % m]);
            let (br, bi) = (re[(m - k) % m], im[(m - k) % m]);
            let (er, ei) = (0.5 * (ar + br), 0.5 * (ai - bi));
            let (or, oi) = (0.5 * (ai + bi), -0.5 * (ar - br));
            let (wr, wi) = if k < m { self.post[k] } else { (-1.0, 0.0) };
            let xr = er + wr * or - wi * oi;
            let xi = ei + wr * oi + wi * or;
            out[k] = xr * xr + xi * xi;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_fft_matches_a_plain_dft() {
        let n = 64;
        let x: Vec<f32> = (0..n).map(|i| ((i * 7 % 13) as f32 - 6.0) * 0.1 + (i as f32 * 0.3).sin()).collect();
        let f = HalfFft::new(n / 2);
        let mut re: Vec<f32> = (0..n / 2).map(|j| x[2 * j]).collect();
        let mut im: Vec<f32> = (0..n / 2).map(|j| x[2 * j + 1]).collect();
        let mut out = vec![0.0; n / 2 + 1];
        f.power(&mut re, &mut im, &mut out);
        for (k, &got) in out.iter().enumerate() {
            let (mut r, mut i) = (0.0f64, 0.0f64);
            for (t, &v) in x.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                r += v as f64 * a.cos();
                i += v as f64 * a.sin();
            }
            let want = r * r + i * i;
            assert!((got as f64 - want).abs() < 1e-3 * (1.0 + want), "bin {k}: {got} vs {want}");
        }
    }
}
