//! Match EQ: accuracy of the solved graphic EQ, amount scaling, transparency, hardening,
//! block-size invariance, no allocations, CPU cost.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::PI;

use voicechain_dsp::*;

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    if ARMED.with(Cell::get) {
        COUNT.with(|c| c.set(c.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    COUNT.with(Cell::get)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

/// Random curve as the analysis makes them: independent bands, smoothed over neighbours,
/// scaled so the largest band is at ±9 dB.
fn random_curve(seed: u64) -> [f32; MATCH_BANDS] {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let raw: [f32; MATCH_BANDS] = std::array::from_fn(|_| rng.next() * 9.0);
    let s: [f32; MATCH_BANDS] = std::array::from_fn(|k| {
        let l = raw[k.saturating_sub(1)];
        let r = raw[(k + 1).min(MATCH_BANDS - 1)];
        0.25 * l + 0.5 * raw[k] + 0.25 * r
    });
    let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-3);
    s.map(|v| v * 9.0 / peak)
}

/// Magnitude of the settled impulse response at `freqs`, dB.
fn measure(eq: &mut MatchEq, sr: f32, freqs: &[f64]) -> Vec<f64> {
    eq.reset();
    let n = sr as usize / 2;
    let mut h = vec![0.0f32; n];
    h[0] = 1.0;
    eq.process(&mut h);
    freqs
        .iter()
        .map(|&f| {
            let w = 2.0 * PI * f / sr as f64;
            let (sc, ss) = (w.cos(), -w.sin());
            let (mut pc, mut ps) = (1.0f64, 0.0f64);
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for &v in &h {
                re += v as f64 * pc;
                im += v as f64 * ps;
                (pc, ps) = (pc * sc - ps * ss, pc * ss + ps * sc);
            }
            10.0 * (re * re + im * im).log10()
        })
        .collect()
}

/// Catmull-Rom interpolation of the band curve in log frequency.
fn interp(curve: &[f32; MATCH_BANDS], f: f64) -> f64 {
    let x = (3.0 * (f / 62.5).log2()).clamp(0.0, (MATCH_BANDS - 1) as f64);
    let i = (x.floor() as usize).min(MATCH_BANDS - 2);
    let t = x - i as f64;
    let at = |k: isize| curve[k.clamp(0, MATCH_BANDS as isize - 1) as usize] as f64;
    let (p0, p1, p2, p3) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
    0.5 * (2.0 * p1 + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t)
}

#[test]
fn centres_are_third_octaves_from_63_hz_to_16_khz() {
    let c = match_centres();
    assert_eq!(MATCH_BANDS, 25);
    assert!((c[0] - 62.5).abs() < 1e-3 && (c[12] - 1000.0).abs() < 1e-3 && (c[24] - 16_000.0).abs() < 0.1);
}

#[test]
fn random_curves_are_hit_at_and_between_centres() {
    let centres: Vec<f64> = match_centres().iter().map(|&f| f as f64).collect();
    // 1/12-octave steps between the first and last centre, centres excluded.
    let between: Vec<f64> = (0..=96).filter(|i| i % 4 != 0).map(|i| 62.5 * (i as f64 / 12.0).exp2()).collect();
    let (mut worst_c, mut worst_b) = (0.0f64, 0.0f64);
    for sr in [48_000.0f32, 44_100.0, 96_000.0] {
        let mut eq = MatchEq::new(sr);
        for seed in 1..=12u64 {
            let curve = random_curve(seed);
            eq.set_params(&MatchEqParams { gains_db: curve, amount: 100.0 });
            let at_c = measure(&mut eq, sr, &centres);
            let at_b = measure(&mut eq, sr, &between);
            for (k, m) in at_c.iter().enumerate() {
                let e = (m - curve[k] as f64).abs();
                worst_c = worst_c.max(e);
                assert!(e <= 1.0, "{sr} Hz seed {seed}: band {} Hz is {m:.2} dB, want {:.2}", centres[k], curve[k]);
            }
            for (f, m) in between.iter().zip(&at_b) {
                let want = interp(&curve, *f);
                let e = (m - want).abs();
                worst_b = worst_b.max(e);
                assert!(e <= 1.5, "{sr} Hz seed {seed}: {f:.0} Hz is {m:.2} dB, smooth curve {want:.2}");
            }
            let fg = eq.filter_gains_db();
            assert!(fg.iter().all(|g| g.is_finite() && g.abs() <= 24.0));
        }
    }
    eprintln!("match eq accuracy: centres within {worst_c:.2} dB, between centres within {worst_b:.2} dB");
}

#[test]
fn amount_scales_the_curve_in_db() {
    let sr = 48_000.0;
    let centres: Vec<f64> = match_centres().iter().map(|&f| f as f64).collect();
    let mut eq = MatchEq::new(sr);
    let mut worst = 0.0f64;
    for seed in [3u64, 7, 11] {
        let curve = random_curve(seed);
        eq.set_params(&MatchEqParams { gains_db: curve, amount: 100.0 });
        let full = measure(&mut eq, sr, &centres);
        eq.set_params(&MatchEqParams { gains_db: curve, amount: 50.0 });
        let half = measure(&mut eq, sr, &centres);
        for k in 0..MATCH_BANDS {
            let e = (half[k] - 0.5 * full[k]).abs();
            worst = worst.max(e);
            assert!(e <= 0.5, "seed {seed} band {}: half {:.2} vs full {:.2}", centres[k], half[k], full[k]);
        }
        eq.set_params(&MatchEqParams { gains_db: curve, amount: 0.0 });
        let none = measure(&mut eq, sr, &centres);
        assert!(none.iter().all(|v| v.abs() < 1e-4), "amount 0 must be flat");
    }
    eprintln!("match eq amount 50 %: within {worst:.2} dB of half the full curve");
}

#[test]
fn default_and_flat_curves_are_transparent() {
    let mut rng = Rng(5);
    let input: Vec<f32> = (0..20_000).map(|_| rng.next() * 0.5).collect();
    let mut eq = MatchEq::new(48_000.0);
    let mut out = input.clone();
    eq.process(&mut out);
    assert!(input.iter().zip(&out).all(|(a, b)| (a - b).abs() <= 1e-6), "default must pass through");

    // A curve that glides back to flat ends up transparent again.
    eq.set_params(&MatchEqParams { gains_db: random_curve(4), amount: 100.0 });
    let mut tmp = input.clone();
    eq.process(&mut tmp);
    eq.set_params(&MatchEqParams { gains_db: [0.0; MATCH_BANDS], amount: 100.0 });
    let mut settle = vec![0.0f32; 48_000];
    eq.process(&mut settle);
    let mut out = input.clone();
    eq.process(&mut out);
    assert!(input.iter().zip(&out).all(|(a, b)| (a - b).abs() <= 1e-6), "flat curve must pass through");

    eq.set_params(&MatchEqParams { gains_db: random_curve(4), amount: 0.0 });
    let mut out = input.clone();
    eq.process(&mut out);
    let mut out = input.clone();
    eq.process(&mut out);
    assert!(input.iter().zip(&out).all(|(a, b)| (a - b).abs() <= 1e-6), "amount 0 must pass through");
    assert_eq!(eq.latency_samples(), 0);
}

#[test]
fn hostile_params_and_input_stay_finite() {
    for sr in [48_000.0f32, 44_100.0, 32_000.0, 16_000.0, 192_000.0, f32::NAN, 0.0, -1.0] {
        let mut eq = MatchEq::new(sr);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e9, -1e9] {
            eq.set_params(&MatchEqParams { gains_db: [bad; MATCH_BANDS], amount: bad });
            let mut buf: Vec<f32> = (0..4096).map(|i| ((i as f32) * 0.37).sin() * 0.8).collect();
            eq.process(&mut buf);
            assert!(buf.iter().all(|v| v.is_finite()), "{sr} Hz with {bad}");
            let p = eq.params();
            assert!(p.amount.is_finite() && p.gains_db.iter().all(|g| g.is_finite() && g.abs() <= MATCH_MAX_DB));
        }
        // Extreme alternating curve and loud input.
        let alt: [f32; MATCH_BANDS] = std::array::from_fn(|k| if k % 2 == 0 { 12.0 } else { -12.0 });
        eq.set_params(&MatchEqParams { gains_db: alt, amount: 100.0 });
        let mut buf: Vec<f32> = (0..48_000).map(|i| if i % 997 == 0 { 1e4 } else { ((i as f32) * 0.11).sin() * 100.0 }).collect();
        eq.process(&mut buf);
        assert!(buf.iter().all(|v| v.is_finite()), "{sr} Hz alternating curve");
        assert!(eq.filter_gains_db().iter().all(|g| g.is_finite()));
        assert!(eq.response_db(1000.0).is_finite());
    }
}

fn run_blocks(block: usize) -> Vec<f32> {
    let mut rng = Rng(9);
    let mut x: Vec<f32> = (0..96_000).map(|_| rng.next() * 0.5).collect();
    let mut eq = MatchEq::new(48_000.0);
    eq.set_params(&MatchEqParams { gains_db: random_curve(2), amount: 100.0 });
    // Parameter changes land at fixed sample positions for every block size.
    let changes = [(0usize, random_curve(2), 100.0f32), (30_000, random_curve(8), 60.0), (61_000, random_curve(8), 100.0)];
    let mut done = 0;
    let mut c = 0;
    while done < x.len() {
        if c < changes.len() && changes[c].0 <= done {
            eq.set_params(&MatchEqParams { gains_db: changes[c].1, amount: changes[c].2 });
            c += 1;
        }
        let next = changes.get(c).map_or(x.len(), |ch| ch.0);
        let n = block.min(next - done).min(x.len() - done);
        eq.process(&mut x[done..done + n]);
        done += n;
    }
    x
}

#[test]
fn block_size_does_not_change_the_output() {
    let reference = run_blocks(128);
    let mut rng = Rng(9);
    let dry: Vec<f32> = (0..reference.len()).map(|_| rng.next() * 0.5).collect();
    let changed = reference.iter().zip(&dry).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(changed > 0.05, "the curve should change the sound");
    for block in [1usize, 7, 31, 64, 480, 1000, 4096] {
        let out = run_blocks(block);
        let worst = reference.iter().zip(&out).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst <= 1e-6, "block {block}: differs by {worst}");
    }
}

