//! Levels, spectra and gain reduction as the window draws them: smoothed between engine frames,
//! with eight seconds of history for the time graphs and the spectrogram's picture.

use std::collections::VecDeque;
use std::time::Instant;

use voicechain_chainstate::schema::{SPECTRUM_BINS as NB, SPECTRUM_F_MAX, SPECTRUM_F_MIN};
use voicechain_chainstate::MODULES;
use voicechain_dsp::{MB_MAX_BANDS, RES_BANDS};

use crate::core::live::{LiveData, LiveRes};

pub const HN: usize = 240;
pub const WF_N: usize = 300;
pub const WF_LO: f64 = -95.0;
pub const WF_HI: f64 = -20.0;

#[derive(Clone, Copy, Default)]
pub struct Hist {
    pub i: f64,
    pub r: f64,
    pub o: f64,
    pub go: bool,
    pub gg: f64,
    pub c: f64,
    pub l: f64,
    pub b: f64,
    pub lv: f64,
    pub ny: f64,
}

pub fn fb(i: usize) -> f64 {
    let (lo, hi) = (SPECTRUM_F_MIN as f64, SPECTRUM_F_MAX as f64);
    lo * (hi / lo).powf(i as f64 / (NB - 1) as f64)
}

pub fn fin(v: f64, d: f64) -> f64 {
    if v.is_finite() { v } else { d }
}

