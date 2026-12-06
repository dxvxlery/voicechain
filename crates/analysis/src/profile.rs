// Профиль голоса по длинной записи (20–40 с чтения): тип голоса, усреднённый спектр речи,
// устойчивые резонансы, сибилянты, вдохи, динамика и шум. Всё офлайн, после записи.

use crate::fft::Fft;
use crate::pitch::Pitch;
use crate::{hann, FLOOR_DB};

const MAX_SECONDS: f32 = 60.0;
const LEVEL_FRAME_S: f32 = 0.05;
const FFT_SIZE: usize = 4096;
/// Сетка анализа: 1/48 октавы от 40 Гц до 16 кГц.
pub const GRID_LO: f32 = 40.0;
pub const GRID_HI: f32 = 16_000.0;
const PER_OCT: f32 = 48.0;
const SPEECH_OVER_NOISE_DB: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceType {
    Bass,
    Baritone,
    Tenor,
    Alto,
    Soprano,
}

impl VoiceType {
    pub fn from_f0(f0: f32) -> Self {
        match f0 {
            f if f < 98.0 => VoiceType::Bass,
            f if f < 128.0 => VoiceType::Baritone,
            f if f < 165.0 => VoiceType::Tenor,
            f if f < 205.0 => VoiceType::Alto,
            _ => VoiceType::Soprano,
        }
    }

