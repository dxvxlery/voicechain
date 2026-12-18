//! Objective measurements for the psychoacoustic bass module («Грудь»).
//! Each test prints its numbers (`cargo test -- --nocapture`) and asserts a bound.

use std::f64::consts::PI;
use std::time::Instant;

use voicechain_dsp::*;

const SR: f32 = 48_000.0;
const SEC: usize = 48_000;

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }
}

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
}

/// A low voice: 110 Hz fundamental with a few harmonics and some noise.
fn voice_like(n: usize, seed: u32) -> Vec<f32> {
    let mut r = Lcg(seed);
    (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            let v: f64 = (1..=8).map(|k| (2.0 * PI * 110.0 * k as f64 * t).sin() * 0.3 / k as f64).sum();
            v as f32 * (0.6 + 0.4 * (2.0 * PI * 3.0 * t).sin() as f32) + 0.01 * r.next()
        })
        .collect()
}

fn run<M: Module>(m: &mut M, x: &mut [f32], block: usize) {
    for c in x.chunks_mut(block) {
        m.process(c);
    }
}

fn chest(p: ChestParams) -> Chest {
    let mut c = Chest::new(SR);
    c.set_params(&p);
    c.reset();
    c
}

/// Amplitude of the `freq` component (Hann-windowed single-bin DFT).
fn tone_amp(x: &[f32], freq: f64) -> f64 {
    let n = x.len();
    let (mut re, mut im, mut wsum) = (0.0, 0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos();
        let ph = 2.0 * PI * freq * i as f64 / SR as f64;
        re += w * v as f64 * ph.cos();
        im -= w * v as f64 * ph.sin();
        wsum += w;
    }
    2.0 * (re * re + im * im).sqrt() / wsum
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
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
}

