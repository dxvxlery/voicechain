//! Reference voice matching: WAV decoding, a voice profile of the reference recording and the
//! EQ curve that moves the own long-term voiced spectrum towards the reference one.

use crate::profile::{VoiceProfile, VoiceProfiler};
use crate::FLOOR_DB;

pub use voicechain_dsp::matcheq::{match_centres, MATCH_BANDS};

/// Decoding stops after this many seconds.
pub const MAX_WAV_SECONDS: u32 = 600;
/// The curve is limited to ±this many dB.
pub const MATCH_LIMIT_DB: f32 = 9.0;

const PROFILE_RATE: u32 = 48_000;
/// The profiler keeps 60 s; longer references are sampled in evenly spread excerpts.
const EXCERPT_SECONDS: usize = 60;
const EXCERPTS: usize = 6;
const MIN_RATE: u32 = 8_000;
const MAX_RATE: u32 = 384_000;
/// Level normalisation range, Hz.
const NORM_LO: f32 = 190.0;
const NORM_HI: f32 = 4_100.0;
/// Bandwidth assumed for the broadband noise floor when spreading it over frequency, Hz.
const NOISE_BW_HZ: f32 = 22_000.0;

const BAD_FILE: &str = "Файл WAV повреждён или обрезан — сохрани его заново";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchCurve {
    pub gains_db: [f32; MATCH_BANDS],
}

impl Default for MatchCurve {
    fn default() -> Self {
        Self { gains_db: [0.0; MATCH_BANDS] }
    }
}

#[derive(Clone, Copy)]
enum SampleKind {
    U8,
    I16,
    I24,
    I32,
    F32,
    F64,
}

struct Format {
    kind: SampleKind,
    channels: usize,
    rate: u32,
    block_align: usize,
    sample_bytes: usize,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn parse_fmt(b: &[u8]) -> Result<Format, String> {
    let mut tag = u16_at(b, 0);
    let channels = u16_at(b, 2) as usize;
    let rate = u32_at(b, 4);
    let block_align = u16_at(b, 12) as usize;
    let bits = u16_at(b, 14) as usize;
    if tag == 0xFFFE {
        // WAVE_FORMAT_EXTENSIBLE: the real format tag starts the sub-format GUID.
        if b.len() < 40 {
            return Err(BAD_FILE.into());
        }
        tag = u16_at(b, 24);
    }
    let kind = match (tag, bits) {
        (1, 8) => SampleKind::U8,
        (1, 16) => SampleKind::I16,
        (1, 24) => SampleKind::I24,
        (1, 32) => SampleKind::I32,
        (3, 32) => SampleKind::F32,
        (3, 64) => SampleKind::F64,
        _ => {
            return Err(format!(
                "Этот вид WAV не поддерживается (код формата {tag}, {bits} бит). Подойдёт несжатый PCM 16/24/32 бит или float 32 бит"
            ))
        }
    };
    if channels == 0 || channels > 8 {
        return Err(format!("В WAV {channels} каналов — поддерживается от 1 до 8"));
    }
    if !(MIN_RATE..=MAX_RATE).contains(&rate) {
        return Err(format!("Неподдерживаемая частота дискретизации WAV: {rate} Гц"));
    }
    let sample_bytes = bits / 8;
    if block_align < channels * sample_bytes {
        return Err(BAD_FILE.into());
    }
    Ok(Format { kind, channels, rate, block_align, sample_bytes })
}

fn sample(kind: SampleKind, b: &[u8]) -> f32 {
    match kind {
        SampleKind::U8 => (b[0] as f32 - 128.0) / 128.0,
        SampleKind::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
        SampleKind::I24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        SampleKind::I32 => (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64 / 2_147_483_648.0) as f32,
        SampleKind::F32 => {
            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            if v.is_finite() {
                v
            } else {
                0.0
            }
        }
        SampleKind::F64 => {
            let v = f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            if v.is_finite() {
                v as f32
            } else {
                0.0
            }
        }
    }
}

/// Decodes a RIFF/WAVE file to mono (channels averaged). PCM 8/16/24/32-bit, float 32/64,
/// WAVE_FORMAT_EXTENSIBLE, 1–8 channels; unknown chunks are skipped. Only the first
/// `MAX_WAV_SECONDS` are kept. Returns the samples and the sample rate.
pub fn decode_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Это не WAV-файл. Нужен несжатый WAV (RIFF/WAVE); MP3 и другие форматы сначала сохрани в WAV".into());
    }
    let mut fmt: Option<Format> = None;
    let mut data: Option<(usize, usize)> = None;
    let mut off = 12usize;
    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = u32_at(bytes, off + 4) as usize;
        let body = off + 8;
        let avail = bytes.len() - body;
        match id {
            b"fmt " => {
                if size < 16 || size > avail {
                    return Err(BAD_FILE.into());
                }
                fmt = Some(parse_fmt(&bytes[body..body + size])?);
            }
            b"data" => {
                // Streaming writers leave 0 or 0xFFFFFFFF until the file is finalised.
                if size == u32::MAX as usize || (size == 0 && avail > 0) {
                    data = Some((body, avail));
                    break;
                }
                if size > avail {
                    return Err(BAD_FILE.into());
                }
                data = Some((body, size));
            }
            _ => {
                if size > avail {
                    if data.is_some() && fmt.is_some() {
                        break;
                    }
                    return Err(BAD_FILE.into());
                }
            }
        }
        off = body + size + (size & 1);
    }
    let fmt = fmt.ok_or_else(|| if data.is_some() { BAD_FILE.to_string() } else { "Файл WAV пустой или повреждён: нет описания формата".to_string() })?;
    let (start, len) = data.ok_or_else(|| "В файле WAV нет звуковых данных".to_string())?;
    let frames = (len / fmt.block_align).min(fmt.rate as usize * MAX_WAV_SECONDS as usize);
    if frames == 0 {
        return Err("В файле WAV нет звуковых данных".into());
    }
    let inv = 1.0 / fmt.channels as f32;
    let out = (0..frames)
        .map(|i| {
            let frame = &bytes[start + i * fmt.block_align..];
            let sum: f32 = (0..fmt.channels).map(|c| sample(fmt.kind, &frame[c * fmt.sample_bytes..])).sum();
            sum * inv
        })
        .collect();
    Ok((out, fmt.rate))
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..50 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
        if term < sum * 1e-16 {
            break;
        }
    }
    sum
}