    pub fn name_ru(self) -> &'static str {
        match self {
            VoiceType::Bass => "бас",
            VoiceType::Baritone => "баритон",
            VoiceType::Tenor => "тенор",
            VoiceType::Alto => "низкий женский (альт)",
            VoiceType::Soprano => "высокий (сопрано)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resonance {
    pub freq_hz: f32,
    pub q: f32,
    /// Насколько пик выпирает над сглаженным спектром, дБ.
    pub prominence_db: f32,
    /// Доля кадров речи, где пик есть на том же месте (0..1).
    pub persistence: f32,
}

#[derive(Clone, Debug)]
pub struct VoiceProfile {
    pub seconds: f32,
    pub speech_seconds: f32,
    pub noise_db: f32,
    pub speech_db: f32,
    pub median_db: f32,
    pub spread_db: f32,
    pub f0_hz: f32,
    pub f0_low_hz: f32,
    pub f0_high_hz: f32,
    pub voice_type: VoiceType,
    /// Усреднённый спектр речи на сетке `grid_hz`, дБ относительно среднего в 1–2 кГц (= 0).
    pub grid_hz: Vec<f32>,
    pub ltas_db: Vec<f32>,
    /// Тот же спектр, сглаженный по 1/3 октавы.
    pub ltas_smooth_db: Vec<f32>,
    pub resonances: Vec<Resonance>,
    pub sibilance_hz: f32,
    /// Уровень полосы сибилянтов в кадрах с «с/ш», дБFS (RMS полосы).
    pub sibilance_band_db: f32,
    /// Насколько «с/ш» громче остальной речи в своей полосе, дБ.
    pub sibilance_excess_db: f32,
    pub breaths_per_min: f32,
    pub rumble_db: f32,
    pub clipped: bool,
    /// Доля энергии речи по полосам мультибенда с границами 160/800/4000 Гц.
    pub band_share: [f32; 4],
}

pub struct VoiceProfiler {
    sample_rate: u32,
    buf: Vec<f32>,
    cap: usize,
    levels: Vec<f32>,
    level_acc: f64,
    level_n: usize,
    level_frame: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureStatus {
    pub seconds: f32,
    pub speech_seconds: f32,
    pub level_db: f32,
    pub noise_db: f32,
    pub clipped: bool,
}

fn db(power: f64) -> f32 {
    if power > 1e-14 {
        (10.0 * power.log10()) as f32
    } else {
        FLOOR_DB
    }
}

fn percentile(sorted: &[f32], q: f32) -> f32 {
    if sorted.is_empty() {
        return FLOOR_DB;
    }
    let idx = (q * (sorted.len() - 1) as f32).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub fn grid() -> Vec<f32> {
    let n = ((GRID_HI / GRID_LO).log2() * PER_OCT).floor() as usize + 1;
    (0..n).map(|i| GRID_LO * (i as f32 / PER_OCT).exp2()).collect()
}

/// Сглаживание кривой (в дБ) по ±half_oct октавы через усреднение мощности.
fn smooth(curve: &[f32], half_oct: f32) -> Vec<f32> {
    let k = (half_oct * PER_OCT).round() as isize;
    let pow: Vec<f64> = curve.iter().map(|&d| 10f64.powf(d as f64 / 10.0)).collect();
    (0..curve.len() as isize)
        .map(|i| {
            let (a, b) = ((i - k).max(0) as usize, ((i + k) as usize).min(curve.len() - 1));
            db(pow[a..=b].iter().sum::<f64>() / (b - a + 1) as f64)
        })
        .collect()
}

impl VoiceProfiler {
    pub fn new(sample_rate: u32) -> Self {
        let cap = (sample_rate as f32 * MAX_SECONDS) as usize;
        Self {
            sample_rate,
            buf: Vec::with_capacity(cap),
            cap,
            levels: Vec::new(),
            level_acc: 0.0,
            level_n: 0,
            level_frame: ((sample_rate as f32 * LEVEL_FRAME_S) as usize).max(1),
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        let room = self.cap - self.buf.len();
        for &s in &samples[..samples.len().min(room)] {
            let s = if s.is_finite() { s } else { 0.0 };
            self.buf.push(s);
            self.level_acc += (s as f64) * (s as f64);
            self.level_n += 1;
            if self.level_n == self.level_frame {
                self.levels.push(db(self.level_acc / self.level_n as f64));
                self.level_acc = 0.0;
                self.level_n = 0;
            }
        }
    }

    pub fn seconds(&self) -> f32 {
        self.buf.len() as f32 / self.sample_rate.max(1) as f32
    }

    pub fn samples(&self) -> &[f32] {
        &self.buf
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Ход записи для интерфейса: сколько речи уже набрано, текущий уровень.
    pub fn status(&self) -> CaptureStatus {
        let mut sorted = self.levels.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let noise = percentile(&sorted, 0.1);
        let speech = self.levels.iter().filter(|&&l| l > noise + SPEECH_OVER_NOISE_DB && l > -60.0).count();
        let last = self.levels.iter().rev().take(4).fold(FLOOR_DB, |m, &l| m.max(l));
        CaptureStatus {
            seconds: self.seconds(),
            speech_seconds: speech as f32 * LEVEL_FRAME_S,
            level_db: last,
            noise_db: noise,
            clipped: self.buf.iter().any(|s| s.abs() >= 0.999),
        }
    }

    pub fn profile(&self) -> Result<VoiceProfile, &'static str> {
        let sr = self.sample_rate as f32;
        if self.sample_rate == 0 || self.seconds() < 4.0 {
            return Err("Слишком короткая запись — нужно хотя бы 10 секунд чтения");
        }
        let mut sorted = self.levels.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let noise = percentile(&sorted, 0.08);
        let speech = percentile(&sorted, 0.92);
        if speech - noise < SPEECH_OVER_NOISE_DB || speech < -65.0 {
            return Err("Не слышно голоса — проверь микрофон и усиление входа и попробуй ещё раз");
        }

        // --- кадры анализа ---
        let hop = FFT_SIZE / 2;
        let window = hann(FFT_SIZE);
        let fft = Fft::new(FFT_SIZE);
        let df = sr / FFT_SIZE as f32;
        let grid_hz = grid();
        let ng = grid_hz.len();
        // Для каждой точки сетки — диапазон бинов FFT шириной 1/48 октавы (минимум один бин).
        let bins: Vec<(usize, usize)> = grid_hz
            .iter()
            .map(|&f| {
                let lo = f * (-0.5 / PER_OCT).exp2();
                let hi = f * (0.5 / PER_OCT).exp2();
                let a = ((lo / df).round() as usize).clamp(1, FFT_SIZE / 2 - 1);
                let b = ((hi / df).round() as usize).clamp(a, FFT_SIZE / 2 - 1);
                (a, b)
            })
            .collect();
        let bin_of = |f: f32| ((f / df).round() as usize).clamp(1, FFT_SIZE / 2 - 1);
        let band = |p: &[f64], lo: f32, hi: f32| p[bin_of(lo)..=bin_of(hi)].iter().sum::<f64>();

        let mut pitch = Pitch::new(sr);
        let pitch_len = pitch.frame_len();

        let mut re = vec![0.0f32; FFT_SIZE];
        let mut im = vec![0.0f32; FFT_SIZE];
        let mut power = vec![0.0f64; FFT_SIZE / 2];
        let mut ltas = vec![0.0f64; ng];
        let mut sib_sum = vec![0.0f64; FFT_SIZE / 2];
        let mut frame_curves: Vec<Vec<f32>> = Vec::new();
        let mut f0s = Vec::new();
        let mut speech_levels = Vec::new();
        let (mut speech_frames, mut sib_frames) = (0usize, 0usize);
        let (mut sib_band_pow, mut nonsib_band_pow, mut nonsib_frames) = (0.0f64, 0.0f64, 0usize);
        let mut breath_run = 0usize;
        let mut breaths = 0usize;
        let mut band_pow = [0.0f64; 4];
        let mut rumble_pow = 0.0f64;
        let mut ref_pow = 0.0f64;
        let frame_s = hop as f32 / sr;
        let speech_thr = noise + SPEECH_OVER_NOISE_DB;

        let mut start = 0;
        while start + FFT_SIZE <= self.buf.len() {
            let frame = &self.buf[start..start + FFT_SIZE];
            let ms = frame.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / FFT_SIZE as f64;
            let level = db(ms);
            start += hop;

            for (i, (&x, &w)) in frame.iter().zip(&window).enumerate() {
                re[i] = x * w;
                im[i] = 0.0;
            }
            fft.process(&mut re, &mut im);
            for (k, p) in power.iter_mut().enumerate() {
                *p = (re[k] as f64).powi(2) + (im[k] as f64).powi(2);
            }
            let total = band(&power, 80.0, 12_000.0);
            let hf = band(&power, 4_000.0, 11_000.0);
            let low = band(&power, 150.0, 1_000.0);
            let breathy = band(&power, 2_000.0, 8_000.0);

            if level > speech_thr {
                speech_frames += 1;
                speech_levels.push(level);
                let mut curve = vec![0.0f32; ng];
                for (g, &(a, b)) in bins.iter().enumerate() {
                    let p = power[a..=b].iter().sum::<f64>() / (b - a + 1) as f64;
                    ltas[g] += p;
                    curve[g] = db(p);
                }
                frame_curves.push(curve);
                for (i, b) in band_pow.iter_mut().enumerate() {
                    let (lo, hi): (f32, f32) = [(60.0, 160.0), (160.0, 800.0), (800.0, 4_000.0), (4_000.0, 16_000.0)][i];
                    *b += band(&power, lo, hi.min(sr * 0.45));
                }
                rumble_pow += band(&power, 20.0, 60.0);
                ref_pow += band(&power, 1_000.0, 2_000.0);

                let sibilant = total > 0.0 && hf / total > 0.35;
                if sibilant {
                    sib_frames += 1;
                    for (s, &p) in sib_sum.iter_mut().zip(&power) {
                        *s += p;
                    }
                    sib_band_pow += hf;
                } else {
                    nonsib_frames += 1;
                    nonsib_band_pow += hf;
                }
                if !sibilant && start >= pitch_len {
                    let s = start - hop + FFT_SIZE / 2;
                    if s + pitch_len <= self.buf.len() {
                        if let Some(f0) = pitch.detect(&self.buf[s..s + pitch_len]) {
                            f0s.push(f0);
                        }
                    }
                }
                breath_run = 0;
            } else if level > noise + 6.0 && low > 0.0 && breathy / low > 1.0 {
                // Вдох: тихо, но заметно над шумом, и шипящий спектр без тона.
                breath_run += 1;
                if (breath_run as f32) * frame_s >= 0.15 && ((breath_run - 1) as f32) * frame_s < 0.15 {
                    breaths += 1;
                }
            } else {
                breath_run = 0;
            }
        }

        if speech_frames < 20 {
            return Err("Мало речи в записи — почитай текст вслух подольше");
        }

        // --- усреднённый спектр относительно 1–2 кГц ---
        let mut ltas_db: Vec<f32> = ltas.iter().map(|&p| db(p / speech_frames as f64)).collect();
        let ref_idx: Vec<usize> = (0..ng).filter(|&i| (1_000.0..=2_000.0).contains(&grid_hz[i])).collect();
        let ref_db = {
            let p = ref_idx.iter().map(|&i| 10f64.powf(ltas_db[i] as f64 / 10.0)).sum::<f64>() / ref_idx.len().max(1) as f64;
            db(p)
        };
        ltas_db.iter_mut().for_each(|v| *v -= ref_db);
        let fine = smooth(&ltas_db, 1.0 / 96.0);
        let broad = smooth(&ltas_db, 1.0 / 6.0);

        // --- основной тон ---
        f0s.sort_by(|a, b| a.total_cmp(b));
        let (f0, f0_low, f0_high) = if f0s.len() >= 10 {
            (percentile(&f0s, 0.5), percentile(&f0s, 0.1), percentile(&f0s, 0.9))
        } else {
            (120.0, 100.0, 150.0)
        };

        // --- резонансы: узкие пики, стоящие на месте во всей записи ---
        let mut candidates = Vec::new();
        for i in 2..ng - 2 {
            let f = grid_hz[i];
            if !(150.0..=8_000.0).contains(&f) {
                continue;
            }
            let prom = fine[i] - broad[i];
            if prom < 2.5 || fine[i] < fine[i - 1] || fine[i] < fine[i + 1] {
                continue;
            }
            // Гармоники очень ровного голоса тоже стоят на месте — их не трогаем.
            if f < 1_200.0 && f0_high / f0_low.max(1.0) < 1.25 {
                let h = f / f0;
                if (h - h.round()).abs() < 0.08 {
                    continue;
                }
            }
            let k = 8; // ±1/6 октавы для локальной проверки в каждом кадре
            let (a, b) = (i.saturating_sub(k), (i + k).min(ng - 1));
            let hits = frame_curves
                .iter()
                .filter(|c| {
                    let around = c[a..=b].iter().map(|&d| 10f64.powf(d as f64 / 10.0)).sum::<f64>() / (b - a + 1) as f64;
                    c[i] - db(around) > 1.5
                })
                .count();
            let persistence = hits as f32 / frame_curves.len() as f32;
            if persistence < 0.4 {
                continue;
            }
            // Ширина пика на половине выпирания → добротность.
            let half = fine[i] - prom * 0.5;
            let mut l = i;
            while l > 0 && fine[l] > half && i - l < 24 {
                l -= 1;
            }
            let mut r = i;
            while r + 1 < ng && fine[r] > half && r - i < 24 {
                r += 1;
            }
            let bw_oct = ((r - l).max(1)) as f32 / PER_OCT;
            let q = (1.0 / (2.0 * ((std::f32::consts::LN_2 / 2.0) * bw_oct).sinh())).clamp(2.0, 16.0);
            candidates.push(Resonance { freq_hz: f, q, prominence_db: prom, persistence });
        }
        candidates.sort_by(|a, b| (b.prominence_db * b.persistence).total_cmp(&(a.prominence_db * a.persistence)));
        let mut resonances: Vec<Resonance> = Vec::new();
        for c in candidates {
            if resonances.iter().all(|r| (c.freq_hz / r.freq_hz).log2().abs() > 0.25) {
                resonances.push(c);
            }
            if resonances.len() == 6 {
                break;
            }
        }
        resonances.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));

        // --- сибилянты ---
        let (sibilance_hz, sibilance_band_db, sibilance_excess_db) = if sib_frames >= 3 {
            let (lo, hi) = (bin_of(4_000.0), bin_of(10_500.0_f32.min(sr * 0.45)));
            // Пик сглаженного спектра «с/ш» (скользящее среднее ~1/6 октавы).
            let mut best = (6_500.0, f64::MIN);
            for k in lo..=hi {
                let w = ((k as f32) * 0.06).max(2.0) as usize;
                let (a, b) = (k.saturating_sub(w), (k + w).min(FFT_SIZE / 2 - 1));
                let p = sib_sum[a..=b].iter().sum::<f64>() / (b - a + 1) as f64;
                if p > best.1 {
                    best = (k as f32 * df, p);
                }
            }
            // Парсеваль с окном Ханна: средний квадрат полосы = 2·Σ|X|² / (N²·0.375).
            let norm = (FFT_SIZE as f64).powi(2) * 0.375 / 2.0;
            let sib = sib_band_pow / sib_frames as f64 / norm;
            let other = nonsib_band_pow / nonsib_frames.max(1) as f64 / norm;
            (best.0, db(sib), db(sib) - db(other))
        } else {
            (6_500.0, -40.0, 0.0)
        };

        speech_levels.sort_by(|a, b| a.total_cmp(b));
        let median = percentile(&speech_levels, 0.5);
        let spread = percentile(&speech_levels, 0.95) - median;
        let total_band: f64 = band_pow.iter().sum::<f64>().max(1e-20);
        let minutes = self.seconds() / 60.0;

        Ok(VoiceProfile {
            seconds: self.seconds(),
            speech_seconds: speech_frames as f32 * frame_s,
            noise_db: noise,
            speech_db: speech,
            median_db: median,
            spread_db: spread,
            f0_hz: f0,
            f0_low_hz: f0_low,
            f0_high_hz: f0_high,
            voice_type: VoiceType::from_f0(f0),
            ltas_smooth_db: broad,
            ltas_db: fine,
            grid_hz,
            resonances,
            sibilance_hz,
            sibilance_band_db,
            sibilance_excess_db,
            breaths_per_min: breaths as f32 / minutes.max(0.1),
            rumble_db: db(rumble_pow) - db(ref_pow),
            clipped: self.buf.iter().any(|s| s.abs() >= 0.999),
            band_share: std::array::from_fn(|i| (band_pow[i] / total_band) as f32),
        })
    }
}