#[test]
fn curve_changes_glide_without_clicks() {
    let sr = 48_000.0;
    let n = 48_000;
    let x: Vec<f32> = (0..n).map(|i| 0.25 * (2.0 * PI * 450.0 * i as f64 / sr as f64).sin() as f32).collect();
    let mut eq = MatchEq::new(sr);
    let mut flat = x.clone();
    eq.process(&mut flat[..n / 2]);
    let curve: [f32; MATCH_BANDS] = std::array::from_fn(|k| if (8..=11).contains(&k) { 9.0 } else { 0.0 });
    eq.set_params(&MatchEqParams { gains_db: curve, amount: 100.0 });
    eq.process(&mut flat[n / 2..]);
    // Largest sample-to-sample step: a jump in the coefficients would show as a spike.
    let step = |s: &[f32]| s.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let before = step(&flat[n / 4..n / 2]);
    let after = step(&flat[3 * n / 4..]);
    let during = step(&flat[n / 2..3 * n / 4]);
    assert!(after > before * 2.0, "the boost should be audible: {before} → {after}");
    assert!(during <= after * 1.05, "glide steps {during} vs settled {after}");
}

#[test]
fn audio_thread_does_not_allocate() {
    let mut eq = MatchEq::new(48_000.0);
    let mut buf = vec![0.1f32; 4096];
    let n = allocations(|| {
        for seed in 1..20u64 {
            eq.set_params(&MatchEqParams { gains_db: random_curve(seed), amount: (seed * 5) as f32 });
            eq.process(&mut buf[..(seed as usize * 211) % 4096 + 1]);
        }
        eq.reset();
        eq.process(&mut buf);
    });
    assert_eq!(n, 0, "allocations on the audio thread: {n}");
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn cpu_cost_per_sample() {
    let mut rng = Rng(11);
    let mut x: Vec<f32> = (0..480_000).map(|_| rng.next() * 0.5).collect();
    let mut eq = MatchEq::new(48_000.0);
    eq.set_params(&MatchEqParams { gains_db: random_curve(6), amount: 100.0 });
    eq.reset();
    let t = std::time::Instant::now();
    for chunk in x.chunks_mut(128) {
        eq.process(std::hint::black_box(chunk));
    }
    let steady = t.elapsed().as_secs_f64() * 1e9 / x.len() as f64;
    // Constant gliding: the curve changes every 2400 samples.
    let t = std::time::Instant::now();
    for (i, chunk) in x.chunks_mut(128).enumerate() {
        if i % 20 == 0 {
            eq.set_params(&MatchEqParams { gains_db: random_curve(i as u64 + 1), amount: 100.0 });
        }
        eq.process(std::hint::black_box(chunk));
    }
    let gliding = t.elapsed().as_secs_f64() * 1e9 / x.len() as f64;
    let t = std::time::Instant::now();
    for i in 0..200u64 {
        eq.set_params(&MatchEqParams { gains_db: random_curve(i + 100), amount: 100.0 });
    }
    let solve_us = t.elapsed().as_secs_f64() * 1e6 / 200.0;
    std::hint::black_box(&x);
    eprintln!("cpu match eq: {steady:.1} ns/sample steady, {gliding:.1} ns/sample while gliding, set_params {solve_us:.1} µs");
    assert!(steady < 2_000.0 && gliding < 4_000.0);
}
