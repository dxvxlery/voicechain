//! Objective measurements for saturation, exciter, high-pass, EQ and the resonance suppressor.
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

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Lcg(seed);
    (0..n).map(|_| r.next() * amp).collect()
}

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
}

fn run<M: Module>(m: &mut M, x: &mut [f32]) {
    for c in x.chunks_mut(128) {
        m.process(c);
    }
}

fn db10(p: f64) -> f64 {
    10.0 * p.max(1e-30).log10()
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

// ------------------------------------------------------------------ aliasing

const AN: usize = 8192;

/// Non-harmonic energy below 20 kHz relative to the fundamental, for a tone that sits exactly
/// on an FFT bin (odd bin index, so every alias lands on a bin that is no harmonic).
fn alias_db<M: Module>(m: &mut M, freq: f64, amp: f32) -> (f64, f64) {
    let bin = {
        let b = (freq * AN as f64 / SR as f64).round() as usize;
        b | 1
    };
    let f = bin as f64 * SR as f64 / AN as f64;
    let warm = SEC / 4;
    let mut x = sine(f, amp, warm + AN);
    m.reset();
    run(m, &mut x);
    let p = power_spectrum(&x[warm..]);
    let top = (20_000.0 * AN as f64 / SR as f64) as usize;
    let fund = p[bin];
    let other: f64 = (1..top).filter(|k| k % bin != 0).map(|k| p[k]).sum();
    (f, db10(other / fund))
}

fn sweep_freqs() -> [f64; 10] {
    [1_000.0, 1_700.0, 2_600.0, 3_900.0, 5_300.0, 7_100.0, 9_000.0, 11_500.0, 14_300.0, 18_000.0]
}

fn worst_alias<M: Module>(m: &mut M, amp: f32) -> (f64, f64) {
    sweep_freqs().iter().map(|&f| alias_db(m, f, amp)).fold((0.0, f64::MIN), |a, b| if b.1 > a.1 { b } else { a })
}

#[test]
fn saturation_sweep_aliasing() {
    let mut fails = Vec::new();
    for mode in [SatMode::Tape, SatMode::Tube, SatMode::Hard] {
        for (drive, bound) in [(25.0, -85.0), (100.0, -45.0)] {
            let mut s = Saturation::new(SR);
            s.set_params(&SaturationParams { mode, drive, tone: 0.0, mix: 1.0 });
            let (f, worst) = worst_alias(&mut s, 0.5);
            eprintln!("SWEEP-ALIAS saturation {mode:?} drive {drive}: worst {worst:.1} dB at {f:.0} Hz");
            if worst > bound {
                fails.push(format!("{mode:?} drive {drive}: {worst:.1} dB at {f:.0} Hz"));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

/// The same curves at 2× oversampling, to show why the modules keep 4×: at full drive the
/// curve is close to a square wave, whose 9th–11th harmonics land straight on audible
/// frequencies at 96 kHz, and antiderivative antialiasing only takes ~15 dB off them there.
#[test]
fn two_times_oversampling_is_not_enough() {
    for drive in [25.0, 100.0] {
        let p = SaturationParams { mode: SatMode::Tape, drive, tone: 0.0, mix: 1.0 };
        let mut s2 = Saturation::with_oversampling(SR, 2);
        s2.set_params(&p);
        let mut s4 = Saturation::new(SR);
        s4.set_params(&p);
        let (f2, w2) = worst_alias(&mut s2, 0.5);
        let (f4, w4) = worst_alias(&mut s4, 0.5);
        let n2 = ns_per_sample(&mut s2);
        let n4 = ns_per_sample(&mut s4);
        eprintln!("OS-COMPARE tape drive {drive}: 2x {w2:.1} dB at {f2:.0} Hz ({n2:.0} ns/sample), 4x {w4:.1} dB at {f4:.0} Hz ({n4:.0} ns/sample)");
        if drive > 50.0 {
            assert!(w4 < w2 - 6.0, "4x should clearly beat 2x at full drive");
        }
    }
    let mut e2 = Exciter::with_oversampling(SR, 2);
    let mut e4 = Exciter::new(SR);
    let p = ExciterParams { freq_hz: 3_000.0, drive: 1.0, mix: 1.0, mode: ExciterMode::Tube };
    e2.set_params(&p);
    e4.set_params(&p);
    let (_, w2) = worst_alias(&mut e2, 0.5);
    let (_, w4) = worst_alias(&mut e4, 0.5);
    eprintln!("OS-COMPARE exciter full drive: 2x {w2:.1} dB, 4x {w4:.1} dB");
}

#[test]
fn exciter_sweep_aliasing() {
    for mode in [ExciterMode::Tape, ExciterMode::Tube] {
        let mut e = Exciter::new(SR);
        e.set_params(&ExciterParams { freq_hz: 3_000.0, drive: 1.0, mix: 1.0, mode });
        let (f, worst) = worst_alias(&mut e, 0.5);
        eprintln!("SWEEP-ALIAS exciter {mode:?}: worst {worst:.1} dB at {f:.0} Hz");
        assert!(worst < -60.0, "{mode:?}: {worst:.1} dB at {f:.0} Hz");
    }
}

// ------------------------------------------------------------------ CPU and delay

fn ns_per_sample<M: Module>(m: &mut M) -> f64 {
    let n = 2 * SEC;
    let mut src = noise(n, 0.2, 7);
    for (v, s) in src.iter_mut().zip(sine(220.0, 0.4, n)) {
        *v += s;
    }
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

/// Group delay at `freq` in samples, from the phase slope of the steady response.
fn group_delay<M: Module>(m: &mut M, freq: f64) -> f64 {
    let phase = |m: &mut M, f: f64| {
        m.reset();
        let n = SEC / 2;
        let mut x = sine(f, 0.1, n);
        run(m, &mut x);
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x[n / 2..].iter().enumerate() {
            let ph = 2.0 * PI * f * (i + n / 2) as f64 / SR as f64;
            re += v as f64 * ph.sin();
            im += v as f64 * ph.cos();
        }
        im.atan2(re)
    };
    let df = 10.0;
    let mut d = phase(m, freq + df) - phase(m, freq - df);
    while d > PI {
        d -= 2.0 * PI;
    }
    while d < -PI {
        d += 2.0 * PI;
    }
    -d / (2.0 * PI * 2.0 * df) * SR as f64
}

#[test]
fn saturation_and_exciter_cpu_and_delay() {
    let mut s = Saturation::new(SR);
    s.set_params(&SaturationParams { mode: SatMode::Tape, drive: 60.0, tone: 0.3, mix: 0.8 });
    let sat_ns = ns_per_sample(&mut s);
    let mut h = Saturation::new(SR);
    h.set_params(&SaturationParams { mode: SatMode::Hard, drive: 60.0, tone: 0.0, mix: 1.0 });
    let hard_ns = ns_per_sample(&mut h);
    let mut e = Exciter::new(SR);
    e.set_params(&ExciterParams { freq_hz: 4_000.0, drive: 0.6, mix: 0.5, mode: ExciterMode::Tube });
    let exc_ns = ns_per_sample(&mut e);
    let mut d = Saturation::new(SR);
    d.set_params(&SaturationParams { mode: SatMode::Tape, drive: 0.0, tone: 0.0, mix: 0.0 });
    let gd_sat = [100.0, 1_000.0, 10_000.0].map(|f| group_delay(&mut d, f));
    let mut ed = Exciter::new(SR);
    ed.set_params(&ExciterParams { mix: 0.0, ..ExciterParams::default() });
    let gd_exc = [100.0, 1_000.0, 10_000.0].map(|f| group_delay(&mut ed, f));
    eprintln!("CPU saturation tape {sat_ns:.1} ns/sample, hard {hard_ns:.1} ns/sample, exciter {exc_ns:.1} ns/sample");
    eprintln!("GROUP-DELAY saturation (100 Hz, 1 kHz, 10 kHz) {gd_sat:.2?} samples; exciter {gd_exc:.2?} samples");
    assert!(gd_sat.iter().all(|g| *g < 4.5), "{gd_sat:?}");
    assert!(sat_ns.is_finite() && exc_ns.is_finite());
}

// ------------------------------------------------------------------ LF filter precision

/// Reference biquad in f64 (transposed direct form II).
struct Ref {
    c: [f64; 5],
    z: [f64; 2],
}

impl Ref {
    fn new(c: [f64; 5]) -> Self {
        Self { c, z: [0.0; 2] }
    }
    fn tick(&mut self, x: f64) -> f64 {
        let [b0, b1, b2, a1, a2] = self.c;
        let y = b0 * x + self.z[0];
        self.z[0] = b1 * x - a1 * y + self.z[1];
        self.z[1] = b2 * x - a2 * y;
        y
    }
}

fn rbj_hp(f: f64, q: f64) -> [f64; 5] {
    let w = 2.0 * PI * f / SR as f64;
    let (s, c) = w.sin_cos();
    let al = s / (2.0 * q);
    let a0 = 1.0 + al;
    [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0, -2.0 * c / a0, (1.0 - al) / a0]
}

fn hp1(f: f64) -> [f64; 5] {
    let k = (PI * f / SR as f64).tan();
    let b0 = 1.0 / (1.0 + k);
    [b0, -b0, 0.0, (k - 1.0) / (k + 1.0), 0.0]
}

fn rbj_bell(f: f64, q: f64, gain_db: f64) -> [f64; 5] {
    let a = 10f64.powf(gain_db / 40.0);
    let w = 2.0 * PI * f / SR as f64;
    let (s, c) = w.sin_cos();
    let al = s / (2.0 * q);
    let a0 = 1.0 + al / a;
    [(1.0 + al * a) / a0, -2.0 * c / a0, (1.0 - al * a) / a0, -2.0 * c / a0, (1.0 - al / a) / a0]
}

fn rbj_low_shelf(f: f64, q: f64, gain_db: f64) -> [f64; 5] {
    let a = 10f64.powf(gain_db / 40.0);
    let w = 2.0 * PI * f / SR as f64;
    let (s, c) = w.sin_cos();
    let al = s / (2.0 * q);
    let sq = 2.0 * a.sqrt() * al;
    let a0 = (a + 1.0) + (a - 1.0) * c + sq;
    [
        a * ((a + 1.0) - (a - 1.0) * c + sq) / a0,
        2.0 * a * ((a - 1.0) - (a + 1.0) * c) / a0,
        a * ((a + 1.0) - (a - 1.0) * c - sq) / a0,
        -2.0 * ((a - 1.0) + (a + 1.0) * c) / a0,
        ((a + 1.0) + (a - 1.0) * c - sq) / a0,
    ]
}

/// LF-heavy test signal: low tones the filters work on plus broadband noise.
fn lf_signal(n: usize) -> Vec<f32> {
    let mut x = noise(n, 0.05, 99);
    for (f, a) in [(20.0, 0.3), (31.0, 0.2), (47.0, 0.2), (63.0, 0.2), (80.0, 0.2), (160.0, 0.1), (1_000.0, 0.05)] {
        for (v, s) in x.iter_mut().zip(sine(f, a, n)) {
            *v += s;
        }
    }
    x
}

/// Error of `out` against the f64 reference, in dB below the reference output.
fn error_db(out: &[f32], reference: &[f64]) -> f64 {
    let skip = SEC / 4;
    let e: f64 = out[skip..].iter().zip(&reference[skip..]).map(|(&o, &r)| (o as f64 - r).powi(2)).sum();
    let p: f64 = reference[skip..].iter().map(|r| r * r).sum();
    db10(e / p)
}

/// Error spectrum density in the 20–80 Hz region, in dB below the reference output there.
fn error_db_lf(out: &[f32], reference: &[f64]) -> f64 {
    let n = 1 << 15;
    let start = out.len() - n;
    let e: Vec<f32> = out[start..].iter().zip(&reference[start..]).map(|(&o, &r)| (o as f64 - r) as f32).collect();
    let r: Vec<f32> = reference[start..].iter().map(|&v| v as f32).collect();
    let (pe, pr) = (power_spectrum(&e), power_spectrum(&r));
    let lo = (20.0 * n as f64 / SR as f64) as usize;
    let hi = (80.0 * n as f64 / SR as f64) as usize + 1;
    db10(pe[lo..hi].iter().sum::<f64>() / pr[lo..hi].iter().sum::<f64>())
}

#[test]
fn high_pass_lf_precision() {
    let n = 2 * SEC;
    let src = lf_signal(n);
    for (freq, slope) in [(20.0, Slope::Db24), (40.0, Slope::Db18), (80.0, Slope::Db12), (80.0, Slope::Db24)] {
        let mut h = HighPass::new(SR);
        h.set_params(&HighPassParams { freq_hz: freq as f32, slope });
        h.reset();
        let mut out = src.clone();
        run(&mut h, &mut out);
        let mut stages: Vec<Ref> = match slope {
            Slope::Db12 => vec![Ref::new(rbj_hp(freq, std::f64::consts::FRAC_1_SQRT_2))],
            Slope::Db18 => vec![Ref::new(hp1(freq)), Ref::new(rbj_hp(freq, 1.0))],
            Slope::Db24 => vec![Ref::new(rbj_hp(freq, 0.541_196_1)), Ref::new(rbj_hp(freq, 1.306_563))],
        };
        let reference: Vec<f64> = src.iter().map(|&x| stages.iter_mut().fold(x as f64, |v, s| s.tick(v))).collect();
        let all = error_db(&out, &reference);
        let lf = error_db_lf(&out, &reference);
        eprintln!("HP-PRECISION {freq} Hz {slope:?}: error {all:.1} dB overall, {lf:.1} dB in 20–80 Hz");
        assert!(all < -60.0, "{freq} Hz {slope:?}: {all:.1} dB");
    }
}

#[test]
fn eq_lf_precision() {
    let n = 2 * SEC;
    let src = lf_signal(n);
    // (band index, freq, gain, q): low shelf and a low bell, both where the bilinear design is used.
    for (i, f, g, q) in [(0usize, 50.0, -9.0, 0.707), (1, 40.0, 9.0, 1.4), (1, 25.0, -12.0, 4.0)] {
        let mut eq = Equalizer::new(SR);
        let mut p = EqParams::default();
        p.bands[i] = EqBand { freq_hz: f as f32, gain_db: g as f32, q: q as f32 };
        eq.set_params(&p);
        eq.reset();
        let mut out = src.clone();
        run(&mut eq, &mut out);
        let mut r = Ref::new(if i == 0 { rbj_low_shelf(f, q, g) } else { rbj_bell(f, q, g) });
        let reference: Vec<f64> = src.iter().map(|&x| r.tick(x as f64)).collect();
        let all = error_db(&out, &reference);
        let lf = error_db_lf(&out, &reference);
        eprintln!("EQ-PRECISION band {i} {f} Hz {g:+} dB Q{q}: error {all:.1} dB overall, {lf:.1} dB in 20–80 Hz");
        assert!(all < -60.0, "{f} Hz: {all:.1} dB");
    }
}

#[test]
fn filters_cpu() {
    let mut h = HighPass::new(SR);
    h.set_params(&HighPassParams { freq_hz: 80.0, slope: Slope::Db24 });
    let hp = ns_per_sample(&mut h);
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    for (i, b) in p.bands.iter_mut().enumerate() {
        b.gain_db = if i % 2 == 0 { 4.0 } else { -3.0 };
    }
    eq.set_params(&p);
    let e = ns_per_sample(&mut eq);
    eprintln!("CPU high-pass 24 dB/oct {hp:.1} ns/sample, EQ four bands {e:.1} ns/sample");
}

// ------------------------------------------------------------------ EQ modulation

/// Energy of `x` farther than `width` Hz from `centre`, relative to the total, over frames with a
/// 4-term Blackman-Harris window (sidelobes below −92 dB, so the tone itself does not leak).
fn spurious_db(x: &[f32], centre: f64, width: f64) -> f64 {
    let n = 4096;
    let (mut out, mut total) = (0.0, 0.0);
    let win: Vec<f32> = (0..n)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / n as f64;
            (0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()) as f32
        })
        .collect();
    let mut start = 0;
    while start + n <= x.len() {
        let frame: Vec<f32> = x[start..start + n].iter().zip(&win).map(|(a, b)| a * b).collect();
        let p = power_spectrum(&frame);
        for (k, v) in p.iter().enumerate() {
            let f = k as f64 * SR as f64 / n as f64;
            total += v;
            if (f - centre).abs() > width {
                out += v;
            }
        }
        start += n / 2;
    }
    db10(out / total)
}

/// Sweeps one EQ band across a steady 1 kHz tone and returns the energy that is not the tone.
/// `every` is how often (samples) the band gets a new target: 480 is a dragged knob at 100 Hz,
/// 16 is smooth automation, where coefficient steps are all that is left to hear.
fn eq_sweep_spurious(every: usize, sweep: impl Fn(f64) -> EqBand) -> f64 {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[1] = sweep(0.0);
    eq.set_params(&p);
    eq.reset();
    let n = 2 * SEC;
    let mut x = sine(1_000.0, 0.25, n);
    for (i, c) in x.chunks_mut(every).enumerate() {
        let t = (i * every) as f64 / (1.5 * SEC as f64);
        p.bands[1] = sweep(t.min(1.0));
        eq.set_params(&p);
        for cc in c.chunks_mut(128) {
            eq.process(cc);
        }
    }
    spurious_db(&x, 1_000.0, 250.0)
}

#[test]
fn eq_sweep_zipper() {
    for every in [480, 16] {
        let freq = eq_sweep_spurious(every, |t| EqBand { freq_hz: (250.0 * 16f64.powf(t)) as f32, gain_db: 12.0, q: 3.0 });
        let gain = eq_sweep_spurious(every, |t| EqBand { freq_hz: 1_100.0, gain_db: (-24.0 + 48.0 * t) as f32, q: 2.0 });
        let q = eq_sweep_spurious(every, |t| EqBand { freq_hz: 1_200.0, gain_db: 15.0, q: (0.3 * 33f64.powf(t)) as f32 });
        eprintln!("EQ-ZIPPER new target every {every} samples, spurious energy: freq sweep {freq:.1} dB, gain sweep {gain:.1} dB, Q sweep {q:.1} dB");
        assert!(freq < -70.0 && gain < -85.0 && q < -85.0);
    }
}

// ------------------------------------------------------------------ resonance auto-detection

/// A voice stand-in: a glottal harmonic series whose pitch wanders (intonation and vibrato),
/// shaped by formants that sway with the vowel (the second one glides 900→2000 Hz and back),
/// plus breath noise. `rings` are then added as narrow analog-like boosts (frequency, Q, dB),
/// the way a room mode or a mic capsule resonance colours a voice.
fn synthetic_voice(n: usize, rings: &[(f64, f64, f64)]) -> Vec<f32> {
    let sr = SR as f64;
    let mut phase = 0.0f64;
    let mut rng = Lcg(5);
    let formants = |t: f64| {
        let sway = |c: f64, depth: f64, period: f64| c + depth * (2.0 * PI * t / period).sin();
        let f2 = 900.0 + 1_100.0 * (0.5 - 0.5 * (2.0 * PI * t / 3.0).cos());
        [(sway(600.0, 120.0, 2.3), 90.0), (f2, 110.0), (sway(2_600.0, 200.0, 3.7), 160.0), (sway(3_600.0, 200.0, 4.1), 220.0)]
    };
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            let f0 = 125.0 * (1.0 + 0.12 * (2.0 * PI * 0.45 * t).sin() + 0.03 * (2.0 * PI * 5.3 * t).sin());
            phase += 2.0 * PI * f0 / sr;
            let fm = formants(t);
            let mut v = 0.0;
            let mut k = 1.0;
            while k * f0 < 7_000.0 {
                let f = k * f0;
                let env: f64 = fm.iter().map(|&(c, b)| 1.0 / (1.0 + ((f - c) / b).powi(2)).sqrt()).sum();
                v += env / k * (k * phase).sin();
                k += 1.0;
            }
            (v * 0.08) as f32 + rng.next() * 0.003
        })
        .collect();
    for &(f, q, g) in rings {
        let mut r = Ref::new(rbj_bell(f, q, g));
        for v in x.iter_mut() {
            *v = r.tick(*v as f64) as f32;
        }
    }
    x
}

const RINGS: [(f64, f64, f64); 2] = [(1_370.0, 10.0, 12.0), (3_170.0, 10.0, 12.0)];

fn auto_params() -> ResonanceParams {
    ResonanceParams { auto: true, depth_db: 9.0, ..ResonanceParams::default() }
}

fn found(r: &Resonance) -> Vec<f32> {
    r.auto_bands().iter().flatten().copied().collect()
}

#[test]
fn resonance_auto_finds_steady_rings_and_ignores_a_gliding_formant() {
    let n = 8 * SEC;
    let mut x = synthetic_voice(n, &RINGS);
    let mut r = Resonance::new(SR);
    r.set_params(&auto_params());
    r.reset();
    let mut first = [None; 2];
    let (mut cut, mut blocks) = (0.0f32, 0);
    for (i, c) in x.chunks_mut(256).enumerate() {
        r.process(c);
        if i * 256 >= 5 * SEC {
            let gr = r.band_gain_reduction_db();
            cut += (0..RES_BANDS).filter(|&b| r.auto_bands()[b].is_some()).map(|b| gr[b]).sum::<f32>();
            blocks += 1;
        }
        let f = found(&r);
        for (k, ring) in RINGS.iter().enumerate() {
            if first[k].is_none() && f.iter().any(|&g| ((g as f64 / ring.0) - 1.0).abs() < 0.03) {
                first[k] = Some((i + 1) * 256);
            }
        }
    }
    let f = found(&r);
    let mean_cut = cut / blocks as f32 / f.len().max(1) as f32;
    eprintln!("RES-AUTO candidates {:?}", r.ring_candidates());
    eprintln!(
        "RES-AUTO found {f:?} Hz (rings at {:?}); first hit after {:?} s",
        RINGS.map(|r| r.0),
        first.map(|v| v.map(|s| s as f32 / SR))
    );
    for ring in RINGS {
        assert!(f.iter().any(|&g| ((g as f64 / ring.0) - 1.0).abs() < 0.03), "ring at {} Hz not found: {f:?}", ring.0);
    }
    for g in &f {
        assert!(RINGS.iter().any(|ring| ((*g as f64 / ring.0) - 1.0).abs() < 0.03), "{g} Hz is no ring: {f:?}");
    }
    // The same bands set by hand cut the same way: auto only decides where the bands go.
    let mut manual = Resonance::new(SR);
    let mut p = ResonanceParams { depth_db: 9.0, ..ResonanceParams::default() };
    for (b, ring) in p.bands.iter_mut().zip(RINGS) {
        *b = ResBand { enabled: true, freq_hz: ring.0 as f32, q: 8.0 };
    }
    manual.set_params(&p);
    manual.reset();
    let mut y = synthetic_voice(n, &RINGS);
    let (mut mcut, mut mblocks) = (0.0f32, 0);
    for (i, c) in y.chunks_mut(256).enumerate() {
        manual.process(c);
        if i * 256 >= 5 * SEC {
            mcut += manual.band_gain_reduction_db()[..2].iter().sum::<f32>();
            mblocks += 1;
        }
    }
    let manual_cut = mcut / mblocks as f32 / 2.0;
    eprintln!("RES-AUTO mean cut: auto bands {mean_cut:.2} dB, manual bands on the rings {manual_cut:.2} dB");
    assert!(mean_cut > 0.2 && mean_cut > 0.8 * manual_cut, "auto bands cut {mean_cut:.2} dB, manual {manual_cut:.2} dB");
}

#[test]
fn resonance_auto_leaves_a_clean_voice_alone() {
    let n = 8 * SEC;
    let mut x = synthetic_voice(n, &[]);
    let mut r = Resonance::new(SR);
    r.set_params(&auto_params());
    r.reset();
    let mut ever = Vec::new();
    for c in x.chunks_mut(256) {
        r.process(c);
        for g in found(&r) {
            if !ever.contains(&g) {
                ever.push(g);
            }
        }
    }
    eprintln!("RES-AUTO clean voice candidates {:?}", r.ring_candidates());
    eprintln!("RES-AUTO clean voice: bands ever placed {ever:?}");
    assert!(ever.is_empty(), "rings found in a clean voice: {ever:?}");
}

#[test]
fn resonance_auto_keeps_manual_bands_and_stops_when_off() {
    let n = 6 * SEC;
    let mut x = synthetic_voice(n, &RINGS);
    let mut r = Resonance::new(SR);
    let mut p = auto_params();
    p.bands[0] = ResBand { enabled: true, freq_hz: 500.0, q: 4.0 };
    r.set_params(&p);
    r.reset();
    run(&mut r, &mut x[..5 * SEC]);
    let auto = r.auto_bands();
    assert!(auto[0].is_none(), "manual band taken over: {auto:?}");
    assert!((r.band_freqs_hz()[0] - 500.0).abs() < 1.0);
    assert!(auto.iter().flatten().count() >= 2, "{auto:?}");
    p.auto = false;
    r.set_params(&p);
    run(&mut r, &mut x[5 * SEC..]);
    assert!(r.auto_bands().iter().all(Option::is_none));
    let gr = r.band_gain_reduction_db();
    assert!(gr[1..].iter().all(|g| *g < 0.5), "auto cuts must release once auto is off: {gr:?}");
}

#[test]
fn resonance_auto_cpu() {
    let mut off = Resonance::new(SR);
    let mut p = auto_params();
    p.auto = false;
    for b in p.bands.iter_mut().take(2) {
        b.enabled = true;
    }
    off.set_params(&p);
    let mut on = Resonance::new(SR);
    on.set_params(&auto_params());
    let a = ns_per_sample(&mut off);
    let b = ns_per_sample(&mut on);
    eprintln!("CPU resonance two manual bands {a:.1} ns/sample, auto {b:.1} ns/sample");
}
