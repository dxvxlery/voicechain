//! Reference matching: WAV decoding, reference profiles at any rate, the match curve.

use voicechain_analysis::{decode_wav, match_centres, match_curve, reference_profile, VoiceProfile, MATCH_BANDS, MATCH_LIMIT_DB};

// ------------------------------------------------------------------ WAV

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn fmt_body(tag: u16, channels: u16, rate: u32, bits: u16, extensible: bool) -> Vec<u8> {
    let align = channels * bits / 8;
    let mut b = Vec::new();
    b.extend((if extensible { 0xFFFE } else { tag }).to_le_bytes());
    b.extend(channels.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * align as u32).to_le_bytes());
    b.extend(align.to_le_bytes());
    b.extend(bits.to_le_bytes());
    if extensible {
        b.extend(22u16.to_le_bytes());
        b.extend(bits.to_le_bytes());
        b.extend(3u32.to_le_bytes());
        b.extend(tag.to_le_bytes());
        b.extend([0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    }
    b
}

fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let mut v = b"RIFF".to_vec();
    v.extend(((body.len() + 4) as u32).to_le_bytes());
    v.extend(b"WAVE");
    v.extend(body);
    v
}

fn wav(tag: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    riff(&[chunk(b"fmt ", &fmt_body(tag, channels, rate, bits, false)), chunk(b"data", data)])
}

fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn decodes_int_pcm_16_24_32() {
    let d16: Vec<u8> = [0i16, 16_384, -32_768, 32_767].iter().flat_map(|v| v.to_le_bytes()).collect();
    let (s, r) = decode_wav(&wav(1, 1, 44_100, 16, &d16)).unwrap();
    assert_eq!(r, 44_100);
    assert!(close(&s, &[0.0, 0.5, -1.0, 32_767.0 / 32_768.0]), "{s:?}");

    let d24: Vec<u8> = [0x40_0000i32, -0x80_0000, -1].iter().flat_map(|v| v.to_le_bytes()[..3].to_vec()).collect();
    let (s, _) = decode_wav(&wav(1, 1, 48_000, 24, &d24)).unwrap();
    assert!(close(&s, &[0.5, -1.0, -1.0 / 8_388_608.0]), "{s:?}");

    let d32: Vec<u8> = [1i32 << 30, i32::MIN].iter().flat_map(|v| v.to_le_bytes()).collect();
    let (s, _) = decode_wav(&wav(1, 1, 96_000, 32, &d32)).unwrap();
    assert!(close(&s, &[0.5, -1.0]), "{s:?}");
}

#[test]
fn decodes_float_and_extensible() {
    let f: Vec<u8> = [0.25f32, -0.75, f32::NAN].iter().flat_map(|v| v.to_le_bytes()).collect();
    let (s, _) = decode_wav(&wav(3, 1, 48_000, 32, &f)).unwrap();
    assert!(close(&s, &[0.25, -0.75, 0.0]), "{s:?}");

    // Extensible, stereo 24-bit PCM.
    let d: Vec<u8> = [0x40_0000i32, 0x20_0000].iter().flat_map(|v| v.to_le_bytes()[..3].to_vec()).collect();
    let file = riff(&[chunk(b"fmt ", &fmt_body(1, 2, 48_000, 24, true)), chunk(b"data", &d)]);
    let (s, r) = decode_wav(&file).unwrap();
    assert_eq!(r, 48_000);
    assert!(close(&s, &[0.375]), "{s:?}");

    // Extensible float.
    let file = riff(&[chunk(b"fmt ", &fmt_body(3, 1, 32_000, 32, true)), chunk(b"data", &f[..8])]);
    let (s, _) = decode_wav(&file).unwrap();
    assert!(close(&s, &[0.25, -0.75]), "{s:?}");
}

#[test]
fn stereo_and_multichannel_are_downmixed() {
    let d: Vec<u8> = [16_384i16, 0, -16_384, -16_384].iter().flat_map(|v| v.to_le_bytes()).collect();
    let (s, _) = decode_wav(&wav(1, 2, 48_000, 16, &d)).unwrap();
    assert!(close(&s, &[0.25, -0.5]), "{s:?}");

    let d: Vec<u8> = (0..8).flat_map(|c| (if c == 0 { 32_767i16 } else { 0 }).to_le_bytes()).collect();
    let (s, _) = decode_wav(&wav(1, 8, 48_000, 16, &d)).unwrap();
    assert!(close(&s, &[32_767.0 / 32_768.0 / 8.0]), "{s:?}");

    let d = vec![0u8; 18];
    assert!(decode_wav(&wav(1, 9, 48_000, 16, &d)).is_err(), "9 channels");
}