/// Hann-windowed power spectrum of the first 32768 samples.
fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let n = 32_768;
    let mut re: Vec<f64> = (0..n).map(|i| x[i] as f64 * (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())).collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    (0..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

/// Output for a steady tone: 1 s to settle, the next second is returned.
fn steady(p: ChestParams, freq: f64, amp: f32) -> (Vec<f32>, f32) {
    let mut c = chest(p);
    let mut x = sine(freq, amp, 2 * SEC);
    run(&mut c, &mut x, 256);
    (x[SEC..].to_vec(), c.harmonics_db())
}

/// 2nd and 3rd harmonic of a tone relative to the output fundamental, dB.
fn harmonic_ratios(p: ChestParams, freq: f64, amp: f32) -> (f64, f64, f32) {
    let (y, meter) = steady(p, freq, amp);
    let f1 = tone_amp(&y, freq);
    (db(tone_amp(&y, 2.0 * freq) / f1), db(tone_amp(&y, 3.0 * freq) / f1), meter)
}

const FULL: ChestParams = ChestParams { amount: 100.0, freq_hz: 120.0, tighten: 0.0 };

#[test]
fn harmonics_of_a_low_tone() {
    let (h2, h3, meter) = harmonic_ratios(FULL, 100.0, 0.25);
    eprintln!("CHEST 100 Hz, amount 100: 2nd {h2:.1} dB, 3rd {h3:.1} dB re fundamental, meter {meter:.1} dB");
    for amount in [20.0, 40.0, 70.0] {
        let (a2, a3, m) = harmonic_ratios(ChestParams { amount, ..FULL }, 100.0, 0.25);
        eprintln!("CHEST 100 Hz, amount {amount}: 2nd {a2:.1} dB, 3rd {a3:.1} dB, meter {m:.1} dB");
    }
    for f in [60.0, 80.0, 120.0] {
        let (a2, a3, _) = harmonic_ratios(FULL, f, 0.25);
        eprintln!("CHEST {f} Hz, amount 100: 2nd {a2:.1} dB, 3rd {a3:.1} dB");
    }
    assert!((-20.0..=-6.0).contains(&h2), "2nd harmonic {h2:.1} dB");
    assert!((-20.0..=-6.0).contains(&h3), "3rd harmonic {h3:.1} dB");
    assert!((-20.0..=-3.0).contains(&meter), "meter {meter:.1} dB");

    let (y, _) = steady(FULL, 100.0, 0.25);
    let x = sine(100.0, 0.25, SEC);
    let out = power_spectrum(&y);
    let inp: f64 = power_spectrum(&x).iter().sum();
    let bin_hz = SR as f64 / 32_768.0;
    let high: f64 = out.iter().enumerate().filter(|(k, _)| *k as f64 * bin_hz > 2000.0).map(|(_, p)| p).sum();
    let above = 10.0 * (high / inp).max(1e-30).log10();
    eprintln!("CHEST energy above 2 kHz {above:.1} dB re input");
    assert!(above < -60.0, "{above:.1} dB above 2 kHz");
}

#[test]
fn harmonic_ratio_does_not_depend_on_level() {
    let (q2, q3, qm) = harmonic_ratios(FULL, 100.0, 0.01);
    let (l2, l3, lm) = harmonic_ratios(FULL, 100.0, 0.316);
    eprintln!("CHEST level: -40 dBFS 2nd {q2:.2} 3rd {q3:.2} meter {qm:.2}; -10 dBFS 2nd {l2:.2} 3rd {l3:.2} meter {lm:.2}");
    assert!((q2 - l2).abs() < 3.0 && (q3 - l3).abs() < 3.0);
    assert!((qm - lm).abs() < 3.0);
}

#[test]
fn leaves_highs_and_rumble_alone() {
    for p in [FULL, ChestParams { tighten: 100.0, ..FULL }, ChestParams { amount: 100.0, freq_hz: 250.0, tighten: 100.0 }] {
        let (y, _) = steady(p, 1000.0, 0.25);
        let g = db(tone_amp(&y, 1000.0) / 0.25);
        eprintln!("CHEST 1 kHz with {p:?}: {g:+.3} dB");
        assert!(g.abs() < 0.2, "{g:.3} dB at 1 kHz");
    }

    let (y, meter) = steady(FULL, 35.0, 0.25);
    let h2 = db(tone_amp(&y, 70.0) / 0.25);
    let h3 = db(tone_amp(&y, 105.0) / 0.25);
    let f1 = db(tone_amp(&y, 35.0) / 0.25);
    eprintln!("CHEST 35 Hz rumble, amount 100: 70 Hz {h2:.1} dB, 105 Hz {h3:.1} dB re input, fundamental {f1:+.2} dB, meter {meter:.1} dB");
    assert!(h2 < -40.0 && h3 < -40.0, "rumble harmonics {h2:.1} / {h3:.1} dB");
    assert!(f1.abs() < 0.2);
}

#[test]
fn tighten_turns_the_band_down() {
    let p = ChestParams { amount: 0.0, freq_hz: 120.0, tighten: 100.0 };
    let mut line = String::new();
    for f in [40.0, 60.0, 100.0, 120.0, 200.0, 240.0, 500.0] {
        let (y, _) = steady(p, f, 0.25);
        line += &format!(" {f} Hz {:+.2}", db(tone_amp(&y, f) / 0.25));
    }
    eprintln!("CHEST tighten 100, freq 120:{line}");
    let (y, _) = steady(p, 100.0, 0.25);
    let g = db(tone_amp(&y, 100.0) / 0.25);
    assert!((g + 6.0).abs() <= 1.0, "100 Hz {g:.2} dB");
    let (y, _) = steady(ChestParams { tighten: 50.0, ..p }, 100.0, 0.25);
    let half = db(tone_amp(&y, 100.0) / 0.25);
    eprintln!("CHEST tighten 50: 100 Hz {half:+.2} dB");
    assert!((half + 3.0).abs() <= 1.0);
}

#[test]
fn zero_amount_and_tighten_is_exact_passthrough() {
    let mut c = Chest::new(SR);
    let mut warm = voice_like(SEC / 2, 1);
    run(&mut c, &mut warm, 128);
    c.set_params(&ChestParams { amount: 0.0, freq_hz: 90.0, tighten: 0.0 });
    let x = voice_like(2 * SEC, 2);
    let mut y = x.clone();
    run(&mut c, &mut y, 128);
    let err = x[SEC..].iter().zip(&y[SEC..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    eprintln!("CHEST passthrough after fading out: max error {err:e}, meter {:.1} dB", c.harmonics_db());
    assert!(err <= 1e-6, "{err}");

    let mut c = chest(ChestParams { amount: 0.0, freq_hz: 200.0, tighten: 0.0 });
    let mut y = x.clone();
    run(&mut c, &mut y, 64);
    let err = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    eprintln!("CHEST passthrough from reset: max error {err:e}");
    assert!(err <= 1e-6, "{err}");
}

#[test]
fn hostile_input_and_params_stay_finite() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut c = Chest::new(SR);
        c.set_params(&ChestParams { amount: bad, freq_hz: bad, tighten: bad });
        let mut x = voice_like(SEC / 4, 3);
        run(&mut c, &mut x, 100);
        assert!(x.iter().all(|v| v.is_finite()), "params {bad}");
        assert!(c.harmonics_db().is_finite());
        let p = c.params();
        assert!(p.amount.is_finite() && p.freq_hz.is_finite() && p.tighten.is_finite());
    }
    let mut c = chest(ChestParams { amount: 100.0, freq_hz: 250.0, tighten: 100.0 });
    let mut x = voice_like(SEC, 4);
    for (i, v) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, f32::MAX, f32::MIN, 1e-40].iter().enumerate() {
        x[1000 + i * 997] = *v;
        x[20_000 + i] = *v;
    }
    run(&mut c, &mut x, 64);
    assert!(x.iter().all(|v| v.is_finite()), "hostile input");
    assert!(c.harmonics_db().is_finite());
    let mut after = voice_like(SEC, 5);
    run(&mut c, &mut after, 64);
    let rms = (after[SEC / 2..].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (SEC / 2) as f64).sqrt();
    eprintln!("CHEST after hostile input: rms {rms:.3}, meter {:.1} dB", c.harmonics_db());
    assert!(after.iter().all(|v| v.is_finite()) && rms > 0.05 && rms < 1.0);

    let mut c = chest(ChestParams { amount: 100.0, freq_hz: 60.0, tighten: 100.0 });
    let mut silence = vec![0.0f32; SEC];
    run(&mut c, &mut silence, 512);
    assert!(silence.iter().all(|v| *v == 0.0));
    assert_eq!(c.harmonics_db(), -100.0);

    for sr in [0.0, -1.0, f32::NAN, 8000.0, 22_050.0, 192_000.0] {
        let mut c = Chest::new(sr);
        c.set_params(&ChestParams { amount: 100.0, freq_hz: 250.0, tighten: 100.0 });
        let mut x = voice_like(SEC / 4, 6);
        run(&mut c, &mut x, 256);
        assert!(x.iter().all(|v| v.is_finite()), "sample rate {sr}");
    }
}

