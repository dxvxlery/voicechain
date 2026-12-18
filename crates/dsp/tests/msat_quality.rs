//! Objective measurements for the three-band saturation. Each test prints its numbers
//! (`cargo test --test msat_quality -- --nocapture`) and asserts a bound.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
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

fn sine_bin(bin: usize, n_fft: usize, amp: f32, n: usize) -> Vec<f32> {
    let f = bin as f64 / n_fft as f64;
    (0..n).map(|i| amp * (2.0 * PI * f * i as f64).sin() as f32).collect()
}

fn run<M: Module>(m: &mut M, x: &mut [f32], block: usize) {
    for c in x.chunks_mut(block) {
        m.process(c);
    }
}

fn db10(p: f64) -> f64 {
    10.0 * p.max(1e-30).log10()
}

fn rms_db(x: &[f32]) -> f64 {
    db10(x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64)
}

/// In-place radix-2 FFT.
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

fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let mut re: Vec<f64> = x.iter().map(|&v| v as f64).collect();
    let mut im = vec![0.0; x.len()];
    fft(&mut re, &mut im);
    (0..x.len() / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

fn msat(p: MultiSatParams) -> MultiSat {
    let mut m = MultiSat::new(SR);
    m.set_params(&p);
    m.reset();
    m
}

fn clean() -> MultiSatParams {
    MultiSatParams { drive_lo: 0.0, drive_mid: 0.0, drive_hi: 0.0, mix: 100.0, ..MultiSatParams::default() }
}

/// Synthetic voice: a gliding 105–155 Hz harmonic source through three formants, 4 syllables
/// a second with pauses, and a noisy «с» in every third gap. Peak-normalized to `peak`.
fn speech_like(n: usize, peak: f32) -> Vec<f32> {
    let sr = SR as f64;
    let formant = |f: f64| {
        1.0 + 3.0 * (-((f - 500.0) / 150.0).powi(2)).exp() + 2.0 * (-((f - 1500.0) / 250.0).powi(2)).exp() + 1.5 * (-((f - 2600.0) / 300.0).powi(2)).exp()
    };
    let mut rng = Lcg(11);
    let mut prev = 0.0f32;
    let mut phase = 0.0f64;
    let mut out: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let f0 = 130.0 + 25.0 * (2.0 * PI * 0.7 * t).sin();
            phase = (phase + f0 / sr).fract();
            let syl = (t * 4.0).fract();
            let env = if syl < 0.7 { (PI * syl / 0.7).sin().sqrt() } else { 0.0 };
            let mut v = 0.0;
            let mut k = 1;
            while k as f64 * f0 < 5000.0 {
                v += formant(k as f64 * f0) / k as f64 * (2.0 * PI * k as f64 * phase).sin();
                k += 1;
            }
            let w = rng.next();
            let hiss = w - prev;
            prev = w;
            let fric = if (t * 4.0) as usize % 3 == 2 && syl >= 0.72 { 0.6 * hiss * ((syl - 0.72) / 0.28 * PI).sin() as f32 } else { 0.0 };
            (env * v) as f32 + fric
        })
        .collect();
    let m = out.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
    out.iter_mut().for_each(|v| *v *= peak / m);
    out
}

// ------------------------------------------------------------------ flatness

/// Magnitude of the impulse response, worst deviation from 0 dB over 20 Hz–20 kHz.
fn impulse_deviation(m: &mut MultiSat, amp: f32) -> (f64, f64) {
    const N: usize = 1 << 15;
    let mut x = vec![0.0f32; N];
    x[0] = amp;
    m.reset();
    run(m, &mut x, 128);
    let scale = 1.0 / (amp as f64 * amp as f64);
    let p = power_spectrum(&x);
    let df = SR as f64 / N as f64;
    let (lo, hi) = ((20.0 / df) as usize, (20_000.0 / df) as usize);
    p[lo..=hi].iter().map(|&v| db10(v * scale)).fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(d), b.max(d)))
}