#[test]
fn skips_unknown_and_odd_chunks() {
    let d: Vec<u8> = [8_192i16, -8_192, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let file = riff(&[
        chunk(b"JUNK", &[1, 2, 3]),
        chunk(b"fmt ", &fmt_body(1, 1, 22_050, 16, false)),
        chunk(b"LIST", b"INFOISFT\x05\x00\x00\x00abcde"),
        chunk(b"data", &d),
        chunk(b"cue ", &[9; 5]),
    ]);
    let (s, r) = decode_wav(&file).unwrap();
    assert_eq!(r, 22_050);
    assert!(close(&s, &[0.25, -0.25, 0.0]), "{s:?}");

    // 8-bit data with an odd length and its pad byte, then another chunk.
    let file = riff(&[chunk(b"fmt ", &fmt_body(1, 1, 8_000, 8, false)), chunk(b"data", &[128, 192, 64]), chunk(b"bext", &[0; 3])]);
    let (s, _) = decode_wav(&file).unwrap();
    assert!(close(&s, &[0.0, 0.5, -0.5]), "{s:?}");
}

#[test]
fn rejects_truncated_and_garbage() {
    let d: Vec<u8> = vec![0; 2000];
    let good = wav(1, 1, 48_000, 16, &d);
    assert!(decode_wav(&good).is_ok());

    // Data shorter than declared.
    let cut = &good[..good.len() - 100];
    let e = decode_wav(cut).unwrap_err();
    assert!(e.contains("обрезан"), "{e}");
    // Cut inside the format chunk.
    assert!(decode_wav(&good[..20]).is_err());
    assert!(decode_wav(&good[..30]).is_err());
    // No data chunk at all.
    assert!(decode_wav(&riff(&[chunk(b"fmt ", &fmt_body(1, 1, 48_000, 16, false))])).is_err());
    // Not a WAV.
    assert!(decode_wav(b"ID3\x04\x00\x00\x00\x00\x00\x00garbage garbage").is_err());
    assert!(decode_wav(&[]).is_err());
    let mut noise = vec![0u8; 4096];
    let mut x = 7u32;
    for b in noise.iter_mut() {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *b = (x >> 24) as u8;
    }
    assert!(decode_wav(&noise).is_err());
    // Compressed formats are refused with a message.
    let e = decode_wav(&wav(2, 1, 48_000, 4, &[0; 64])).unwrap_err();
    assert!(e.contains("не поддерживается"), "{e}");
    // Absurd rate.
    assert!(decode_wav(&wav(1, 1, 1_000, 16, &[0; 64])).is_err());
}

#[test]
fn keeps_only_the_first_ten_minutes() {
    let d = vec![128u8; 8_000 * 601];
    let (s, r) = decode_wav(&wav(1, 1, 8_000, 8, &d)).unwrap();
    assert_eq!(r, 8_000);
    assert_eq!(s.len(), 8_000 * 600);
}

// ------------------------------------------------------------------ profiles and curve

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f64 / (1u64 << 24) as f64 * 2.0 - 1.0
    }
}

/// Spectral envelope of the synthetic voice: −6 dB/oct above 500 Hz with two formants.
fn envelope(f: f64) -> f64 {
    let bump = |fc: f64, h: f64| h * (-(f / fc).log2().powi(2) / 0.08).exp();
    (1.0 + bump(700.0, 1.5) + bump(2_500.0, 0.8)) / (1.0 + (f / 500.0).powi(2)).sqrt()
}

/// Voiced "reading": harmonic syllables with gliding pitch, every sixth syllable a pause,
/// faint white noise. Defined in continuous time, so any rate gives the same sound;
/// `tilt` adds dB per decade around 1 kHz.
fn synth(rate: u32, seconds: f64, tilt: f64) -> Vec<f32> {
    let sr = rate as f64;
    let n = (sr * seconds) as usize;
    let fmax = 15_500.0f64.min(0.45 * sr);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D ^ rate as u64);
    let mut amps = [0.0f64; 160];
    let (mut kmax, mut phase) = (0usize, 0.0f64);
    let tau = 2.0 * std::f64::consts::PI;
    (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let f0 = 120.0 * (1.0 + 0.08 * (tau * 0.7 * t).sin() + 0.04 * (tau * 3.1 * t).sin());
            if i % 32 == 0 {
                kmax = ((fmax / f0) as usize).min(159);
                for (k, a) in amps.iter_mut().enumerate().take(kmax + 1).skip(1) {
                    let f = k as f64 * f0;
                    *a = envelope(f) * 10f64.powf(tilt * (f / 1000.0).log10() / 20.0);
                }
            }
            phase = (phase + tau * f0 / sr) % tau;
            let syl = t / 0.25;
            let gate = if (syl as usize) % 6 == 5 { 0.0 } else { (std::f64::consts::PI * syl.fract()).sin().sqrt() };
            let (c2, mut prev, mut cur) = (2.0 * phase.cos(), 0.0, phase.sin());
            let mut acc = 0.0;
            for &a in &amps[1..=kmax] {
                acc += a * cur;
                (prev, cur) = (cur, c2 * cur - prev);
            }
            (0.05 * gate * acc + 3e-4 * rng.next()) as f32
        })
        .collect()
}

fn profile_of(rate: u32, seconds: f64, tilt: f64) -> VoiceProfile {
    reference_profile(&synth(rate, seconds, tilt), rate).unwrap_or_else(|e| panic!("{rate} Hz: {e}"))
}

