//! Objective checks of the consonant clarity shaper on synthetic speech-like signals:
//! consonant bursts, steady tones and vowels, long hiss. Every test prints what it measured
//! (`cargo test --test clarity_quality -- --nocapture`).

use std::f64::consts::PI;

use voicechain_dsp::svf::{Svf, SvfCoefs};
use voicechain_dsp::*;

const SR: f32 = 48_000.0;
const SEC: usize = 48_000;
const MS: usize = 48;

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Lcg(seed);
    (0..n).map(|_| r.next() * amp).collect()
}

fn band_noise(n: usize, freq: f32, q: f32, amp: f32, seed: u32) -> Vec<f32> {
    let mut f = Svf::new(SvfCoefs::bandpass(SR, freq, q));
    noise(n, amp, seed).into_iter().map(|x| f.tick(x)).collect()
}

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
}

fn max_abs(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

/// Pulse-like harmonic tone (phases linear in k, so every period has a sharp edge).
fn harmonic(n: usize, f0: f64, harmonics: usize, peak: f32) -> Vec<f32> {
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (1..=harmonics).map(|k| (2.0 * PI * f0 * k as f64 * t + 0.3 * k as f64).sin() / k as f64).sum::<f64>()
                as f32
        })
        .collect();
    let m = max_abs(&x).max(1e-12);
    x.iter_mut().for_each(|v| *v *= peak / m);
    x
}

/// Vowel stand-in: harmonics of `f0` up to 5 kHz, -6 dB/octave source, formants at
/// 700, 1200 and 2600 Hz, scattered phases, peak-normalised.
fn vowel(n: usize, f0: f64, peak: f32, seed: u32) -> Vec<f32> {
    let mut r = Lcg(seed);
    let formants = [(700.0f64, 110.0f64), (1200.0, 120.0), (2600.0, 160.0)];
    let parts: Vec<(f64, f64, f64)> = (1..)
        .map(|k| k as f64 * f0)
        .take_while(|f| *f < 5000.0)
        .enumerate()
        .map(|(i, f)| {
            let shape: f64 = formants
                .iter()
                .map(|(ff, b)| 1.0 / ((1.0 - (f / ff).powi(2)).powi(2) + (f * b / (ff * ff)).powi(2)).sqrt())
                .product();
            (f, shape / (i + 1) as f64, PI * r.next() as f64)
        })
        .collect();
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            parts.iter().map(|(f, a, ph)| a * (2.0 * PI * f * t + ph).sin()).sum::<f64>() as f32
        })
        .collect();
    let m = max_abs(&x).max(1e-12);
    x.iter_mut().for_each(|v| *v *= peak / m);
    x
}

/// Consonant burst stand-in: noise band-passed around 3.5 kHz, 0.5 ms raised-cosine
/// attack, flat for the rest of `len`, 2 ms fade-out.
fn burst(len: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut x = band_noise(len, 3500.0, 0.9, amp, seed);
    let (a, r) = (MS / 2, 2 * MS);
    for (i, v) in x.iter_mut().enumerate() {
        if i < a {
            *v *= 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / a as f32).cos();
        }
        if i + r > len {
            *v *= (len - i) as f32 / r as f32;
        }
    }
    x
}

fn clarity(amount: f32, focus_hz: f32) -> Clarity {
    let mut c = Clarity::new(SR);
    c.set_params(&ClarityParams { amount, focus_hz });
    c
}

fn run(c: &mut Clarity, x: &[f32]) -> Vec<f32> {
    let mut y = x.to_vec();
    for chunk in y.chunks_mut(128) {
        c.process(chunk);
    }
    y
}

/// The signal as heard through a 1-octave band at 3.5 kHz.
fn in_band(x: &[f32]) -> Vec<f32> {
    let mut f = Svf::new(SvfCoefs::bandpass(SR, 3500.0, 1.41));
    x.iter().map(|v| f.tick(*v)).collect()
}

fn energy(x: &[f32]) -> f64 {
    x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>()
}

/// Level of `y` against `x` in dB over `range`.
fn change_db(x: &[f32], y: &[f32], range: std::ops::Range<usize>) -> f64 {
    10.0 * (energy(&y[range.clone()]) / energy(&x[range]).max(1e-30)).log10()
}

/// Largest in-band level change over 50 ms windows from `from` to the end.
fn worst_window_db(x: &[f32], y: &[f32], from: usize) -> f64 {
    let (bx, by) = (in_band(x), in_band(y));
    let mut worst = 0.0f64;
    let mut i = from;
    while i + 50 * MS <= x.len() {
        let d = change_db(&bx, &by, i..i + 50 * MS);
        if d.abs() > worst.abs() {
            worst = d;
        }
        i += 50 * MS;
    }
    worst
}