/// Band-limited resampling with a Kaiser-windowed sinc (cut-off at 93 % of the lower
/// Nyquist frequency, about 80 dB stop band).
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    const ZEROS: usize = 32;
    const RES: usize = 512;
    const BETA: f64 = 8.0;
    const CUTOFF: f64 = 0.93;
    let ratio = to as f64 / from as f64;
    let fc = CUTOFF * ratio.min(1.0);
    let norm = bessel_i0(BETA);
    let table: Vec<f64> = (0..=ZEROS * RES + 1)
        .map(|i| {
            let u = i as f64 / RES as f64;
            let sinc = if u == 0.0 { 1.0 } else { (std::f64::consts::PI * u).sin() / (std::f64::consts::PI * u) };
            let r = (u / ZEROS as f64).min(1.0);
            sinc * bessel_i0(BETA * (1.0 - r * r).sqrt()) / norm
        })
        .collect();
    let half = ZEROS as f64 / fc;
    let n_out = (x.len() as f64 * ratio).floor() as usize;
    let last = x.len() - 1;
    (0..n_out)
        .map(|n| {
            let pos = n as f64 / ratio;
            let lo = (pos - half).ceil().max(0.0) as usize;
            let hi = ((pos + half).floor() as usize).min(last);
            let mut acc = 0.0f64;
            for (i, &v) in x.iter().enumerate().take(hi + 1).skip(lo) {
                let u = (pos - i as f64).abs() * fc * RES as f64;
                let k = u as usize;
                if k >= ZEROS * RES {
                    continue;
                }
                let fr = u - k as f64;
                acc += v as f64 * (table[k] + (table[k + 1] - table[k]) * fr);
            }
            (acc * fc) as f32
        })
        .collect()
}

/// Up to `EXCERPT_SECONDS` of audio: the whole recording, or evenly spread excerpts with short fades.
fn excerpt(x: &[f32], rate: u32) -> Vec<f32> {
    let total = EXCERPT_SECONDS * rate as usize;
    if x.len() <= total {
        return x.to_vec();
    }
    let seg = total / EXCERPTS;
    let fade = (rate as usize / 200).max(1);
    let span = x.len() - seg;
    let mut out = Vec::with_capacity(seg * EXCERPTS);
    for i in 0..EXCERPTS {
        let s = span * i / (EXCERPTS - 1);
        out.extend(x[s..s + seg].iter().enumerate().map(|(j, &v)| {
            let edge = j.min(seg - 1 - j);
            if edge < fade {
                v * edge as f32 / fade as f32
            } else {
                v
            }
        }));
    }
    out
}

/// Voice profile of a reference recording at any rate (resampled to 48 kHz for the profiler).
pub fn reference_profile(samples: &[f32], rate: u32) -> Result<VoiceProfile, String> {
    if !(MIN_RATE..=MAX_RATE).contains(&rate) {
        return Err(format!("Неподдерживаемая частота дискретизации: {rate} Гц"));
    }
    if samples.len() < 5 * rate as usize {
        return Err("Образец слишком короткий — нужно хотя бы 10–20 секунд речи".into());
    }
    let part = excerpt(samples, rate);
    let audio = resample(&part, rate, PROFILE_RATE);
    let mut profiler = VoiceProfiler::new(PROFILE_RATE);
    profiler.push(&audio);
    profiler.profile().map_err(|e| {
        if e.starts_with("Мало речи") {
            "В образце мало речи — нужно 20–60 секунд, где говорит один человек, без музыки".to_string()
        } else if e.starts_with("Слишком короткая") {
            "Образец слишком короткий — нужно хотя бы 10–20 секунд речи".to_string()
        } else {
            "В образце не удалось выделить голос — нужна запись, где голос звучит отчётливо, без музыки, с паузами между фразами".to_string()
        }
    })
}