#[test]
fn clean_is_flat() {
    let mut fails = Vec::new();
    for (lo, hi, mix) in [(300.0, 4000.0, 100.0), (100.0, 1500.0, 100.0), (1000.0, 8000.0, 100.0), (1000.0, 1500.0, 100.0), (300.0, 4000.0, 50.0)] {
        let mut m = msat(MultiSatParams { lo_xo_hz: lo, hi_xo_hz: hi, mix, ..clean() });
        let (min, max) = impulse_deviation(&mut m, 0.5);
        let hi_used = m.params().hi_xo_hz;
        eprintln!("FLAT drives 0, xo {lo}/{hi_used} Hz, mix {mix}: {min:+.4} .. {max:+.4} dB (20 Hz–20 kHz)");
        if min < -0.1 || max > 0.1 {
            fails.push(format!("{lo}/{hi}: {min:.3}..{max:.3}"));
        }
    }
    // Default drives, but a level far below the curves: the linear part passes exactly.
    let mut m = msat(MultiSatParams::default());
    let (min, max) = impulse_deviation(&mut m, 1e-3);
    eprintln!("FLAT default drives at -60 dBFS impulse, mix 100: {min:+.4} .. {max:+.4} dB");
    if min < -0.1 || max > 0.1 {
        fails.push(format!("default quiet: {min:.3}..{max:.3}"));
    }
    let mut m = msat(MultiSatParams { mix: 50.0, ..MultiSatParams::default() });
    let (min, max) = impulse_deviation(&mut m, 1e-3);
    eprintln!("FLAT default drives at -60 dBFS impulse, mix 50 (no comb): {min:+.4} .. {max:+.4} dB");
    if min < -0.1 || max > 0.1 {
        fails.push(format!("default quiet mix 50: {min:.3}..{max:.3}"));
    }
    assert!(fails.is_empty(), "{fails:?}");
}

// ------------------------------------------------------------------ aliasing

const AN: usize = 8192;

/// Two tones on bins 1194 (≈7.0 kHz) and 1536 (9.0 kHz), both multiples of 3. Every product
/// m·f1 + n·f2 is then on a multiple of 3, while anything folded around 192, 96 or 48 kHz
/// (bins 4·AN, 2·AN, AN: not multiples of 3) lands between them.
fn two_tone_alias_db<M: Module>(m: &mut M, amp: f32) -> (f64, f64) {
    let (b1, b2) = (1194, 1536);
    let warm = 3 * SEC / 2;
    let mut x: Vec<f32> = sine_bin(b1, AN, amp, warm + AN).iter().zip(sine_bin(b2, AN, amp, warm + AN)).map(|(a, b)| a + b).collect();
    m.reset();
    run(m, &mut x, 128);
    let p = power_spectrum(&x[warm..]);
    let top = (20_000.0 * AN as f64 / SR as f64) as usize;
    let fund = p[b1] + p[b2];
    let alias: f64 = (1..top).filter(|k| k % 3 != 0).map(|k| p[k]).sum();
    let legit: f64 = (1..top).filter(|&k| k % 3 == 0 && k != b1 && k != b2).map(|k| p[k]).sum();
    (db10(alias / fund), db10(legit / fund))
}

