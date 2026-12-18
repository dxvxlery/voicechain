//! Objective checks of the dynamic EQ: steady-state cut and lift against the level, the
//! lift gate in silence, transparency away from the bands, zipper-free gain motion, hostile
//! input and parameters, block-size invariance and cost.
//! Every test prints what it measured (`cargo test -- --nocapture`).

use std::f64::consts::PI;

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

/// Sine with peak `peak_db` dBFS.
fn sine(freq: f64, peak_db: f32, n: usize) -> Vec<f32> {
    let a = db_to_amp(peak_db);
    (0..n).map(|i| a * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn db_to_amp(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn tone_amplitude(x: &[f32], freq: f64) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let ph = 2.0 * PI * freq * i as f64 / SR as f64;
        re += v as f64 * ph.cos();
        im += v as f64 * ph.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
}

fn run(m: &mut DynEq, x: &mut [f32], block: usize) {
    for c in x.chunks_mut(block) {
        m.process(c);
    }
}

fn dyneq(p: DynEqParams) -> DynEq {
    let mut m = DynEq::new(SR);
    m.set_params(&p);
    m.reset();
    m
}

fn only(band: usize) -> DynEqParams {
    let mut p = DynEqParams::default();
    for (i, b) in p.bands.iter_mut().enumerate() {
        b.on = i == band;
    }
    p
}

/// Steady-state level change (dB) of a `freq` tone at `peak_db` after 1.5 s, and the
/// gain the band reports.
fn steady_change(p: DynEqParams, band: usize, freq: f64, peak_db: f32) -> (f32, f32) {
    let mut m = dyneq(p);
    let x = sine(freq, peak_db, 3 * SEC / 2);
    let mut y = x.clone();
    run(&mut m, &mut y, 128);
    let tail = SEC;
    let change = db(tone_amplitude(&y[tail..], freq)) - db(tone_amplitude(&x[tail..], freq));
    (change, m.band_gain_db(band))
}

#[test]
fn box_band_cuts_loud_words_only() {
    let (loud, g_loud) = steady_change(only(0), 0, 450.0, -10.0);
    let (quiet, g_quiet) = steady_change(only(0), 0, 450.0, -50.0);
    eprintln!("band 1 450 Hz: -10 dBFS -> {loud:+.2} dB (reported {g_loud:+.2}), -50 dBFS -> {quiet:+.3} dB (reported {g_quiet:+.2})");
    assert!((loud + 4.0).abs() <= 0.7, "loud box cut {loud}");
    assert!((g_loud + 4.0).abs() <= 0.7, "reported cut {g_loud}");
    assert!(quiet.abs() < 0.3, "quiet box changed by {quiet}");
    let (all, _) = steady_change(DynEqParams::default(), 0, 450.0, -10.0);
    eprintln!("band 1 with all defaults on: -10 dBFS -> {all:+.2} dB");
    assert!((all + 4.0).abs() <= 0.7);
}

#[test]
fn presence_band_lifts_quiet_words_only() {
    let (quiet, g_quiet) = steady_change(only(1), 1, 3500.0, -55.0);
    let (loud, g_loud) = steady_change(only(1), 1, 3500.0, -15.0);
    eprintln!("band 2 3.5 kHz: -55 dBFS -> {quiet:+.2} dB (reported {g_quiet:+.2}), -15 dBFS -> {loud:+.3} dB (reported {g_loud:+.2})");
    assert!((quiet - 3.0).abs() <= 0.7, "quiet presence lift {quiet}");
    assert!(loud.abs() < 0.3, "loud presence changed by {loud}");

    // Pause noise at -90 dBFS and true silence: the gate keeps the lift off.
    let mut m = dyneq(only(1));
    let x = noise(2 * SEC, db_to_amp(-90.0) * 3f32.sqrt(), 5);
    let mut y = x.clone();
    run(&mut m, &mut y, 128);
    let change = db(rms(&y[SEC..])) - db(rms(&x[SEC..]));
    eprintln!("band 2 in -90 dBFS noise: {change:+.3} dB, reported gain {:+.3}", m.band_gain_db(1));
    assert!(change.abs() < 0.1, "noise lifted by {change}");
    assert_eq!(m.band_gain_db(1), 0.0);

    let mut silence = vec![0.0f32; SEC];
    let mut m = dyneq(only(1));
    run(&mut m, &mut silence, 128);
    eprintln!("band 2 in silence: reported gain {:+.3}", m.band_gain_db(1));
    assert!(silence.iter().all(|v| *v == 0.0));
    assert_eq!(m.band_gain_db(1), 0.0);
}

#[test]
fn off_bands_and_far_tones_pass_unchanged() {
    // Bands 3 and 4 off but set to act hard on this tone.
    let mut p = DynEqParams::default();
    p.bands[2] = DynBand { on: false, freq_hz: 10000.0, q: 1.0, thr_db: -70.0, range_db: -18.0, att_ms: 1.0, rel_ms: 50.0 };
    p.bands[3] = DynBand { on: false, freq_hz: 10000.0, q: 1.0, thr_db: 0.0, range_db: 12.0, att_ms: 1.0, rel_ms: 50.0 };
    for peak in [-20.0f32] {
        let x = sine(10000.0, peak, 3 * SEC / 2);
        let mut y = x.clone();
        let mut m = dyneq(p);
        run(&mut m, &mut y, 128);
        let change = db(tone_amplitude(&y[SEC..], 10000.0)) - db(tone_amplitude(&x[SEC..], 10000.0));
        let gains: Vec<f32> = (0..DYNEQ_BANDS).map(|i| m.band_gain_db(i)).collect();
        eprintln!("10 kHz at {peak} dBFS, defaults + off bands: {change:+.3} dB, band gains {gains:?}");
        assert!(change.abs() < 0.1, "far tone changed by {change}");
    }

    // Everything off: the output is the input.
    let mut p = DynEqParams::default();
    p.bands.iter_mut().for_each(|b| b.on = false);
    let x = sine(450.0, -10.0, SEC);
    let mut y = x.clone();
    run(&mut dyneq(p), &mut y, 128);
    let diff = x.iter().zip(&y).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    eprintln!("all bands off: max difference {diff:e}");
    assert!(diff == 0.0);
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
        let w = -2.0 * PI / len as f64;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (c, si) = ((w * k as f64).cos(), (w * k as f64).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let tr = re[b] * c - im[b] * si;
                let ti = re[b] * si + im[b] * c;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// Worst THD+N (dB) over Blackman-Harris frames: power more than `guard` Hz away from `f0`
/// against the power near it.
fn worst_thdn(x: &[f32], f0: f64, guard: f64) -> f32 {
    const N: usize = 4096;
    let win: Vec<f64> = (0..N)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / N as f64;
            0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
        })
        .collect();
    let mut worst = f32::NEG_INFINITY;
    let mut start = SEC / 10;
    while start + N <= x.len() {
        let mut re: Vec<f64> = (0..N).map(|i| x[start + i] as f64 * win[i]).collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im);
        let (mut near, mut far) = (0.0, 0.0);
        for k in 1..N / 2 {
            let p = re[k] * re[k] + im[k] * im[k];
            if ((k as f64 * SR as f64 / N as f64) - f0).abs() <= guard {
                near += p;
            } else {
                far += p;
            }
        }
        worst = worst.max((10.0 * (far / near.max(1e-300)).log10()) as f32);
        start += N / 2;
    }
    worst
}

/// A tone that ramps between two levels (dBFS) and back, so the band crosses its threshold
/// both ways.
fn ramp_tone(freq: f64, lo_db: f32, hi_db: f32) -> Vec<f32> {
    let seg = [(0.2, lo_db, lo_db), (0.5, lo_db, hi_db), (0.3, hi_db, hi_db), (0.5, hi_db, lo_db), (0.3, lo_db, lo_db)];
    let mut x = Vec::new();
    for (secs, a, b) in seg {
        let n = (secs * SR as f64) as usize;
        for i in 0..n {
            let d = a + (b - a) * (0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos());
            let t = x.len() as f64 / SR as f64;
            x.push(db_to_amp(d) * (2.0 * PI * freq * t).sin() as f32);
        }
    }
    x
}

#[test]
fn gain_moves_without_zipper() {
    for (name, band, freq, lo, hi, att, rel) in [
        ("box cut", 0usize, 450.0, -50.0f32, -5.0f32, 10.0f32, 150.0f32),
        ("box cut fast", 0, 450.0, -50.0, -5.0, 0.5, 10.0),
        ("presence lift", 1, 3500.0, -80.0, -20.0, 10.0, 200.0),
        ("presence lift fast", 1, 3500.0, -80.0, -20.0, 0.5, 10.0),
    ] {
        let mut p = only(band);
        p.bands[band].att_ms = att;
        p.bands[band].rel_ms = rel;
        if band == 0 {
            p.bands[0].range_db = -12.0;
        } else {
            p.bands[1].range_db = 9.0;
        }
        let x = ramp_tone(freq, lo, hi);
        let mut y = x.clone();
        let mut m = dyneq(p);
        let mut lo_g = 0.0f32;
        let mut hi_g = 0.0f32;
        for c in y.chunks_mut(128) {
            m.process(c);
            lo_g = lo_g.min(m.band_gain_db(band));
            hi_g = hi_g.max(m.band_gain_db(band));
        }
        // Power more than 150 Hz from the tone (zipper, ripple products), and more than 1 kHz
        // away (the control-rate images at 3 kHz).
        let dry = worst_thdn(&x, freq, 150.0);
        let wet = worst_thdn(&y, freq, 150.0);
        let wet_far = worst_thdn(&y, freq, 1000.0);
        eprintln!(
            "{name}: gain swept {lo_g:+.1}..{hi_g:+.1} dB, worst THD+N dry {dry:.1} dB, wet {wet:.1} dB (beyond 1 kHz {wet_far:.1} dB)"
        );
        assert!(hi_g - lo_g > 2.5, "{name}: the band never moved");
        assert!(wet < -60.0, "{name}: THD+N {wet} dB");
    }
}

#[test]
fn hostile_params_and_input_stay_finite() {
    let voice: Vec<f32> = (0..SEC / 2)
        .map(|i| {
            let t = i as f32 / SR;
            0.3 * (2.0 * std::f32::consts::PI * 180.0 * t).sin() + 0.1 * (2.0 * std::f32::consts::PI * 5200.0 * t).sin()
        })
        .collect();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -1e9, 1e9] {
        let band = DynBand { on: true, freq_hz: bad, q: bad, thr_db: bad, range_db: bad, att_ms: bad, rel_ms: bad };
        let mut m = dyneq(DynEqParams { bands: [band; DYNEQ_BANDS] });
        let mut y = voice.clone();
        run(&mut m, &mut y, 97);
        assert!(y.iter().all(|v| v.is_finite()), "params {bad}");
        let p = m.params();
        assert!(p.bands.iter().all(|b| b.freq_hz.is_finite() && b.q.is_finite() && b.range_db.is_finite()));
    }
    // Extreme corners of the legal ranges, at several sample rates.
    for sr in [8000.0f32, 44_100.0, 96_000.0, 192_000.0] {
        for (freq, q, thr, range, att, rel) in
            [(40.0, 0.3, -70.0, 12.0, 0.5, 10.0), (16000.0, 8.0, 0.0, -18.0, 200.0, 2000.0), (40.0, 8.0, -70.0, -18.0, 0.5, 10.0)]
        {
            let band = DynBand { on: true, freq_hz: freq, q, thr_db: thr, range_db: range, att_ms: att, rel_ms: rel };
            let mut m = DynEq::new(sr);
            m.set_params(&DynEqParams { bands: [band; DYNEQ_BANDS] });
            let mut y = voice.clone();
            run(&mut m, &mut y, 64);
            assert!(y.iter().all(|v| v.is_finite()), "sr {sr} band {band:?}");
        }
    }
    // Garbage samples in the audio.
    let mut m = dyneq(DynEqParams::default());
    let mut y = voice.clone();
    for (i, v) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -3e38, f32::MIN_POSITIVE].into_iter().enumerate() {
        y[1000 + i * 777] = v;
    }
    run(&mut m, &mut y, 128);
    let mut after = voice.clone();
    run(&mut m, &mut after, 128);
    let peak = after.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    eprintln!("after garbage input: finite {}, next block peak {peak:.3}", y.iter().all(|v| v.is_finite()));
    assert!(y.iter().all(|v| v.is_finite()) && after.iter().all(|v| v.is_finite()));
    assert!(peak < 1.0, "recovered output peak {peak}");
}