#[derive(Clone)]
pub struct Live {
    pub seq: u64,
    pub fresh: bool,
    pub last: Option<Instant>,
    pub sr: f64,
    pub m: voicechain_engine::MetersSnapshot,
    /// Gain change per module id (≤ 0, the leveler may be > 0): target and smoothed.
    g: Vec<(&'static str, f64, f64)>,
    pub mbg: [f64; MB_MAX_BANDS],
    pub mbs: [f64; MB_MAX_BANDS],
    pub rsg: [f64; RES_BANDS],
    pub rss: [f64; RES_BANDS],
    pub hist: VecDeque<Hist>,
    pub bef: Vec<f64>,
    pub aft: Vec<f64>,
    pub tbef: Vec<f64>,
    pub taft: Vec<f64>,
    pub nzf: Vec<f64>,
    nz_init: bool,
    pub in_l: f64,
    pub hp_l: f64,
    pub cb_l: f64,
    pub clip_t: f64,
    pub pk: [f64; 5],
    pub lufs: f64,
    pub live_res: Vec<LiveRes>,
    /// Spectrogram: two ring-buffer pictures (before / after), BGRA, WF_N × NB, and the write column.
    pub wf_before: Vec<u8>,
    pub wf_after: Vec<u8>,
    pub wf_p: usize,
    pub wf_n: usize,
    pub wf_dt: f64,
    wf_last: Option<Instant>,
    /// Bumped with every new column: the picture must be re-uploaded.
    pub wf_rev: u64,
    pub xr_last: Option<u32>,
    pub xr_times: Vec<Instant>,
    pub xr_peak: f64,
    pub xr_peak_t: Option<Instant>,
}

const LUT_STOPS: [(f64, f64, f64, f64); 5] =
    [(0.0, 0.0, 0.0, 0.0), (0.3, 13.0, 27.0, 42.0), (0.55, 42.0, 77.0, 102.0), (0.8, 143.0, 184.0, 204.0), (1.0, 242.0, 247.0, 250.0)];
const HEAT: [f64; 3] = [234.0, 179.0, 8.0];

fn lut(v: f64) -> [f64; 3] {
    let mut k = 1;
    while k < LUT_STOPS.len() - 1 && LUT_STOPS[k].0 < v {
        k += 1;
    }
    let (a, b) = (LUT_STOPS[k - 1], LUT_STOPS[k]);
    let t = ((v - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    [a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t, a.3 + (b.3 - a.3) * t]
}

impl Live {
    pub fn new() -> Self {
        let mut wf = vec![0u8; WF_N * NB * 4];
        for px in wf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Self {
            seq: 0,
            fresh: false,
            last: None,
            sr: 48000.0,
            m: Default::default(),
            g: MODULES.iter().map(|(id, _)| (*id, 0.0, 0.0)).collect(),
            mbg: [0.0; MB_MAX_BANDS],
            mbs: [0.0; MB_MAX_BANDS],
            rsg: [0.0; RES_BANDS],
            rss: [0.0; RES_BANDS],
            hist: VecDeque::with_capacity(HN),
            bef: vec![-100.0; NB],
            aft: vec![-100.0; NB],
            tbef: vec![-100.0; NB],
            taft: vec![-100.0; NB],
            nzf: vec![-100.0; NB],
            nz_init: false,
            in_l: -120.0,
            hp_l: -120.0,
            cb_l: -120.0,
            clip_t: 0.0,
            pk: [0.0; 5],
            lufs: -70.0,
            live_res: Vec::new(),
            wf_before: wf.clone(),
            wf_after: wf,
            wf_p: WF_N - 1,
            wf_n: 0,
            wf_dt: 0.033,
            wf_last: None,
            wf_rev: 0,
            xr_last: None,
            xr_times: Vec::new(),
            xr_peak: 0.0,
            xr_peak_t: None,
        }
    }

    /// Smoothed gain change of a module, dB.
    pub fn gs(&self, id: &str) -> f64 {
        self.g.iter().find(|(m, _, _)| *m == id).map(|x| x.2).unwrap_or(0.0)
    }

    fn g_raw(&self, id: &str) -> f64 {
        self.g.iter().find(|(m, _, _)| *m == id).map(|x| x.1).unwrap_or(0.0)
    }

    /// A new engine frame. `out_level` is the chain output (monitor or cable, without its volume).
    pub fn push(&mut self, d: &LiveData, out_level: impl Fn(&voicechain_engine::MetersSnapshot) -> f64) {
        if d.seq == self.seq {
            return;
        }
        self.seq = d.seq;
        let now = Instant::now();
        self.last = Some(now);
        self.m = d.m;
        if d.m.sample_rate > 0 {
            self.sr = d.m.sample_rate as f64;
        }
        self.track_dropouts(now);
        for (k, (id, st)) in MODULES.iter().enumerate() {
            let r = d.gr.get(*st as usize).copied().unwrap_or(0.0) as f64;
            // The leveler both raises and lowers: its "reduction" is negative while it raises.
            self.g[k].1 = if *id == "lev" { -r } else { -r.abs() };
        }
        for i in 0..MB_MAX_BANDS {
            self.mbg[i] = -(d.mb_gr[i] as f64).abs();
        }
        for i in 0..RES_BANDS {
            self.rsg[i] = -(d.res_gr[i] as f64).abs();
        }
        self.in_l = d.m.input_peak_db as f64;
        self.hp_l = d.m.monitor_peak_db as f64;
        self.cb_l = d.m.cable_peak_db as f64;
        if d.m.input_clip {
            self.clip_t = 1.0;
        }
        let out = out_level(&d.m);
        let h = Hist {
            i: d.m.input_peak_db as f64,
            r: d.m.input_rms_db as f64,
            o: out,
            go: self.g_raw("gate") > -1.0,
            gg: self.g_raw("gate"),
            c: self.g_raw("comp"),
            l: self.g_raw("lim"),
            b: self.g_raw("breath"),
            lv: self.g_raw("lev"),
            ny: self.g_raw("ny"),
        };
        if self.hist.len() >= HN {
            self.hist.pop_front();
        }
        self.hist.push_back(h);
        if d.before.len() == NB {
            for i in 0..NB {
                let v = d.before[i] as f64;
                self.tbef[i] = v;
                let n = self.nzf[i];
                self.nzf[i] = if !self.nz_init { v } else if v < n { n + (v - n) * 0.3 } else { n + (v - n).min(0.08) };
            }
            self.nz_init = true;
        }
        if d.after.len() == NB {
            for i in 0..NB {
                self.taft[i] = d.after[i] as f64;
            }
        }
        self.lufs = d.lufs as f64;
        self.live_res = d.live_res.clone();
        self.wf_push(d, now);
    }

    fn wf_push(&mut self, d: &LiveData, now: Instant) {
        if d.before.len() != NB {
            return;
        }
        if let Some(l) = self.wf_last {
            let dt = now.duration_since(l).as_secs_f64().clamp(0.005, 0.5);
            self.wf_dt += (dt - self.wf_dt) * 0.05;
        }
        self.wf_last = Some(now);
        self.wf_p = (self.wf_p + 1) % WF_N;
        self.wf_n = (self.wf_n + 1).min(WF_N);
        let heat = (d.heat.len() == NB).then_some(&d.heat);
        let after = if d.after.len() == NB { &d.after } else { &d.before };
        Self::wf_col(&mut self.wf_before, self.wf_p, &d.before, heat.map(|v| &v[..]));
        Self::wf_col(&mut self.wf_after, self.wf_p, after, None);
        self.wf_rev += 1;
    }

    fn wf_col(img: &mut [u8], x: usize, arr: &[f32], heat: Option<&[f32]>) {
        for i in 0..NB {
            let o = ((NB - 1 - i) * WF_N + x) * 4;
            let v = ((arr[i] as f64 - WF_LO) / (WF_HI - WF_LO)).clamp(0.0, 1.0);
            let [mut r, mut g, mut b] = lut((v * 255.0).floor() / 255.0);
            if let Some(h) = heat {
                let k = ((h[i] as f64 - 1.0) / 3.0).clamp(0.0, 1.0) * 0.85;
                if k > 0.0 {
                    let br = 0.5 + 0.5 * v;
                    r += (HEAT[0] * br - r) * k;
                    g += (HEAT[1] * br - g) * k;
                    b += (HEAT[2] * br - b) * k;
                }
            }
            // BGRA
            img[o] = b as u8;
            img[o + 1] = g as u8;
            img[o + 2] = r as u8;
        }
    }

    /// Between frames: the spectrum and the gain reduction glide.
    pub fn smooth(&mut self, dt: f64) {
        for i in 0..NB {
            self.bef[i] += (self.tbef[i] - self.bef[i]) * 0.45;
            self.aft[i] += (self.taft[i] - self.aft[i]) * 0.45;
        }
        let k = (dt * 12.0).clamp(0.0, 1.0);
        for g in self.g.iter_mut() {
            g.2 += (g.1 - g.2) * k;
        }
        for i in 0..MB_MAX_BANDS {
            self.mbs[i] += (self.mbg[i] - self.mbs[i]) * k;
        }
        for i in 0..RES_BANDS {
            self.rss[i] += (self.rsg[i] - self.rss[i]) * k;
        }
        self.clip_t = (self.clip_t - dt).max(0.0);
        self.fresh = self.last.is_some_and(|t| t.elapsed().as_secs_f64() < 1.5);
    }

    /// Peak-hold meter position (0..1) for slot `k`.
    pub fn meter(&mut self, k: usize, db: f64, dt: f64) -> (f64, f64) {
        let n = ((fin(db, -120.0) + 60.0) / 60.0).clamp(0.0, 1.0);
        self.pk[k] = n.max(self.pk[k] - dt * 0.35);
        (n, self.pk[k])
    }

    fn track_dropouts(&mut self, now: Instant) {
        let total = self.m.xruns;
        let last = match self.xr_last {
            Some(l) if total >= l => l,
            _ => total,
        };
        for _ in last..total {
            if self.xr_times.len() < 500 {
                self.xr_times.push(now);
            }
        }
        self.xr_last = Some(total);
        self.xr_times.retain(|t| now.duration_since(*t).as_secs_f64() < 60.0);
        let p = fin(self.m.callback_load_peak as f64, 0.0);
        if p >= self.xr_peak || self.xr_peak_t.is_none_or(|t| now.duration_since(t).as_secs_f64() > 2.0) {
            self.xr_peak = p;
            self.xr_peak_t = Some(now);
        }
    }

    pub fn dropouts_within(&self, secs: f64) -> usize {
        let now = Instant::now();
        self.xr_times.iter().filter(|t| now.duration_since(**t).as_secs_f64() < secs).count()
    }

    /// Breath detector reference: the loudest peak of the visible history − 3 dB.
    pub fn breath_ref(&self) -> f64 {
        let mut mx: f64 = -60.0;
        for p in &self.hist {
            if p.i.is_finite() {
                mx = mx.max(p.i);
            }
        }
        mx - 3.0
    }
}
