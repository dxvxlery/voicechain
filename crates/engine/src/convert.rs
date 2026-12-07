#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleKind {
    F32,
    I16,
    I24,
    I32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamFormat {
    pub kind: SampleKind,
    pub channels: u16,
    pub rate: u32,
    pub block_align: u16,
}

impl StreamFormat {
    pub fn sample_bytes(&self) -> usize {
        match self.kind {
            SampleKind::F32 | SampleKind::I32 => 4,
            SampleKind::I24 => 3,
            SampleKind::I16 => 2,
        }
    }
}

const TAG_PCM: u16 = 1;
const TAG_FLOAT: u16 = 3;
const TAG_EXTENSIBLE: u16 = 0xFFFE;
const SUB_PCM: u32 = 1;
const SUB_FLOAT: u32 = 3;
const SUB_TAIL: [u8; 12] = [0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];
pub(crate) const EXTENSIBLE_LEN: usize = 40;

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn wr16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn wr32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

pub(crate) fn wave_format_len(tag: u16) -> usize {
    if tag == TAG_EXTENSIBLE {
        EXTENSIBLE_LEN
    } else {
        18
    }
}

pub(crate) fn parse_format(b: &[u8]) -> Option<StreamFormat> {
    if b.len() < 16 {
        return None;
    }
    let tag = rd16(b, 0);
    let channels = rd16(b, 2);
    let rate = rd32(b, 4);
    let block_align = rd16(b, 12);
    let float = match tag {
        TAG_PCM => false,
        TAG_FLOAT => true,
        TAG_EXTENSIBLE => {
            if b.len() < EXTENSIBLE_LEN || b[28..40] != SUB_TAIL {
                return None;
            }
            match rd32(b, 24) {
                SUB_PCM => false,
                SUB_FLOAT => true,
                _ => return None,
            }
        }
        _ => return None,
    };
    if channels == 0 || block_align == 0 || !block_align.is_multiple_of(channels) {
        return None;
    }
    let kind = match (float, block_align / channels) {
        (true, 4) => SampleKind::F32,
        (false, 2) => SampleKind::I16,
        (false, 3) => SampleKind::I24,
        (false, 4) => SampleKind::I32,
        _ => return None,
    };
    Some(StreamFormat { kind, channels, rate, block_align })
}

#[repr(C, align(8))]
pub(crate) struct WaveBuf(pub [u8; EXTENSIBLE_LEN]);

pub(crate) fn extensible(kind: SampleKind, valid_bits: u16, channels: u16, rate: u32) -> WaveBuf {
    let bytes: u16 = match kind {
        SampleKind::F32 | SampleKind::I32 => 4,
        SampleKind::I24 => 3,
        SampleKind::I16 => 2,
    };
    let block_align = channels * bytes;
    let mask: u32 = match channels {
        1 => 0x4,
        n if n < 32 => (1u32 << n) - 1,
        _ => 0,
    };
    let mut b = [0u8; EXTENSIBLE_LEN];
    wr16(&mut b, 0, TAG_EXTENSIBLE);
    wr16(&mut b, 2, channels);
    wr32(&mut b, 4, rate);
    wr32(&mut b, 8, rate * block_align as u32);
    wr16(&mut b, 12, block_align);
    wr16(&mut b, 14, bytes * 8);
    wr16(&mut b, 16, 22);
    wr16(&mut b, 18, valid_bits);
    wr32(&mut b, 20, mask);
    wr32(&mut b, 24, if kind == SampleKind::F32 { SUB_FLOAT } else { SUB_PCM });
    b[28..40].copy_from_slice(&SUB_TAIL);
    WaveBuf(b)
}

fn decode(kind: SampleKind, b: &[u8]) -> f32 {
    match kind {
        SampleKind::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        SampleKind::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        SampleKind::I24 => {
            let v = ((b[0] as i32) << 8) | ((b[1] as i32) << 16) | ((b[2] as i32) << 24);
            v as f32 / 2_147_483_648.0
        }
        SampleKind::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
    }
}