fn smoothstep(x: f32) -> f32 {
    let x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
    x * x * (3.0 - 2.0 * x)
}

/// Long-term voiced level per 1/3-octave band, dB relative to the 1–2 kHz average.
fn band_levels(p: &VoiceProfile) -> [f32; MATCH_BANDS] {
    let c = match_centres();
    let edge = (1.0f32 / 6.0).exp2();
    std::array::from_fn(|k| {
        let (lo, hi) = (c[k] / edge, c[k] * edge);
        let (mut sum, mut n) = (0.0f64, 0usize);
        for (&f, &d) in p.grid_hz.iter().zip(&p.ltas_db) {
            if f >= lo && f < hi && d.is_finite() {
                sum += 10f64.powf(d as f64 / 10.0);
                n += 1;
            }
        }
        if n == 0 || sum <= 0.0 {
            FLOOR_DB
        } else {
            (10.0 * (sum / n as f64).log10()) as f32
        }
    })
}

/// Rough noise floor on the same scale as `ltas_db`: the broadband noise level spread
/// evenly over `NOISE_BW_HZ` (white noise), against the speech level spread like the spectrum.
fn noise_floor(p: &VoiceProfile) -> f32 {
    if !(p.noise_db.is_finite() && p.median_db.is_finite()) || p.noise_db <= FLOOR_DB + 1.0 {
        return FLOOR_DB;
    }
    let g = &p.grid_hz;
    let n = g.len().min(p.ltas_db.len());
    if n < 3 {
        return FLOOR_DB;
    }
    let mut total = 0.0f64;
    for i in 0..n {
        let (a, b) = (g[i.saturating_sub(1)], g[(i + 1).min(n - 1)]);
        let df = (b - a) as f64 / if i == 0 || i == n - 1 { 1.0 } else { 2.0 };
        if p.ltas_db[i].is_finite() {
            total += 10f64.powf(p.ltas_db[i] as f64 / 10.0) * df;
        }
    }
    if !(total > 0.0) {
        return FLOOR_DB;
    }
    // Mean power of speech frames sits a little above their median level.
    let speech = p.median_db + 2.0;
    p.noise_db - speech + (10.0 * total.log10()) as f32 - 10.0 * NOISE_BW_HZ.log10()
}

/// How far a band can be trusted (0..1): enough above the noise floor and not empty.
fn level_weight(level: f32, floor: f32) -> f32 {
    smoothstep((level - floor - 3.0) / 9.0) * smoothstep((level + 60.0) / 12.0)
}

/// Fade below ~70 Hz and above ~14 kHz, where room, mic and codec differences dominate.
fn freq_weight(f: f32) -> f32 {
    smoothstep((f / 55.0).log2() / (80.0f32 / 55.0).log2()) * smoothstep((17_000.0 / f).log2() / (17_000.0f32 / 12_000.0).log2())
}

/// EQ curve (dB per band) that gives the own voice the reference timbre: reference − own on
/// the band centres, smoothed to ~1/2 octave, level-normalised (mean 0 dB over 200–4000 Hz),
/// faded to 0 where either spectrum is unreliable, limited to ±`MATCH_LIMIT_DB`.
pub fn match_curve(own: &VoiceProfile, reference: &VoiceProfile) -> MatchCurve {
    let centres = match_centres();
    let (lo, hi) = (band_levels(own), band_levels(reference));
    let (lo_floor, hi_floor) = (noise_floor(own), noise_floor(reference));
    let w: [f32; MATCH_BANDS] = std::array::from_fn(|k| {
        freq_weight(centres[k]) * level_weight(lo[k], lo_floor) * level_weight(hi[k], hi_floor)
    });
    let diff: [f32; MATCH_BANDS] = std::array::from_fn(|k| hi[k] - lo[k]);

    // Smoothing over neighbours, weighted by trust so unreliable bands do not leak in.
    const KERNEL: [f32; 3] = [0.25, 0.5, 0.25];
    let smooth: [f32; MATCH_BANDS] = std::array::from_fn(|k| {
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for (j, kw) in KERNEL.iter().enumerate() {
            let Some(i) = (k + j).checked_sub(1).filter(|&i| i < MATCH_BANDS) else { continue };
            num += kw * w[i] * diff[i];
            den += kw * w[i];
        }
        if den > 1e-6 {
            num / den
        } else {
            0.0
        }
    });

    let (mut num, mut den) = (0.0f32, 0.0f32);
    for k in 0..MATCH_BANDS {
        if (NORM_LO..=NORM_HI).contains(&centres[k]) {
            num += w[k] * smooth[k];
            den += w[k];
        }
    }
    let offset = if den > 1e-6 { num / den } else { 0.0 };

    let gains_db = std::array::from_fn(|k| {
        let g = (smooth[k] - offset) * w[k];
        if g.is_finite() {
            g.clamp(-MATCH_LIMIT_DB, MATCH_LIMIT_DB)
        } else {
            0.0
        }
    });
    MatchCurve { gains_db }
}