/// Words and pauses: a vowel-like buzz with a sibilant layer, amplitude shaped into syllables
/// from -50 to -8 dBFS, with room noise underneath.
fn speechy(n: usize) -> Vec<f32> {
    let mut r = Lcg(9);
    let mut hiss = 0.0f32;
    (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            let syl = (t * 3.1).fract();
            let env_db = if syl < 0.7 { -8.0 - 42.0 * ((t * 0.37).fract() as f32) } else { -90.0 };
            let buzz: f64 = (1..=20).map(|k| (2.0 * PI * 140.0 * k as f64 * t + 0.4 * k as f64).sin() / k as f64).sum();
            hiss += (r.next() - hiss) * 0.6;
            db_to_amp(env_db) * (0.6 * buzz as f32 + 0.3 * hiss) + 3e-4 * r.next()
        })
        .collect()
}

fn all_on() -> DynEqParams {
    let mut p = DynEqParams::default();
    p.bands.iter_mut().for_each(|b| b.on = true);
    p.bands[0].att_ms = 0.5;
    p.bands[3].rel_ms = 10.0;
    p
}

#[test]
fn block_size_does_not_change_the_output() {
    let x = speechy(2 * SEC);
    let mut reference = x.clone();
    run(&mut dyneq(all_on()), &mut reference, 4096);
    let moved: f32 = x.iter().zip(&reference).fold(0.0, |m, (a, b)| m.max((a - b).abs()));
    assert!(moved > 1e-3, "the EQ did nothing ({moved})");
    for block in [1usize, 37, 64, 4096] {
        let mut y = x.clone();
        run(&mut dyneq(all_on()), &mut y, block);
        let diff = reference.iter().zip(&y).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        eprintln!("block {block}: max difference from block 4096 {diff:e}");
        assert!(diff <= 1e-5, "block {block} differs by {diff}");
    }
}

#[test]
fn reports_cost_with_all_bands_on() {
    let mut x = speechy(10 * SEC);
    let mut m = dyneq(all_on());
    let t = std::time::Instant::now();
    for chunk in x.chunks_mut(128) {
        m.process(std::hint::black_box(chunk));
    }
    let ns = t.elapsed().as_secs_f64() * 1e9 / x.len() as f64;
    std::hint::black_box(&x);
    let mut p = DynEqParams::default();
    p.bands.iter_mut().for_each(|b| b.on = false);
    let mut idle = dyneq(p);
    let mut x = speechy(10 * SEC);
    let t = std::time::Instant::now();
    for chunk in x.chunks_mut(128) {
        idle.process(std::hint::black_box(chunk));
    }
    let off = t.elapsed().as_secs_f64() * 1e9 / x.len() as f64;
    eprintln!("cost: dynamic EQ 4 bands {ns:.1} ns/sample ({:.2}% of one core at 48 kHz), all off {off:.1} ns/sample", ns * 48_000.0 / 1e7);
    assert!(ns < 2000.0, "dynamic EQ costs {ns} ns per sample");
}