#[test]
fn consonant_onsets_get_crisper() {
    let len = 15 * MS;
    // After silence.
    let start = 200 * MS;
    let mut x = vec![0.0f32; 400 * MS];
    for (v, b) in x[start..].iter_mut().zip(burst(len, 0.5, 3)) {
        *v += b;
    }
    let mut c = clarity(100.0, 3500.0);
    let y = run(&mut c, &x);
    let (bx, by) = (in_band(&x), in_band(&y));
    let after_silence = change_db(&bx, &by, start..start + 10 * MS);
    let whole = change_db(&bx, &by, start..start + len);

    // After a vowel: the vowel stops, the burst follows, the vowel resumes.
    let v = vowel(600 * MS, 120.0, 0.3, 9);
    let start = 300 * MS;
    let mut x2 = v.clone();
    x2[start..start + len].iter_mut().for_each(|s| *s = 0.0);
    for (s, b) in x2[start..].iter_mut().zip(burst(len, 0.5, 4)) {
        *s += b;
    }
    let mut c = clarity(100.0, 3500.0);
    let y2 = run(&mut c, &x2);
    let (bx2, by2) = (in_band(&x2), in_band(&y2));
    let after_vowel = change_db(&bx2, &by2, start..start + 10 * MS);
    let vowel_before = change_db(&bx2, &by2, start - 100 * MS..start);

    // A softer setting.
    let mut c = clarity(40.0, 3500.0);
    let y3 = run(&mut c, &x);
    let soft = change_db(&in_band(&x), &in_band(&y3), 200 * MS..210 * MS);

    eprintln!(
        "burst first 10 ms in band: after silence {after_silence:+.2} dB (whole 15 ms {whole:+.2}), after vowel \
         {after_vowel:+.2} dB (vowel just before {vowel_before:+.2}); amount 40: {soft:+.2} dB"
    );
    assert!(after_silence >= 3.0, "burst after silence only {after_silence:+.2} dB");
    assert!(after_vowel >= 3.0, "burst after vowel only {after_vowel:+.2} dB");
    assert!(soft > 0.5 && soft < after_silence, "amount 40 gave {soft:+.2} dB");
    assert!(vowel_before.abs() < 0.5, "the vowel before the burst moved {vowel_before:+.2} dB");
}

#[test]
fn steady_tones_and_vowels_are_left_alone() {
    let n = SEC;
    let cases: [(&str, Vec<f32>); 5] = [
        ("sine 3.5 kHz", sine(3500.0, 0.3, n)),
        ("vowel f0 120", vowel(n, 120.0, 0.4, 5)),
        ("vowel f0 90", vowel(n, 90.0, 0.4, 6)),
        ("pulse tone f0 150", harmonic(n, 150.0, 30, 0.4)),
        ("pulse tone f0 100", harmonic(n, 100.0, 45, 0.4)),
    ];
    for (name, x) in cases {
        let mut c = clarity(100.0, 3500.0);
        let mut y = x.clone();
        let mut peak = 0.0f32;
        for (k, chunk) in y.chunks_mut(MS / 4).enumerate() {
            c.process(chunk);
            if k * MS / 4 >= 200 * MS {
                peak = peak.max(c.boost_db());
            }
        }
        let worst = worst_window_db(&x, &y, 200 * MS);
        let broad = change_db(&x, &y, 200 * MS..n);
        eprintln!(
            "{name}: worst 50 ms in-band change after 200 ms {worst:+.3} dB, broadband {broad:+.3} dB, peak boost {peak:.2} dB"
        );
        assert!(worst.abs() < 0.5, "{name}: {worst:+.3} dB");
    }
}

#[test]
fn long_hiss_is_not_sharpened() {
    let n = 500 * MS;
    let start = 100 * MS;
    let len = 300 * MS;
    for (name, freq) in [("hiss at 3.5 kHz", 3500.0), ("hiss at 5 kHz", 5000.0)] {
        let mut x = vec![0.0f32; n];
        let mut h = band_noise(len, freq, 1.2, 0.5, 11);
        for (i, v) in h.iter_mut().enumerate().take(MS) {
            *v *= i as f32 / MS as f32;
        }
        x[start..start + len].copy_from_slice(&h);
        let mut c = clarity(100.0, 3500.0);
        let mut y = x.clone();
        let mut peak_boost = 0.0f32;
        let mut late_boost = 0.0f32;
        for (k, chunk) in y.chunks_mut(MS).enumerate() {
            c.process(chunk);
            peak_boost = peak_boost.max(c.boost_db());
            if k * MS >= start + 30 * MS && k * MS < start + len {
                late_boost = late_boost.max(c.boost_db());
            }
        }
        let (bx, by) = (in_band(&x), in_band(&y));
        let onset = change_db(&bx, &by, start..start + 10 * MS);
        let body = change_db(&bx, &by, start + 30 * MS..start + len);
        eprintln!(
            "{name}: onset 10 ms {onset:+.2} dB, after 30 ms {body:+.3} dB; boost peak {peak_boost:.2} dB, \
             after 30 ms max {late_boost:.2} dB"
        );
        assert!(body.abs() < 1.0, "{name}: {body:+.3} dB");
    }
}

