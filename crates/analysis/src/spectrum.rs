use crate::fft::Fft;
use crate::{hann, FLOOR_DB};

const DECAY_DB_PER_SEC: f32 = 20.0;

struct Band {
    k_lo: usize,
    k_hi: usize,
    center_line: f32,
    width_lines: f32,
}

pub struct SpectrumAnalyzer {
    fft: Fft,
    window: Vec<f32>,
    peak_norm: f32,
    sum_norm: f32,
    ring: Vec<f32>,
    pos: usize,
    filled: usize,
    since_hop: usize,
    hop: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    power: Vec<f32>,
    bands: Vec<Band>,
    freqs: Vec<f32>,
    out: Vec<f32>,
    decay_per_frame: f32,
}

impl SpectrumAnalyzer {
    pub fn new(sample_rate: u32, fft_size: usize, bins: usize, f_min: f32, f_max: f32) -> Self {
        let fft = Fft::new(fft_size);
        let n = fft_size;
        let window = hann(n);
        let sw: f64 = window.iter().map(|&w| w as f64).sum();
        let sw2: f64 = window.iter().map(|&w| (w as f64) * (w as f64)).sum();
        let sr = sample_rate as f32;
        let df = sr / n as f32;
        let nyq_line = n / 2;
        let bins = bins.max(1);
        let f_min = f_min.max(df * 0.5);
        let f_max = f_max.min(sr * 0.5).max(f_min * 1.001);
        let ratio = if bins > 1 { (f_max / f_min).powf(1.0 / (bins - 1) as f32) } else { 2.0 };
        let freqs: Vec<f32> = (0..bins).map(|i| f_min * ratio.powi(i as i32)).collect();
        let edge = ratio.sqrt();
        let bands = freqs
            .iter()
            .map(|&fc| {
                let lo = fc / edge;
                let hi = fc * edge;
                let k_lo = ((lo / df).ceil() as usize).max(1);
                let k_hi = ((hi / df).ceil() as usize).min(nyq_line + 1);
                Band { k_lo, k_hi, center_line: fc / df, width_lines: (hi - lo) / df }
            })
            .collect();
        let hop = (n / 2).max(1);
        Self {
            fft,
            window,
            peak_norm: (4.0 / (sw * sw)) as f32,
            sum_norm: (4.0 / (n as f64 * sw2)) as f32,
            ring: vec![0.0; n],
            pos: 0,
            filled: 0,
            since_hop: 0,
            hop,
            re: vec![0.0; n],
            im: vec![0.0; n],
            power: vec![0.0; nyq_line + 1],
            bands,
            freqs,
            out: vec![FLOOR_DB; bins],
            decay_per_frame: DECAY_DB_PER_SEC * hop as f32 / sr,
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        let n = self.ring.len();
        for &s in samples {
            self.ring[self.pos] = if s.is_finite() { s } else { 0.0 };
            self.pos = (self.pos + 1) % n;
            if self.filled < n {
                self.filled += 1;
            }
            self.since_hop += 1;
            if self.filled == n && self.since_hop >= self.hop {
                self.since_hop = 0;
                self.frame();
            }
        }
    }

    pub fn bins_db(&mut self) -> &[f32] {
        &self.out
    }

    pub fn bin_freqs(&self) -> &[f32] {
        &self.freqs
    }

    fn frame(&mut self) {
        let n = self.fft.len();
        for i in 0..n {
            self.re[i] = self.ring[(self.pos + i) % n] * self.window[i];
            self.im[i] = 0.0;
        }
        self.fft.process(&mut self.re, &mut self.im);
        for (k, p) in self.power.iter_mut().enumerate() {
            *p = self.re[k] * self.re[k] + self.im[k] * self.im[k];
        }
        let last = self.power.len() - 1;
        for (band, out) in self.bands.iter().zip(self.out.iter_mut()) {
            let (pmax, psum) = if band.k_hi > band.k_lo {
                let lines = &self.power[band.k_lo..band.k_hi];
                let max = lines.iter().copied().fold(0.0f32, f32::max);
                let sum: f32 = lines.iter().sum();
                (max, sum)
            } else {
                let x = band.center_line.clamp(0.0, last as f32);
                let k0 = (x.floor() as usize).min(last);
                let k1 = (k0 + 1).min(last);
                let t = x - k0 as f32;
                let p = self.power[k0] * (1.0 - t) + self.power[k1] * t;
                (p, p * band.width_lines)
            };
            let amp2 = (pmax * self.peak_norm).max(psum * self.sum_norm);
            let raw = if amp2 > 0.0 { (10.0 * amp2.log10()).max(FLOOR_DB) } else { FLOOR_DB };
            *out = if raw >= *out { raw } else { (*out - self.decay_per_frame).max(raw) };
        }
    }
}
