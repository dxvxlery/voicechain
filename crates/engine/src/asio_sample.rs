// Форматы сэмплов ASIO (ASIOSampleType). Поддерживаем только little-endian — других на Windows не бывает.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AsioSample {
    I16,
    I24,
    I32,
    F32,
    F64,
    /// 32-битный контейнер, значимые младшие N бит (ASIOSTInt32LSB16/18/20/24).
    I32Low(u8),
}

impl AsioSample {
    pub fn from_raw(t: i32) -> Option<Self> {
        Some(match t {
            16 => AsioSample::I16,
            17 => AsioSample::I24,
            18 => AsioSample::I32,
            19 => AsioSample::F32,
            20 => AsioSample::F64,
            24 => AsioSample::I32Low(16),
            25 => AsioSample::I32Low(18),
            26 => AsioSample::I32Low(20),
            27 => AsioSample::I32Low(24),
            _ => return None,
        })
    }

    pub fn bytes(self) -> usize {
        match self {
            AsioSample::I16 => 2,
            AsioSample::I24 => 3,
            AsioSample::F64 => 8,
            _ => 4,
        }
    }
}

/// Читает `out.len()` сэмплов одного канала из буфера драйвера.
pub(crate) fn read(kind: AsioSample, src: &[u8], out: &mut [f32]) {
    let n = out.len().min(src.len() / kind.bytes());
    match kind {
        AsioSample::I16 => {
            for (o, b) in out[..n].iter_mut().zip(src.chunks_exact(2)) {
                *o = i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0;
            }
        }
        AsioSample::I24 => {
            for (o, b) in out[..n].iter_mut().zip(src.chunks_exact(3)) {
                let v = ((b[0] as i32) << 8) | ((b[1] as i32) << 16) | ((b[2] as i32) << 24);
                *o = v as f32 / 2_147_483_648.0;
            }
        }
        AsioSample::I32 => {
            for (o, b) in out[..n].iter_mut().zip(src.chunks_exact(4)) {
                *o = i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0;
            }
        }
        AsioSample::F32 => {
            for (o, b) in out[..n].iter_mut().zip(src.chunks_exact(4)) {
                *o = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            }
        }
        AsioSample::F64 => {
            for (o, b) in out[..n].iter_mut().zip(src.chunks_exact(8)) {
                *o = f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32;
            }
        }
        AsioSample::I32Low(bits) => {
            let scale = 1.0 / (1u32 << (bits - 1)) as f32;
            for (o, b) in out[..n].iter_mut().zip(src.chunks_exact(4)) {
                *o = i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 * scale;
            }
        }
    }
    out[n..].fill(0.0);
}

/// Пишет сэмплы одного канала в буфер драйвера.
pub(crate) fn write(kind: AsioSample, src: &[f32], dst: &mut [u8]) {
    let n = src.len().min(dst.len() / kind.bytes());
    let clean = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    match kind {
        AsioSample::I16 => {
            for (&v, b) in src[..n].iter().zip(dst.chunks_exact_mut(2)) {
                b.copy_from_slice(&((clean(v) * 32_767.0).round() as i16).to_le_bytes());
            }
        }
        AsioSample::I24 => {
            for (&v, b) in src[..n].iter().zip(dst.chunks_exact_mut(3)) {
                let x = (clean(v) * 8_388_607.0).round() as i32;
                b[0] = x as u8;
                b[1] = (x >> 8) as u8;
                b[2] = (x >> 16) as u8;
            }
        }
        AsioSample::I32 => {
            for (&v, b) in src[..n].iter().zip(dst.chunks_exact_mut(4)) {
                b.copy_from_slice(&((clean(v) as f64 * 2_147_483_647.0).round() as i32).to_le_bytes());
            }
        }
        AsioSample::F32 => {
            for (&v, b) in src[..n].iter().zip(dst.chunks_exact_mut(4)) {
                b.copy_from_slice(&clean(v).to_le_bytes());
            }
        }
        AsioSample::F64 => {
            for (&v, b) in src[..n].iter().zip(dst.chunks_exact_mut(8)) {
                b.copy_from_slice(&(clean(v) as f64).to_le_bytes());
            }
        }
        AsioSample::I32Low(bits) => {
            let scale = ((1u32 << (bits - 1)) - 1) as f32;
            for (&v, b) in src[..n].iter().zip(dst.chunks_exact_mut(4)) {
                b.copy_from_slice(&((clean(v) * scale).round() as i32).to_le_bytes());
            }
        }
    }
}

/// Выбирает размер буфера, который примет драйвер: ближайший к желаемому в пределах [min, max]
/// с учётом шага (`granularity`: -1 — степени двойки, 0 — только preferred).
pub(crate) fn pick_buffer(wanted: u32, min: i32, max: i32, preferred: i32, granularity: i32) -> u32 {
    let (min, max) = (min.max(1) as u32, max.max(min.max(1)) as u32);
    let pref = (preferred.max(1) as u32).clamp(min, max);
    if min == max || granularity == 0 {
        return pref;
    }
    let w = wanted.clamp(min, max);
    if granularity < 0 {
        let mut best = pref;
        let mut p = 1u32;
        while p <= max {
            if p >= min && p.abs_diff(w) < best.abs_diff(w) {
                best = p;
            }
            p <<= 1;
        }
        return best;
    }
    let g = granularity as u32;
    let k = (w - min + g / 2) / g;
    (min + k * g).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_every_kind() {
        let src: Vec<f32> = (0..64).map(|i| ((i as f32) * 0.21).sin() * 0.9).collect();
        for raw in [16, 17, 18, 19, 20, 24, 25, 26, 27] {
            let kind = AsioSample::from_raw(raw).unwrap();
            let mut bytes = vec![0u8; src.len() * kind.bytes()];
            write(kind, &src, &mut bytes);
            let mut back = vec![0.0; src.len()];
            read(kind, &bytes, &mut back);
            let tol = if matches!(kind, AsioSample::I32Low(_) | AsioSample::I16) { 1e-4 } else { 1e-5 };
            for (a, b) in src.iter().zip(&back) {
                assert!((a - b).abs() < tol, "{kind:?}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn unknown_and_big_endian_are_rejected() {
        for raw in [0, 1, 2, 3, 8, 11, 21, 99] {
            assert!(AsioSample::from_raw(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn clipping_and_nan_are_safe() {
        let mut bytes = [0u8; 12];
        write(AsioSample::I32, &[2.0, -2.0, f32::NAN], &mut bytes);
        let mut back = [0.0f32; 3];
        read(AsioSample::I32, &bytes, &mut back);
        assert!((back[0] - 1.0).abs() < 1e-6 && (back[1] + 1.0).abs() < 1e-6 && back[2] == 0.0);
    }

    #[test]
    fn buffer_pick_respects_driver_limits() {
        // Драйвер с фиксированным буфером (min == max) — берём его, что бы ни просили.
        assert_eq!(pick_buffer(32, 256, 256, 256, 0), 256);
        // Степени двойки.
        assert_eq!(pick_buffer(64, 32, 2048, 256, -1), 64);
        assert_eq!(pick_buffer(100, 32, 2048, 256, -1), 128);
        assert_eq!(pick_buffer(16, 32, 2048, 256, -1), 32);
        // Шаг 8.
        assert_eq!(pick_buffer(70, 16, 1024, 256, 8), 72);
        assert_eq!(pick_buffer(5000, 16, 1024, 256, 8), 1024);
        // Только preferred.
        assert_eq!(pick_buffer(64, 32, 1024, 192, 0), 192);
    }
}