#[test]
fn driven_highs_do_not_alias() {
    let amp = 0.25;
    let mut fails = Vec::new();
    for mode in [SatMode::Tape, SatMode::Tube, SatMode::Hard] {
        let mut m = msat(MultiSatParams { mode, drive_hi: 100.0, ..clean() });
        let (alias, products) = two_tone_alias_db(&mut m, amp);
        let mut s = Saturation::new(SR);
        s.set_params(&SaturationParams { mode, drive: 100.0, tone: 0.0, mix: 1.0 });
        let (s_alias, s_products) = two_tone_alias_db(&mut s, amp);
        eprintln!(
            "ALIAS 7+9 kHz at -12 dBFS each, {mode:?}: multisat drive_hi 100 alias {alias:.1} dB (products {products:.1} dB); \
             saturation drive 100 alias {s_alias:.1} dB (products {s_products:.1} dB)"
        );
        if alias > -60.0 {
            fails.push(format!("{mode:?}: {alias:.1} dB"));
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

// ------------------------------------------------------------------ band isolation

#[test]
fn driven_lows_leave_the_top_clean() {
    const N: usize = 1 << 14;
    let (b_lo, b_hi) = (51, 2048); // 149.4 Hz and 6000 Hz; 2048 is no multiple of 51
    let warm = SEC;
    let n = warm + N;
    let src: Vec<f32> = sine_bin(b_lo, N, 0.5, n).iter().zip(sine_bin(b_hi, N, 0.1, n)).map(|(a, b)| a + b).collect();
    let df = SR as f64 / N as f64;
    let (k0, k1) = ((5_000.0 / df) as usize, (8_000.0 / df) as usize);
    let measure = |m: &mut dyn FnMut(&mut [f32])| {
        let mut x = src.clone();
        for c in x.chunks_mut(128) {
            m(c);
        }
        let p = power_spectrum(&x[warm..]);
        let tone = p[b_hi];
        let junk: f64 = (k0..=k1).filter(|&k| k != b_hi && k % b_lo != 0).map(|k| p[k]).sum();
        let harm: f64 = (k0..=k1).filter(|&k| k % b_lo == 0).map(|k| p[k]).sum();
        (db10(junk / tone), db10(harm / tone))
    };
    let mut worst: f64 = f64::MIN;
    for mode in [SatMode::Tape, SatMode::Tube, SatMode::Hard] {
        let mut m = msat(MultiSatParams { mode, drive_lo: 100.0, ..clean() });
        let (junk, harm) = measure(&mut |c| m.process(c));
        let mut s = Saturation::new(SR);
        s.set_params(&SaturationParams { mode, drive: 100.0, tone: 0.0, mix: 1.0 });
        let (s_junk, s_harm) = measure(&mut |c| s.process(c));
        eprintln!(
            "ISOLATION 150 Hz (-6 dBFS) + 6 kHz (-20 dBFS), {mode:?}: multisat drive_lo 100: intermod in 5–8 kHz {junk:.1} dB, \
             150 Hz harmonics there {harm:.1} dB re 6 kHz; saturation drive 100: intermod {s_junk:.1} dB, harmonics {s_harm:.1} dB"
        );
        worst = worst.max(junk);
    }
    assert!(worst <= -50.0, "intermod {worst:.1} dB re the 6 kHz tone");
}

// ------------------------------------------------------------------ loudness

#[test]
fn drive_keeps_loudness() {
    let n = 4 * SEC;
    let skip = SEC;
    let mut fails = Vec::new();
    for peak in [0.5f32, 0.1] {
        let src = speech_like(n, peak);
        let mut m = msat(clean());
        let mut x = src.clone();
        run(&mut m, &mut x, 256);
        let reference = rms_db(&x[skip..]);
        let mut line = format!("LOUDNESS speech peak {:.0} dBFS, rms {reference:.1} dBFS:", 20.0 * (peak as f64).log10());
        let mut cases: Vec<(String, MultiSatParams)> = [25.0, 50.0, 75.0, 100.0]
            .iter()
            .map(|&d| (format!("all {d}"), MultiSatParams { drive_lo: d, drive_mid: d, drive_hi: d, ..clean() }))
            .collect();
        cases.push(("lo 100".into(), MultiSatParams { drive_lo: 100.0, ..clean() }));
        cases.push(("mid 100".into(), MultiSatParams { drive_mid: 100.0, ..clean() }));
        cases.push(("hi 100".into(), MultiSatParams { drive_hi: 100.0, ..clean() }));
        cases.push(("default".into(), MultiSatParams::default()));
        for mode in [SatMode::Tube, SatMode::Hard] {
            cases.push((format!("{mode:?} all 100"), MultiSatParams { mode, drive_lo: 100.0, drive_mid: 100.0, drive_hi: 100.0, ..clean() }));
        }
        for (name, p) in cases {
            let mut m = msat(p);
            let mut x = src.clone();
            run(&mut m, &mut x, 256);
            let d = rms_db(&x[skip..]) - reference;
            let color = m.band_color_db();
            line += &format!("\n   {name:>14}: {d:+.2} dB (colour lo/mid/hi {:.0}/{:.0}/{:.0} dB)", color[0], color[1], color[2]);
            if d.abs() > 1.0 {
                fails.push(format!("peak {peak} {name}: {d:+.2} dB"));
            }
        }
        eprintln!("{line}");
    }
    assert!(fails.is_empty(), "{fails:?}");
}

/// Room noise in the pauses must not be raised by a level compensation that still remembers
/// the last loud word.
#[test]
fn pauses_stay_quiet() {
    let n = 4 * SEC;
    let mut rng = Lcg(5);
    let src: Vec<f32> = speech_like(n, 0.5).iter().map(|&v| v + 0.001 * rng.next()).collect();
    let in_pause = |i: usize| {
        let t = i as f64 / SR as f64;
        let syl = (t * 4.0).fract();
        t > 1.0 && (t * 4.0) as usize % 3 != 2 && (0.8..0.98).contains(&syl)
    };
    let pause_rms = |x: &[f32]| {
        let (mut s, mut c) = (0.0f64, 0usize);
        for (i, &v) in x.iter().enumerate().filter(|(i, _)| in_pause(*i)) {
            let _ = i;
            s += (v as f64) * (v as f64);
            c += 1;
        }
        db10(s / c as f64)
    };
    let mut m = msat(clean());
    let mut x = src.clone();
    run(&mut m, &mut x, 256);
    let reference = pause_rms(&x);
    let mut worst: f64 = 0.0;
    let mut line = format!("PAUSE noise (-66 dBFS rms) under speech at -6 dBFS peak: clean {reference:.1} dBFS;");
    for d in [50.0, 100.0] {
        let mut m = msat(MultiSatParams { drive_lo: d, drive_mid: d, drive_hi: d, ..clean() });
        let mut x = src.clone();
        run(&mut m, &mut x, 256);
        let r = pause_rms(&x) - reference;
        line += &format!(" all {d}: {r:+.2} dB;");
        worst = worst.max(r.abs());
    }
    eprintln!("{line}");
    assert!(worst <= 1.0, "pause noise moved {worst:.2} dB");
}

// ------------------------------------------------------------------ robustness

#[test]
fn hostile_params_and_input_stay_finite() {
    let src = speech_like(SEC / 2, 0.5);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for mode in [SatMode::Tape, SatMode::Tube, SatMode::Hard] {
            let mut m = MultiSat::new(SR);
            m.set_params(&MultiSatParams { mode, lo_xo_hz: bad, hi_xo_hz: bad, drive_lo: bad, drive_mid: bad, drive_hi: bad, mix: bad });
            let mut x = src.clone();
            run(&mut m, &mut x, 100);
            assert!(x.iter().all(|v| v.is_finite()), "{mode:?} with {bad}");
            let p = m.params();
            assert!([p.lo_xo_hz, p.hi_xo_hz, p.drive_lo, p.drive_mid, p.drive_hi, p.mix].iter().all(|v| v.is_finite()));
        }
    }
    // Huge, full-scale and tiny input, mode and crossover changes mid-stream.
    let mut m = msat(MultiSatParams { drive_lo: 100.0, drive_mid: 100.0, drive_hi: 100.0, ..MultiSatParams::default() });
    let mut rng = Lcg(3);
    for (i, scale) in [1e6f32, 1.0, 1e-30, 0.0, 30.0].iter().enumerate() {
        let mut x: Vec<f32> = (0..SEC / 4).map(|_| rng.next() * scale).collect();
        if i == 1 {
            m.set_params(&MultiSatParams { mode: SatMode::Hard, lo_xo_hz: 1000.0, hi_xo_hz: 1500.0, ..m.params() });
        }
        if i == 3 {
            m.set_params(&MultiSatParams { mode: SatMode::Tube, lo_xo_hz: 100.0, hi_xo_hz: 8000.0, drive_mid: 0.0, ..m.params() });
        }
        run(&mut m, &mut x, 77);
        assert!(x.iter().all(|v| v.is_finite()), "input scale {scale}");
    }
    assert_eq!(m.params().hi_xo_hz, 8000.0);
    m.set_params(&MultiSatParams { lo_xo_hz: 900.0, hi_xo_hz: 1500.0, ..m.params() });
    assert_eq!(m.params().hi_xo_hz, 1800.0, "upper crossover kept at 2x the lower one");
    let c = m.band_color_db();
    assert!(c.iter().all(|v| v.is_finite()));
}

#[test]
fn block_size_does_not_matter() {
    let src = speech_like(SEC, 0.5);
    let p = MultiSatParams { drive_lo: 70.0, drive_mid: 50.0, drive_hi: 60.0, mix: 80.0, ..MultiSatParams::default() };
    let out = |block: usize| {
        let mut m = msat(p);
        let mut x = src.clone();
        run(&mut m, &mut x, block);
        x
    };
    let a = out(64);
    let mut worst = 0.0f32;
    for block in [1, 37, 4096] {
        let b = out(block);
        let d = a.iter().zip(&b).fold(0.0f32, |w, (x, y)| w.max((x - y).abs()));
        eprintln!("BLOCK {block} vs 64: max diff {d:.2e}");
        worst = worst.max(d);
    }
    assert!(worst <= 1e-5, "{worst:e}");
}

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ARMED.with(Cell::get) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
fn audio_path_does_not_allocate() {
    let mut m = MultiSat::new(SR);
    let mut x = speech_like(SEC / 2, 0.5);
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    for (i, c) in x.chunks_mut(512).enumerate() {
        let mode = [SatMode::Tape, SatMode::Tube, SatMode::Hard][i % 3];
        m.set_params(&MultiSatParams { mode, lo_xo_hz: 150.0 + i as f32 * 10.0, drive_lo: (i * 7 % 100) as f32, ..MultiSatParams::default() });
        m.process(c);
        let _ = m.band_color_db();
    }
    ARMED.with(|a| a.set(false));
    assert_eq!(COUNT.with(Cell::get), 0);
}

fn ns_per_sample<M: Module>(m: &mut M) -> f64 {
    let n = 2 * SEC;
    let src = speech_like(n, 0.5);
    let mut best = f64::MAX;
    for _ in 0..5 {
        let mut x = src.clone();
        let t = Instant::now();
        for c in x.chunks_mut(256) {
            m.process(c);
        }
        let ns = t.elapsed().as_nanos() as f64 / n as f64;
        std::hint::black_box(&x);
        best = best.min(ns);
    }
    best
}

#[test]
fn cpu_cost() {
    let mut m = msat(MultiSatParams::default());
    let def = ns_per_sample(&mut m);
    let mut m = msat(clean());
    let idle = ns_per_sample(&mut m);
    let mut m = msat(MultiSatParams { mode: SatMode::Tube, ..MultiSatParams::default() });
    let tube = ns_per_sample(&mut m);
    let mut s = Saturation::new(SR);
    s.set_params(&SaturationParams::default());
    let sat = ns_per_sample(&mut s);
    eprintln!("CPU multisat default {def:.0} ns/sample, tube {tube:.0}, all drives 0 {idle:.0}; single-band saturation {sat:.0}");
    assert!(def.is_finite() && def < 5_000.0);
}