fn encode(kind: SampleKind, v: f32, b: &mut [u8]) {
    let v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    match kind {
        SampleKind::F32 => b[..4].copy_from_slice(&v.to_le_bytes()),
        SampleKind::I16 => b[..2].copy_from_slice(&((v * 32767.0).round() as i16).to_le_bytes()),
        SampleKind::I24 => {
            let x = (v * 8_388_607.0).round() as i32;
            b[0] = x as u8;
            b[1] = (x >> 8) as u8;
            b[2] = (x >> 16) as u8;
        }
        SampleKind::I32 => {
            let x = (v as f64 * 2_147_483_647.0).round() as i32;
            b[..4].copy_from_slice(&x.to_le_bytes());
        }
    }
}

pub(crate) fn to_mono(fmt: &StreamFormat, bytes: &[u8], channel: Option<u16>, out: &mut [f32]) {
    let align = fmt.block_align as usize;
    let sb = fmt.sample_bytes();
    let ch = fmt.channels as usize;
    let frames = out.len().min(bytes.len() / align);
    match channel {
        Some(c) => {
            let off = (c as usize).min(ch - 1) * sb;
            for (f, o) in out[..frames].iter_mut().enumerate() {
                *o = decode(fmt.kind, &bytes[f * align + off..]);
            }
        }
        None => {
            let inv = 1.0 / ch as f32;
            for (f, o) in out[..frames].iter_mut().enumerate() {
                let base = f * align;
                let mut s = 0.0;
                for c in 0..ch {
                    s += decode(fmt.kind, &bytes[base + c * sb..]);
                }
                *o = s * inv;
            }
        }
    }
    out[frames..].fill(0.0);
}

pub(crate) fn from_mono(fmt: &StreamFormat, src: &[f32], bytes: &mut [u8]) {
    let align = fmt.block_align as usize;
    let sb = fmt.sample_bytes();
    let frames = src.len().min(bytes.len() / align);
    for (f, &v) in src[..frames].iter().enumerate() {
        let base = f * align;
        for c in 0..fmt.channels as usize {
            encode(fmt.kind, v, &mut bytes[base + c * sb..]);
        }
    }
}

pub(crate) fn db_to_lin(db: f32) -> f32 {
    if !db.is_finite() || db <= -120.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

pub(crate) fn lin_to_db(x: f32) -> f32 {
    if !x.is_finite() || x <= 1e-6 {
        -120.0
    } else {
        20.0 * x.log10()
    }
}

pub(crate) fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |m, &s| {
        let a = s.abs();
        if a > m {
            a
        } else {
            m
        }
    })
}

pub(crate) struct GainRamp {
    cur: f32,
}

impl GainRamp {
    pub fn new(start: f32) -> Self {
        Self { cur: start }
    }

    pub fn apply(&mut self, target: f32, buf: &mut [f32]) {
        if buf.is_empty() {
            return;
        }
        if (target - self.cur).abs() < 1e-5 {
            self.cur = target;
            if (target - 1.0).abs() > 1e-6 {
                buf.iter_mut().for_each(|s| *s *= target);
            }
            return;
        }
        let step = (target - self.cur) / buf.len() as f32;
        for s in buf.iter_mut() {
            self.cur += step;
            *s *= self.cur;
        }
        self.cur = target;
    }
}

/// Мягкое ограничение для наушников: до −1 дБ звук не трогаем, выше плавно подводим к 0 дБ
/// вместо жёсткого цифрового клиппинга (нужно при большом усилении монитора).
pub(crate) fn soft_clip(buf: &mut [f32]) {
    const KNEE: f32 = 0.891;
    const SPAN: f32 = 1.0 - KNEE;
    for s in buf.iter_mut() {
        let a = s.abs();
        if a > KNEE {
            *s = s.signum() * (KNEE + SPAN * ((a - KNEE) / SPAN).tanh());
        }
    }
}

/// Плавный переход наушников между обработанным и сырым звуком (без щелчка).
pub(crate) struct MonitorBlend {
    raw: f32,
    step: f32,
}

impl MonitorBlend {
    pub fn new(rate: f32, start_raw: bool) -> Self {
        Self { raw: if start_raw { 1.0 } else { 0.0 }, step: 1.0 / (0.01 * rate.max(1.0)) }
    }