#[test]
fn band_constants_are_shared_with_dsp() {
    assert_eq!(MATCH_BANDS, voicechain_dsp::MATCH_BANDS);
    assert_eq!(match_centres(), voicechain_dsp::match_centres());
    assert!(MATCH_LIMIT_DB <= voicechain_dsp::MATCH_MAX_DB);
}

#[test]
fn same_voice_at_other_rates_gives_a_flat_curve() {
    let own = profile_of(48_000, 20.0, 0.0);
    let same = match_curve(&own, &own);
    assert!(same.gains_db.iter().all(|&g| g == 0.0), "{:?}", same.gains_db);
    for rate in [44_100u32, 96_000, 32_000] {
        let reference = profile_of(rate, 20.0, 0.0);
        let c = match_curve(&own, &reference);
        let worst = c.gains_db.iter().fold(0.0f32, |m, g| m.max(g.abs()));
        eprintln!("same voice at {rate} Hz: worst band {worst:.2} dB");
        let top = if rate == 32_000 { 12_000.0 } else { f32::MAX };
        for (k, &g) in c.gains_db.iter().enumerate() {
            if match_centres()[k] <= top {
                assert!(g.abs() < 0.5, "{rate} Hz band {} Hz: {g:.2} dB", match_centres()[k]);
            }
        }
    }
}

#[test]
fn low_rate_reference_fades_the_empty_top() {
    let own = profile_of(48_000, 20.0, 0.0);
    let reference = profile_of(16_000, 20.0, 0.0);
    let c = match_curve(&own, &reference);
    eprintln!("16 kHz reference curve: {:?}", c.gains_db.map(|g| (g * 10.0).round() / 10.0));
    for (k, &g) in c.gains_db.iter().enumerate() {
        assert!(g.is_finite() && g.abs() <= MATCH_LIMIT_DB);
        if match_centres()[k] >= 10_000.0 {
            assert!(g.abs() < 0.5, "band {} Hz has no reference signal but got {g:.2} dB", match_centres()[k]);
        }
    }
}

#[test]
fn long_reference_uses_spread_excerpts() {
    let own = profile_of(48_000, 20.0, 0.0);
    let reference = profile_of(22_050, 75.0, 0.0);
    let c = match_curve(&own, &reference);
    // A 22.05 kHz file is empty above ~10 kHz; smoothing carries that into the 8 kHz band.
    for (k, &g) in c.gains_db.iter().enumerate() {
        if match_centres()[k] <= 6_300.0 {
            assert!(g.abs() < 0.5, "band {} Hz: {g:.2} dB", match_centres()[k]);
        }
    }
}

#[test]
fn tilted_reference_gives_the_tilt() {
    let own = profile_of(48_000, 20.0, 0.0);
    let reference = profile_of(48_000, 20.0, 6.0);
    let c = match_curve(&own, &reference);
    let centres = match_centres();
    let tilt = |f: f32| 6.0 * (f / 1000.0).log10();
    let norm: Vec<f32> = centres.iter().copied().filter(|f| (190.0..=4_100.0).contains(f)).map(tilt).collect();
    let offset = norm.iter().sum::<f32>() / norm.len() as f32;
    let mut worst = 0.0f32;
    for (k, &g) in c.gains_db.iter().enumerate() {
        let f = centres[k];
        if (125.0..=10_000.0).contains(&f) {
            let want = tilt(f) - offset;
            worst = worst.max((g - want).abs());
            assert!((g - want).abs() <= 1.5, "band {f} Hz: {g:.2} dB, want {want:.2}");
        }
    }
    eprintln!("tilt +6 dB/decade: worst band error {worst:.2} dB, curve {:?}", c.gains_db.map(|g| (g * 10.0).round() / 10.0));
}

#[test]
fn curve_is_limited() {
    let own = profile_of(48_000, 20.0, 0.0);
    let mut reference = own.clone();
    for (f, d) in reference.grid_hz.iter().zip(reference.ltas_db.iter_mut()) {
        if *f > 3_000.0 {
            *d += 40.0;
        } else if *f < 300.0 {
            *d -= 40.0;
        }
    }
    let c = match_curve(&own, &reference);
    assert!(c.gains_db.iter().all(|g| g.abs() <= MATCH_LIMIT_DB));
    assert!(c.gains_db.iter().any(|&g| g == MATCH_LIMIT_DB), "{:?}", c.gains_db);
    assert!(c.gains_db.iter().any(|&g| g == -MATCH_LIMIT_DB), "{:?}", c.gains_db);
}

#[test]
fn bad_references_are_refused_with_a_message() {
    assert!(reference_profile(&[0.0; 48_000], 48_000).is_err());
    let e = reference_profile(&vec![0.0; 48_000 * 20], 48_000).unwrap_err();
    assert!(!e.is_empty());
    assert!(reference_profile(&synth(48_000, 20.0, 0.0), 1_000).is_err());
}