/// A hiss whose level steps up by 10 dB every 200 ms re-triggers the onset detector; the
/// sibilant guard holds those re-onsets because the band dominates. The same steps under a
/// loud low tone (band share low) are sharpened, which shows it is the guard that holds.
#[test]
fn stuttering_hiss_is_held_by_the_guard() {
    let n = 1000 * MS;
    let (start, len) = (100 * MS, 800 * MS);
    let mut h = band_noise(len, 4000.0, 1.2, 0.5, 21);
    let ramp = 2 * MS;
    for (i, v) in h.iter_mut().enumerate() {
        let p = i % (200 * MS);
        let up = if p < 100 * MS { (p as f32 / ramp as f32).min(1.0) } else { 1.0 - ((p - 100 * MS) as f32 / ramp as f32).min(1.0) };
        *v *= 0.316 + 0.684 * up;
    }
    let mut hiss = vec![0.0f32; n];
    hiss[start..start + len].copy_from_slice(&h);
    let tone = sine(150.0, 0.9, n);
    let mixed: Vec<f32> = hiss.iter().zip(&tone).map(|(a, b)| a + b).collect();
    let mut results = Vec::new();
    for (name, x) in [("stuttering hiss alone", &hiss), ("same under a loud 150 Hz tone", &mixed)] {
        let mut c = clarity(100.0, 3500.0);
        let y = run(&mut c, x);
        let (bx, by) = (in_band(x), in_band(&y));
        // The three re-onsets, 10 ms each.
        let re: f64 = (1..4).map(|k| change_db(&bx, &by, start + k * 200 * MS..start + k * 200 * MS + 10 * MS)).sum::<f64>() / 3.0;
        let body = change_db(&bx, &by, start + 30 * MS..start + len);
        eprintln!("{name}: re-onsets {re:+.2} dB, whole body after 30 ms {body:+.2} dB");
        results.push(re);
    }
    assert!(results[0].abs() < 1.0, "guarded re-onsets {:+.2} dB", results[0]);
    assert!(results[1] > results[0] + 1.0, "unguarded {:+.2} dB vs guarded {:+.2} dB", results[1], results[0]);
}

#[test]
fn amount_zero_is_a_passthrough() {
    let mut x = vowel(SEC / 2, 120.0, 0.4, 2);
    for (v, b) in x[100 * MS..].iter_mut().zip(burst(15 * MS, 0.5, 1)) {
        *v += b;
    }
    x.extend(noise(SEC / 4, 0.8, 4));
    let mut c = clarity(0.0, 3500.0);
    let y = run(&mut c, &x);
    let err = x.iter().zip(&y).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    let identical = x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits() || (*a == 0.0 && *b == 0.0));
    eprintln!("amount 0: max |out - in| = {err:e}, bit-identical: {identical}");
    assert!(err <= 1e-7);

    // From 100 % down to 0 %: the boost fades out, then the output is the input again.
    let mut c = clarity(100.0, 3500.0);
    let mut y = x.clone();
    c.process(&mut y[..110 * MS]);
    c.set_params(&ClarityParams { amount: 0.0, focus_hz: 3500.0 });
    c.process(&mut y[110 * MS..]);
    let err = x[360 * MS..].iter().zip(&y[360 * MS..]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    eprintln!("100 % -> 0 %: max |out - in| from 250 ms later = {err:e}, boost {:.4}", c.boost_db());
    assert!(err <= 1e-7);
}