#[test]
fn block_size_does_not_change_the_output() {
    let x = voice_like(SEC, 7);
    let render = |block: usize| {
        let mut c = Chest::new(SR);
        c.set_params(&ChestParams { amount: 80.0, freq_hz: 150.0, tighten: 50.0 });
        let mut y = x.clone();
        let (a, b) = y.split_at_mut(SEC / 2);
        run(&mut c, a, block);
        c.set_params(&ChestParams { amount: 30.0, freq_hz: 90.0, tighten: 100.0 });
        run(&mut c, b, block);
        y
    };
    let base = render(4096);
    for block in [1, 64, 333] {
        let y = render(block);
        let err = base.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        eprintln!("CHEST block {block} vs 4096: max diff {err:e}");
        assert!(err <= 1e-5, "block {block}: {err}");
    }
}

#[test]
fn cpu_cost() {
    let mut c = chest(ChestParams { amount: 60.0, freq_hz: 120.0, tighten: 50.0 });
    let mut x = voice_like(4 * SEC, 8);
    run(&mut c, &mut x, 256);
    let mut x = voice_like(10 * SEC, 9);
    let t = Instant::now();
    run(&mut c, &mut x, 256);
    let ns = t.elapsed().as_nanos() as f64 / x.len() as f64;
    let mut off = chest(ChestParams { amount: 0.0, freq_hz: 120.0, tighten: 0.0 });
    let mut y = voice_like(10 * SEC, 9);
    let t = Instant::now();
    run(&mut off, &mut y, 256);
    let ns_off = t.elapsed().as_nanos() as f64 / y.len() as f64;
    eprintln!("CPU chest {ns:.1} ns/sample, amount 0 {ns_off:.1} ns/sample");
    assert!(ns.is_finite() && x.iter().all(|v| v.is_finite()));
}