    pub fn mix(&mut self, raw: &[f32], processed: &[f32], want_raw: bool, out: &mut [f32]) {
        let target = if want_raw { 1.0 } else { 0.0 };
        if self.raw == target {
            out.copy_from_slice(if want_raw { raw } else { processed });
            return;
        }
        for ((o, &r), &p) in out.iter_mut().zip(raw).zip(processed) {
            self.raw = if target > self.raw { (self.raw + self.step).min(1.0) } else { (self.raw - self.step).max(0.0) };
            *o = p + (r - p) * self.raw;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_clip_keeps_quiet_and_caps_loud() {
        let mut b = [0.5f32, -0.8, 0.89, 1.5, -4.0, 16.0];
        soft_clip(&mut b);
        assert_eq!(&b[..3], &[0.5, -0.8, 0.89]);
        assert!(b[3] > 0.95 && b[3] < 1.0);
        assert!(b[4] < -0.99 && b[4] >= -1.0);
        assert!(b[5] <= 1.0);
    }

    #[test]
    fn monitor_blend_glides_then_settles() {
        let mut b = MonitorBlend::new(48_000.0, false);
        let raw = [1.0f32; 64];
        let processed = [0.0f32; 64];
        let mut out = [0.0f32; 64];
        b.mix(&raw, &processed, false, &mut out);
        assert!(out.iter().all(|&v| v == 0.0));
        b.mix(&raw, &processed, true, &mut out);
        assert!(out[0] > 0.0 && out[0] < 0.01, "first sample only starts the fade: {}", out[0]);
        assert!(out.windows(2).all(|w| w[1] >= w[0]));
        for _ in 0..20 {
            b.mix(&raw, &processed, true, &mut out);
        }
        assert!(out.iter().all(|&v| v == 1.0));
    }

    #[test]
    fn extensible_formats_parse_back() {
        for (kind, valid) in [(SampleKind::F32, 32), (SampleKind::I32, 32), (SampleKind::I32, 24), (SampleKind::I16, 16)] {
            let w = extensible(kind, valid, 2, 48_000);
            let f = parse_format(&w.0).expect("parse");
            assert_eq!(f.kind, kind);
            assert_eq!(f.channels, 2);
            assert_eq!(f.rate, 48_000);
        }
    }

    #[test]
    fn mono_roundtrip_every_kind() {
        for kind in [SampleKind::F32, SampleKind::I16, SampleKind::I24, SampleKind::I32] {
            let w = extensible(kind, 0, 2, 48_000);
            let f = parse_format(&w.0).expect("parse");
            let src: Vec<f32> = (0..64).map(|i| ((i as f32) * 0.1).sin() * 0.8).collect();
            let mut bytes = vec![0u8; src.len() * f.block_align as usize];
            from_mono(&f, &src, &mut bytes);
            let mut back = vec![0.0; src.len()];
            to_mono(&f, &bytes, None, &mut back);
            for (a, b) in src.iter().zip(&back) {
                assert!((a - b).abs() < 1e-3, "{kind:?}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn channel_select_and_average() {
        let f = StreamFormat { kind: SampleKind::F32, channels: 2, rate: 48_000, block_align: 8 };
        let mut bytes = Vec::new();
        for _ in 0..4 {
            bytes.extend_from_slice(&0.5f32.to_le_bytes());
            bytes.extend_from_slice(&(-0.25f32).to_le_bytes());
        }
        let mut out = [0.0; 4];
        to_mono(&f, &bytes, Some(1), &mut out);
        assert!(out.iter().all(|&v| (v + 0.25).abs() < 1e-6));
        to_mono(&f, &bytes, None, &mut out);
        assert!(out.iter().all(|&v| (v - 0.125).abs() < 1e-6));
    }

    #[test]
    fn gain_ramp_lands_on_target() {
        let mut g = GainRamp::new(1.0);
        let mut buf = [1.0f32; 32];
        g.apply(0.0, &mut buf);
        assert!(buf[31].abs() < 1e-6);
        assert!(buf[0] > 0.9);
        let mut buf = [1.0f32; 8];
        g.apply(0.0, &mut buf);
        assert!(buf.iter().all(|&v| v == 0.0));
    }
}