#[test]
fn hostile_params_and_inputs_stay_finite() {
    let base = {
        let mut x = vowel(SEC / 2, 120.0, 0.4, 3);
        for (v, b) in x[100 * MS..].iter_mut().zip(burst(15 * MS, 0.5, 2)) {
            *v += b;
        }
        x
    };
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, f32::MAX, f32::MIN_POSITIVE] {
        for p in [
            ClarityParams { amount: bad, focus_hz: 3500.0 },
            ClarityParams { amount: 100.0, focus_hz: bad },
            ClarityParams { amount: bad, focus_hz: bad },
        ] {
            let mut c = clarity(100.0, 3500.0);
            c.set_params(&p);
            let q = c.params();
            assert!(q.amount.is_finite() && (0.0..=100.0).contains(&q.amount));
            assert!(q.focus_hz.is_finite() && (2000.0..=8000.0).contains(&q.focus_hz));
            let y = run(&mut c, &base);
            assert!(y.iter().all(|v| v.is_finite()), "params {p:?}");
            assert!(c.boost_db().is_finite());
        }
    }
    let mut x = base.clone();
    let hostile = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, f32::MAX, f32::MIN, 1e-40, -1e-42];
    for (i, h) in hostile.iter().enumerate() {
        x[150 * MS + i * 400] = *h;
        x[160 * MS + i] = *h;
    }
    x[170 * MS..180 * MS].iter_mut().for_each(|v| *v = f32::NAN);
    x[180 * MS..190 * MS].iter_mut().for_each(|v| *v = 1e30);
    let mut c = clarity(100.0, 3500.0);
    let mut y = x.clone();
    for (k, chunk) in y.chunks_mut(97).enumerate() {
        if k % 50 == 0 {
            c.set_params(&ClarityParams { amount: if k % 100 == 0 { f32::NAN } else { 100.0 }, focus_hz: f32::INFINITY });
        }
        c.process(chunk);
    }
    assert!(y.iter().all(|v| v.is_finite()), "non-finite output");
    // The module recovers: the tail matches a clean instance within the boost.
    let tail = &y[400 * MS..];
    assert!(max_abs(tail) > 0.05 && max_abs(tail) < 2.0, "tail peak {}", max_abs(tail));
    let mut c = Clarity::new(f32::NAN);
    let mut z = base.clone();
    c.process(&mut z);
    assert!(z.iter().all(|v| v.is_finite()));
    eprintln!("hostile: all outputs finite, tail peak {:.3}", max_abs(tail));
}

#[test]
fn block_size_does_not_change_the_output() {
    let mut x = vowel(SEC / 2, 110.0, 0.4, 8);
    for at in [100, 250, 400] {
        for (v, b) in x[at * MS..].iter_mut().zip(burst(12 * MS, 0.5, at as u32)) {
            *v += b;
        }
    }
    x.extend(band_noise(SEC / 4, 4500.0, 1.0, 0.6, 1));
    let mut outs = Vec::new();
    for block in [1usize, 64, 4096, 37] {
        let mut c = clarity(100.0, 4000.0);
        let mut y = x.clone();
        for chunk in y.chunks_mut(block) {
            c.process(chunk);
        }
        outs.push(y);
    }
    for (k, o) in outs.iter().enumerate().skip(1) {
        let err = outs[0].iter().zip(o).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        eprintln!("block size case {k}: max diff vs 1-sample blocks {err:e}");
        assert!(err <= 1e-5);
    }
}

#[test]
fn focus_sweep_has_no_clicks() {
    // A steady vowel while the focus jumps: the output must not step.
    let x = vowel(SEC, 120.0, 0.4, 12);
    let mut c = clarity(100.0, 2000.0);
    let mut y = x.clone();
    for (k, chunk) in y.chunks_mut(256).enumerate() {
        if k % 20 == 0 {
            let f = if (k / 20) % 2 == 0 { 8000.0 } else { 2000.0 };
            c.set_params(&ClarityParams { amount: 100.0, focus_hz: f });
        }
        c.process(chunk);
    }
    let jump = |s: &[f32]| s.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let (jx, jy) = (jump(&x[200 * MS..]), jump(&y[200 * MS..]));
    eprintln!("focus jumps: largest sample step {jy:.4} (input {jx:.4})");
    assert!(jy < jx * 1.5);
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn cpu_cost_per_sample() {
    let mut x = noise(10 * SEC, 0.3, 77);
    let voice = vowel(SEC, 120.0, 0.4, 1);
    for (i, v) in x.iter_mut().enumerate() {
        if (i / 9600) % 3 != 0 {
            *v += voice[i % SEC];
        }
    }
    let mut c = clarity(100.0, 3500.0);
    let t = std::time::Instant::now();
    for chunk in x.chunks_mut(128) {
        c.process(std::hint::black_box(chunk));
    }
    let ns = t.elapsed().as_secs_f64() * 1e9 / x.len() as f64;
    std::hint::black_box(&x);
    eprintln!("cpu clarity: {ns:.1} ns/sample (realtime budget 20833)");
    assert!(ns < 200.0, "{ns:.1} ns/sample");
}
