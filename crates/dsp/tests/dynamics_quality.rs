//! Objective checks of the gate, de-esser, leveler and breath control on synthetic speech-like
//! signals: voiced onsets, keyboard clicks, desk thumps, sibilants, breaths and pauses.
//! Every test prints what it measured (`cargo test -- --nocapture`).

use std::f64::consts::PI;

use voicechain_dsp::leveler::k_weighting;
use voicechain_dsp::svf::{Svf, SvfCoefs};
use voicechain_dsp::util::{peaking_amp, Angle, Biquad};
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

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
}

/// Voiced speech stand-in: `f0` with `harmonics` partials falling as 1/k, peak-normalised.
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

/// Vowel stand-in: harmonics of `f0` up to 5 kHz with a -6 dB/octave source shaped by three
/// formants (F1 700, F2 1200, F3 2600 Hz), scattered phases, peak-normalised.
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

/// Raised-cosine fade-in over `ms` (real voice onsets take a few ms to build up).
fn fade_in(x: &mut [f32], ms: f32) {
    let n = (ms * SR / 1000.0) as usize;
    for (i, v) in x.iter_mut().take(n).enumerate() {
        *v *= 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos();
    }
}

/// Keyboard click: a broadband crack and a 3.5 kHz ring, both dying within a few ms.
fn click(n: usize, peak: f32, seed: u32) -> Vec<f32> {
    let mut r = Lcg(seed);
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let crack = r.next() * (-t / 0.0015).exp();
            let ring = 0.5 * (2.0 * std::f32::consts::PI * 3500.0 * t).sin() * (-t / 0.003).exp();
            peak * (crack + ring)
        })
        .collect()
}

/// Desk thump: a 70 Hz knock dying in ~25 ms with a little contact noise. `onset_ms` 0 is a
/// hard knock (its corner is broadband), a few ms a soft one heard through the desk.
fn thump(n: usize, peak: f32, onset_ms: f32, seed: u32) -> Vec<f32> {
    let mut r = Lcg(seed);
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let knock = (2.0 * std::f32::consts::PI * 70.0 * t).sin() * (-t / 0.025).exp();
            let contact = 0.03 * r.next() * (-t / 0.001).exp();
            peak * (knock + contact)
        })
        .collect();
    if onset_ms > 0.0 {
        fade_in(&mut x, onset_ms);
    }
    x
}

fn filtered(x: &[f32], c: SvfCoefs, passes: usize) -> Vec<f32> {
    let mut y = x.to_vec();
    for _ in 0..passes {
        let mut f = Svf::new(c);
        y.iter_mut().for_each(|v| *v = f.tick(*v));
    }
    y
}

/// A sibilant: noise shaped around `centre` Hz, scaled to `rms_db` dBFS RMS.
fn sibilant(n: usize, centre: f32, q: f32, rms_db: f32, seed: u32) -> Vec<f32> {
    let mut y = filtered(&noise(n, 1.0, seed), SvfCoefs::bandpass(SR, centre, q), 2);
    let k = db_to_amp(rms_db) / rms(&y);
    y.iter_mut().for_each(|v| *v *= k);
    y
}

fn add(a: &mut [f32], b: &[f32]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += *y;
    }
}

fn energy(x: &[f32]) -> f64 {
    x.iter().map(|v| (*v as f64) * (*v as f64)).sum()
}

fn rms(x: &[f32]) -> f32 {
    (energy(x) / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn db_to_amp(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

fn max_abs(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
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

fn run<M: Module>(m: &mut M, x: &mut [f32]) {
    for c in x.chunks_mut(128) {
        m.process(c);
    }
}

fn change_db(before: &[f32], after: &[f32]) -> f32 {
    db(rms(after)) - db(rms(before))
}

// ---------------------------------------------------------------- svf

#[test]
fn svf_from_biquad_has_the_same_response() {
    let a = Angle::new(SR, 6500.0);
    let bq = peaking_amp(a.cos, a.alpha(1.41), 10f64.powf(-12.0 / 40.0));
    let mut b = Biquad::new(bq);
    let mut s = Svf::new(SvfCoefs::from_biquad(&bq).expect("stable"));
    let x = noise(SEC / 4, 0.5, 1);
    let worst = x.iter().fold(0.0f32, |m, &v| m.max((b.tick(v) - s.tick(v)).abs()));
    eprintln!("svf: matched 6.5 kHz bell as SVF differs from the biquad by at most {worst:.2e}");
    assert!(worst < 1e-4, "SVF and biquad differ by {worst}");
}

// ---------------------------------------------------------------- gate

const FLOOR: f32 = 3e-4; // about -74 dBFS RMS of room noise

fn gate(p: GateParams) -> Gate {
    let mut g = Gate::new(SR);
    g.set_params(&p);
    g.reset();
    g
}

fn gate_params() -> GateParams {
    GateParams { threshold_db: -45.0, ..GateParams::default() }
}

/// 300 ms of room noise, then `event` (on top of the noise), then room noise again.
fn with_room(event: &[f32], tail: usize, seed: u32) -> (Vec<f32>, usize) {
    let lead = 300 * MS;
    let mut x = noise(lead + event.len() + tail, FLOOR, seed);
    add(&mut x[lead..], event);
    (x, lead)
}

fn kept_ratio(dry: &[f32], wet: &[f32]) -> f64 {
    energy(wet) / energy(dry).max(1e-30)
}

#[test]
fn gate_keeps_voiced_onsets_whole() {
    for (f0, rise, attack, want) in [
        (150.0, 3.0, 1.0, 0.95),
        (220.0, 3.0, 1.0, 0.95),
        (150.0, 5.0, 1.0, 0.95),
        // The fundamental and half the 2nd harmonic sit under the 250 Hz sidechain
        // high-pass, so a low voice is detected ~1 ms later.
        (110.0, 3.0, 1.0, 0.93),
        (110.0, 3.0, 0.5, 0.95),
        // A hard step onset loses what the 1 ms fade-in removes (5/8 ms of 10).
        (150.0, 0.0, 1.0, 0.92),
        (150.0, 0.0, 0.5, 0.95),
    ] {
        let mut v = vowel(300 * MS, f0, 0.1, 1);
        if rise > 0.0 {
            fade_in(&mut v, rise);
        }
        let (dry, at) = with_room(&v, 200 * MS, 3);
        let mut wet = dry.clone();
        let mut g = gate(GateParams { attack_ms: attack, ..gate_params() });
        run(&mut g, &mut wet);
        let first = at..at + 10 * MS;
        let kept = kept_ratio(&dry[first.clone()], &wet[first]);
        let body = at + 10 * MS..at + 300 * MS;
        let body_db = change_db(&dry[body.clone()], &wet[body]);
        eprintln!(
            "gate: voiced onset f0 {f0} Hz, rise {rise} ms, attack {attack} ms: first 10 ms kept {:.1}%, body {body_db:+.2} dB, clicks {}",
            kept * 100.0,
            g.clicks_rejected()
        );
        assert_eq!(g.clicks_rejected(), 0, "a voiced onset was taken for a click");
        assert!(body_db.abs() < 0.1, "voice body changed by {body_db} dB");
        assert!(kept >= want, "only {:.1}% of the onset kept", kept * 100.0);
    }
}

#[test]
fn gate_closes_fast_after_keyboard_clicks() {
    let mut worst_tail = f32::MAX;
    for seed in 1..=6u32 {
        let c = click(40 * MS, 0.3, seed);
        let (dry, at) = with_room(&c, 400 * MS, 10 + seed);
        let mut wet = dry.clone();
        let mut g = gate(gate_params());
        run(&mut g, &mut wet);
        // Everything after the decision: the click's tail and the room noise the gate would hold open.
        let tail = at + 20 * MS..at + 250 * MS;
        let tail_db = -change_db(&dry[tail.clone()], &wet[tail]);
        let whole = at..at + 250 * MS;
        let whole_db = -change_db(&dry[whole.clone()], &wet[whole]);
        eprintln!("gate: click {seed}: tail (20–250 ms) down {tail_db:.1} dB, whole event down {whole_db:.1} dB");
        assert_eq!(g.clicks_rejected(), 1, "click {seed} not rejected");
        worst_tail = worst_tail.min(tail_db);
    }
    assert!(worst_tail > 20.0, "click tail only {worst_tail:.1} dB down");
}

#[test]
fn gate_reopens_for_a_word_right_after_a_click() {
    for gap_ms in [25usize, 40, 80] {
        let mut ev = click(gap_ms * MS, 0.3, 4);
        let mut v = vowel(300 * MS, 140.0, 0.1, 2);
        fade_in(&mut v, 3.0);
        let word_at = ev.len();
        ev.extend(&v);
        let (dry, at) = with_room(&ev, 100 * MS, 21);
        let mut wet = dry.clone();
        let mut g = gate(gate_params());
        run(&mut g, &mut wet);
        let w = at + word_at;
        let kept = kept_ratio(&dry[w..w + 10 * MS], &wet[w..w + 10 * MS]);
        eprintln!("gate: word {gap_ms} ms after a click: first 10 ms kept {:.1}%", kept * 100.0);
        assert!(kept >= 0.95, "word after a click kept only {:.1}%", kept * 100.0);
    }
}

#[test]
fn gate_ignores_desk_thumps() {
    for (peak, onset) in [(0.1f32, 10.0f32), (0.3, 10.0), (0.1, 0.0), (0.3, 0.0)] {
        let t = thump(150 * MS, peak, onset, 5);
        let (dry, at) = with_room(&t, 200 * MS, 6);
        let mut wet = dry.clone();
        let mut g = gate(gate_params());
        run(&mut g, &mut wet);
        let ev = at..at + 150 * MS;
        let down = -change_db(&dry[ev.clone()], &wet[ev]);
        let tail = at + 25 * MS..at + 150 * MS;
        let tail_down = -change_db(&dry[tail.clone()], &wet[tail]);
        eprintln!(
            "gate: desk thump {:.1} dBFS peak, onset {onset} ms: whole {down:.1} dB down, after 25 ms {tail_down:.1} dB down, clicks {}",
            db(peak),
            g.clicks_rejected()
        );
        if onset > 0.0 {
            // Its energy is under 250 Hz: the gate never opens.
            assert!(down > 30.0, "soft thump only {down:.1} dB down");
        } else {
            // The knock's corner is broadband and opens the gate; it is closed as a click.
            assert!(tail_down > 20.0, "hard thump tail only {tail_down:.1} dB down");
        }
    }
}

/// The opening is a raised cosine: no corner in the gain, so no click on a hard onset.
#[test]
fn gate_opens_without_a_click() {
    // A tone swelling from -70 to -20 dBFS over 100 ms crosses the -45 dB threshold mid-way.
    let n = 200 * MS;
    let mut x = sine(300.0, 1.0, n);
    for (i, v) in x.iter_mut().enumerate() {
        let t = (i as f32 / (100 * MS) as f32).min(1.0);
        *v *= db_to_amp(-70.0 + 50.0 * t);
    }
    let dry = x.clone();
    let mut g = gate(gate_params());
    run(&mut g, &mut x);
    // Second difference over the tone's own envelope: a step in the gain would spike it to ~1,
    // a linear ramp's corners to ~0.02; the tone alone gives (2π·300/48000)² ≈ 0.0015.
    let curv = |y: &[f32]| {
        (40 * MS..80 * MS).fold(0.0f32, |m, i| {
            let env = db_to_amp(-70.0 + 50.0 * (i as f32 / (100 * MS) as f32));
            m.max((y[i + 1] - 2.0 * y[i] + y[i - 1]).abs() / env)
        })
    };
    let wet = curv(&x);
    let reference = curv(&dry);
    eprintln!("gate: curvature while opening {wet:.4} vs the tone alone {reference:.4}");
    assert!(wet < reference * 5.0, "opening has a corner: {wet} vs {reference}");
}

#[test]
fn gate_auto_threshold_sits_above_the_room_noise() {
    for noise_db in [-60.0f32, -45.0] {
        let amp = db_to_amp(noise_db) * 3f32.sqrt();
        let mut x = noise(3 * SEC, amp, 8);
        let word_at = x.len();
        let mut v = vowel(400 * MS, 150.0, db_to_amp(noise_db + 40.0), 3);
        fade_in(&mut v, 3.0);
        let mut tail = noise(400 * MS + 600 * MS, amp, 9);
        add(&mut tail, &v);
        x.extend(tail);
        let dry = x.clone();
        let mut g = gate(GateParams { auto_threshold: true, ..gate_params() });
        let mut manual = gate(GateParams { threshold_db: -50.0, ..GateParams::default() });
        let mut y = dry.clone();
        run(&mut manual, &mut y);
        let quiet = 2 * SEC..3 * SEC;
        let manual_down = -change_db(&dry[quiet.clone()], &y[quiet.clone()]);
        run(&mut g, &mut x);
        let down = -change_db(&dry[quiet.clone()], &x[quiet]);
        let kept = kept_ratio(&dry[word_at..word_at + 10 * MS], &x[word_at..word_at + 10 * MS]);
        let body = word_at + 10 * MS..word_at + 400 * MS;
        let body_db = change_db(&dry[body.clone()], &x[body]);
        eprintln!(
            "gate auto: noise {noise_db} dBFS RMS -> floor {:.1} dB, threshold {:.1} dB; noise down {down:.1} dB \
             (manual -50 dB: {manual_down:.1} dB); word onset kept {:.1}%, body {body_db:+.2} dB",
            g.noise_floor_db(),
            g.threshold_db(),
            kept * 100.0
        );
        assert!(down > 35.0, "auto threshold let the noise through ({down:.1} dB down)");
        assert!(kept >= 0.95 && body_db.abs() < 0.2, "word 40 dB over the noise was cut");
    }
}

// ---------------------------------------------------------------- de-esser

fn de_esser(p: DeEsserParams) -> DeEsser {
    let mut d = DeEsser::new(SR);
    d.set_params(&p);
    d.reset();
    d
}

/// Mean reduction (dB) over the second half of `x`, and the processed signal.
fn de_ess(p: DeEsserParams, x: &[f32]) -> (f32, Vec<f32>, DeEsser) {
    let mut d = de_esser(p);
    let mut y = x.to_vec();
    let (mut sum, mut n) = (0.0f32, 0);
    for (i, c) in y.chunks_mut(64).enumerate() {
        d.process(c);
        if i * 64 >= x.len() / 2 {
            sum += d.gain_reduction_db();
            n += 1;
        }
    }
    (sum / n.max(1) as f32, y, d)
}

fn ratio_params() -> DeEsserParams {
    DeEsserParams { detect: DeEssDetect::Ratio, ..DeEsserParams::default() }
}

#[test]
fn ratio_de_esser_treats_soft_and_loud_s_alike() {
    let soft = sibilant(SEC, 6500.0, 1.2, -30.0, 11);
    let loud = sibilant(SEC, 6500.0, 1.2, -10.0, 11);
    // Range 24 dB so neither result sits on the range limit.
    let ratio = DeEsserParams { range_db: 24.0, ..ratio_params() };
    let (rs, _, _) = de_ess(ratio, &soft);
    let (rl, _, _) = de_ess(ratio, &loud);
    let level = DeEsserParams { threshold_db: -30.0, range_db: 24.0, ..DeEsserParams::default() };
    let (ls, _, _) = de_ess(level, &soft);
    let (ll, _, _) = de_ess(level, &loud);
    eprintln!("de-esser \"s\" at -30 / -10 dBFS RMS: ratio mode {rs:.1} / {rl:.1} dB, level mode {ls:.1} / {ll:.1} dB");
    assert!((rs - rl).abs() < 1.0, "ratio mode differs: {rs} vs {rl}");
    assert!(rs > 5.0, "soft s only reduced {rs} dB");
}

#[test]
fn ratio_de_esser_leaves_loud_vowels_alone() {
    for (peak, f0) in [(0.9f32, 110.0), (0.9, 150.0), (0.9, 180.0), (0.9, 220.0), (0.05, 150.0)] {
        let mut v = vowel(SEC, f0, peak, f0 as u32);
        if f0 > 200.0 && peak > 0.5 {
            // Brighter than real speech: a 1/k source with no formants, harmonics to 8.8 kHz.
            v = harmonic(SEC, f0, 40, peak);
        }
        fade_in(&mut v, 5.0);
        let mut d = de_esser(ratio_params());
        let mut y = v.clone();
        let mut worst = 0.0f32;
        for c in y.chunks_mut(64) {
            d.process(c);
            worst = worst.max(d.gain_reduction_db());
        }
        eprintln!("de-esser ratio mode: vowel f0 {f0} Hz at {:.1} dBFS peak, worst reduction {worst:.2} dB", db(peak));
        assert!(worst < 1.0, "vowel de-essed by {worst} dB");
    }
}

#[test]
fn bell_de_esser_keeps_the_tonal_balance_outside_its_band() {
    let s = sibilant(SEC, 6500.0, 1.2, -20.0, 12);
    let probes = [500.0, 1000.0, 2000.0, 13000.0];
    let mut x = s.clone();
    for f in probes {
        add(&mut x, &sine(f, 0.003, SEC));
    }
    for shape in [DeEssShape::Bell, DeEssShape::Shelf] {
        let p = DeEsserParams { shape, ..ratio_params() };
        let (gr, y, _) = de_ess(p, &x);
        let half = SEC / 2..SEC;
        let band = tone_amplitude(&y[half.clone()], 6500.0) / tone_amplitude(&x[half.clone()], 6500.0);
        let mut line = format!("de-esser {shape:?}: reduction {gr:.1} dB, 6.5 kHz {:+.1} dB;", db(band));
        let mut outside = Vec::new();
        for f in probes {
            let d = db(tone_amplitude(&y[half.clone()], f) / tone_amplitude(&x[half.clone()], f));
            line += &format!(" {f} Hz {d:+.2} dB");
            outside.push(d);
        }
        eprintln!("{line}");
        if shape == DeEssShape::Bell {
            assert!(gr > 5.0, "bell barely worked: {gr} dB");
            // The bell's own skirt: 500 Hz and 1 kHz untouched, 2 kHz (1.7 octaves away) under 1 dB.
            assert!(outside[..2].iter().all(|d| d.abs() < 0.3), "bell changed the voice band: {outside:?}");
            assert!(outside[2].abs() < 1.0, "bell reached 2 kHz: {outside:?}");
        }
    }
}

#[test]
fn de_esser_finds_the_sibilance_frequency() {
    for (centre, start) in [(8500.0f32, 5000.0f32), (4500.0, 8000.0), (6000.0, 9500.0)] {
        let mut x = Vec::new();
        // Speech-like: vowel, "s", vowel, "s" … so tracking only runs on the sibilants.
        for k in 0..6 {
            x.extend(vowel(200 * MS, 150.0, 0.3, k));
            x.extend(sibilant(150 * MS, centre, 3.0, -22.0, 30 + k));
        }
        let p = DeEsserParams { freq_hz: start, auto_freq: true, ..ratio_params() };
        let (_, _, d) = de_ess(p, &x);
        let err = (d.freq_hz() / centre).log2();
        eprintln!("de-esser auto: \"s\" at {centre} Hz, started at {start} Hz, settled at {:.0} Hz ({err:+.2} oct)", d.freq_hz());
        assert!(err.abs() < 0.25, "tracked {} Hz for an s at {centre}", d.freq_hz());
    }
    // A vowel alone never moves it.
    let p = DeEsserParams { freq_hz: 6500.0, auto_freq: true, ..ratio_params() };
    let (_, _, d) = de_ess(p, &vowel(SEC, 150.0, 0.9, 5));
    assert!((d.freq_hz() - 6500.0).abs() < 50.0, "vowel moved the frequency to {}", d.freq_hz());
}

#[test]
fn new_de_esser_parameters_survive_garbage() {
    let mut d = DeEsser::new(SR);
    let p = DeEsserParams { ratio_db: f32::NAN, auto_freq: true, detect: DeEssDetect::Ratio, freq_hz: f32::INFINITY, ..DeEsserParams::default() };
    d.set_params(&p);
    let mut x = noise(SEC / 2, 1.0, 3);
    x[100] = f32::NAN;
    run(&mut d, &mut x);
    let mut y = sibilant(SEC / 2, 7000.0, 2.0, -20.0, 4);
    run(&mut d, &mut y);
    assert!(y.iter().all(|v| v.is_finite()) && d.params().ratio_db.is_finite() && d.freq_hz().is_finite());

    let mut g = Gate::new(SR);
    g.set_params(&GateParams { auto_threshold: true, auto_margin_db: f32::NAN, ..GateParams::default() });
    let mut z = noise(SEC / 2, 1.0, 5);
    z[10] = f32::INFINITY;
    run(&mut g, &mut z);
    let mut z = sine(300.0, 0.3, SEC / 2);
    run(&mut g, &mut z);
    assert!(z.iter().all(|v| v.is_finite()) && g.params().auto_margin_db.is_finite());
}

// ---------------------------------------------------------------- leveler

fn k_level_db(x: &[f32]) -> f32 {
    let (a, b) = k_weighting(SR);
    let (mut f1, mut f2) = (Biquad::new(a), Biquad::new(b));
    let y: Vec<f32> = x.iter().map(|v| f2.tick(f1.tick(*v))).collect();
    let skip = (y.len() / 10).min(SEC / 10);
    db(rms(&y[skip..]))
}

fn leveler(target: f32) -> Leveler {
    let mut l = Leveler::new(SR);
    l.set_params(&LevelerParams { target_db: target, range_db: 18.0, speed: 1.0, floor_db: -50.0 });
    l.reset();
    l
}

#[test]
fn k_weighting_matches_the_standard_at_48k() {
    // BS.1770-4 table 1/2 coefficients at 48 kHz.
    let (a, b) = k_weighting(SR);
    assert!((a.b0 - 1.535_124_9).abs() < 1e-5 && (a.a1 + 1.690_659_3).abs() < 1e-5 && (a.a2 - 0.732_480_8).abs() < 1e-5);
    assert!((b.a1 + 1.990_047_5).abs() < 1e-5 && (b.a2 - 0.990_072_3).abs() < 1e-5);
}

#[test]
fn leveler_k_weighted_level_reaches_the_target() {
    for (f0, harmonics, rms_db) in [(150.0, 1u32, -35.0f32), (220.0, 2, -12.0), (120.0, 3, -28.0)] {
        let mut x = vowel(6 * SEC, f0, 1.0, harmonics);
        let k = db_to_amp(rms_db) / rms(&x);
        x.iter_mut().for_each(|v| *v *= k);
        let mut l = leveler(-20.0);
        run(&mut l, &mut x);
        let out = k_level_db(&x[5 * SEC..]);
        eprintln!("leveler: voice f0 {f0} Hz at {rms_db} dBFS RMS -> K-weighted {out:.2} dB (target -20), gain {:+.1} dB", l.gain_db());
        assert!((out + 20.0).abs() < 1.0, "K-weighted level {out}");
    }
}

#[test]
fn leveler_gain_does_not_rise_in_noisy_pauses() {
    for noise_db in [-45.0f32, -35.0] {
        let mut l = leveler(-20.0);
        let mut v = vowel(4 * SEC, 150.0, 1.0, 6);
        let k = db_to_amp(-30.0) / rms(&v);
        v.iter_mut().for_each(|s| *s *= k);
        run(&mut l, &mut v);
        let before = l.gain_db();
        // Fan / room noise above the floor, no voice, for 3 s.
        let mut pause = noise(3 * SEC, db_to_amp(noise_db) * 3f32.sqrt(), 21);
        let mut worst = before;
        for c in pause.chunks_mut(128) {
            l.process(c);
            worst = worst.max(l.gain_db());
        }
        eprintln!(
            "leveler: {noise_db} dBFS noise pause after speech: gain {before:+.2} -> {:+.2} dB (max {worst:+.2}), frozen {}",
            l.gain_db(),
            l.is_frozen()
        );
        assert!(worst - before < 0.5, "gain rose {:.2} dB in a pause", worst - before);
        assert!(l.is_frozen());
    }
}

#[test]
fn leveler_rides_speech_with_gaps() {
    // Syllables of 250 ms with 150 ms noise gaps: the gain settles on the syllables only.
    let mut x = Vec::new();
    for k in 0..20 {
        let mut s = vowel(250 * MS, 140.0 + 5.0 * (k % 4) as f64, 1.0, k as u32);
        let g = db_to_amp(-32.0) / rms(&s);
        s.iter_mut().for_each(|v| *v *= g);
        fade_in(&mut s, 10.0);
        x.extend(s);
        x.extend(noise(150 * MS, db_to_amp(-46.0) * 3f32.sqrt(), 40 + k));
    }
    let mut l = leveler(-20.0);
    run(&mut l, &mut x);
    let mut last = Vec::new();
    for k in 15..20 {
        let at = k * 400 * MS + 30 * MS;
        last.extend_from_slice(&x[at..at + 200 * MS]);
    }
    let out = k_level_db(&last);
    eprintln!("leveler: syllables at -32 dBFS with -46 dBFS noise gaps -> syllables at {out:.2} dB K-weighted, gain {:+.1} dB", l.gain_db());
    assert!((out + 20.0).abs() < 1.5, "syllables end at {out}");
}

// ---------------------------------------------------------------- breath

fn breath(sens: f32) -> Breath {
    let mut b = Breath::new(SR);
    b.set_params(&BreathParams { amount_db: 12.0, sensitivity: sens });
    b.reset();
    b
}

/// Breath stand-in: noise with an airy tilt (high-passed at 1 kHz plus some low body).
fn breath_noise(n: usize, rms_db: f32, seed: u32) -> Vec<f32> {
    let w = noise(n, 1.0, seed);
    let mut y = filtered(&w, SvfCoefs::highpass(SR, 1000.0, 0.7), 1);
    let body = filtered(&w, SvfCoefs::bandpass(SR, 500.0, 0.7), 1);
    for (a, b) in y.iter_mut().zip(&body) {
        *a += 0.3 * b;
    }
    let k = db_to_amp(rms_db) / rms(&y);
    y.iter_mut().for_each(|v| *v *= k);
    fade_in(&mut y, 40.0);
    y
}

#[test]
fn breath_between_phrases_is_turned_down() {
    for (gap_ms, len_ms) in [(200usize, 400usize), (80, 350), (300, 250)] {
        let floor = |n: usize, seed: u32| noise(n, 1e-4, seed);
        let mut x = vowel(600 * MS, 150.0, 0.3, 7);
        x.extend(floor(gap_ms * MS, 1));
        let at = x.len();
        x.extend(breath_noise(len_ms * MS, -42.0, 2));
        let end = x.len();
        x.extend(floor(150 * MS, 3));
        let word = x.len();
        x.extend(vowel(500 * MS, 150.0, 0.3, 8));
        let dry = x.clone();
        let mut b = breath(0.5);
        run(&mut b, &mut x);
        let whole = -change_db(&dry[at..end], &x[at..end]);
        let late = -change_db(&dry[at + 200 * MS..end], &x[at + 200 * MS..end]);
        let w = change_db(&dry[word + 20 * MS..], &x[word + 20 * MS..]);
        eprintln!(
            "breath: {len_ms} ms breath {gap_ms} ms after a phrase: whole {whole:.1} dB down, after 200 ms {late:.1} dB down; next word {w:+.2} dB"
        );
        if len_ms >= 350 {
            assert!(late > 8.0, "breath only {late:.1} dB down");
        }
        assert!(w.abs() < 0.3, "next word changed by {w} dB");
    }
}

#[test]
fn breath_leaves_consonants_inside_words() {
    for (len_ms, rel_db, sens) in [(120usize, -24.0f32, 0.5f32), (160, -24.0, 0.5), (160, -30.0, 1.0), (200, -24.0, 0.5)] {
        let v = vowel(300 * MS, 150.0, 0.3, 9);
        let vr = db(rms(&v));
        let mut x = v.clone();
        let at = x.len();
        // "f"/"h"-like: airy noise well under the vowel, right after it.
        let mut c = breath_noise(len_ms * MS, vr + rel_db, 7);
        c.iter_mut().take(5 * MS).enumerate().for_each(|(i, v)| *v *= i as f32 / (5 * MS) as f32);
        x.extend(c);
        let end = x.len();
        x.extend(v.iter());
        let dry = x.clone();
        let mut b = breath(sens);
        run(&mut b, &mut x);
        let change = change_db(&dry[at..end], &x[at..end]);
        eprintln!("breath: {len_ms} ms consonant {rel_db} dB under the vowel, sensitivity {sens}: changed {change:+.2} dB");
        if len_ms <= 160 {
            assert!(change.abs() < 0.5, "consonant inside a word changed by {change} dB");
        }
    }
}


// ---------------------------------------------------------------- cost

/// Prints the processing cost per sample of each module (release build, one core).
#[test]
fn print_cost_per_sample() {
    let mut x = Vec::new();
    for k in 0..10 {
        x.extend(vowel(300 * MS, 150.0, 0.2, k));
        x.extend(sibilant(100 * MS, 6500.0, 1.5, -25.0, k));
        x.extend(noise(200 * MS, 0.003, k));
    }
    fn time<M: Module>(name: &str, mut m: M, x: &[f32]) {
        let mut y = x.to_vec();
        let start = std::time::Instant::now();
        for _ in 0..3 {
            y.copy_from_slice(x);
            for c in y.chunks_mut(128) {
                m.process(c);
            }
        }
        let ns = start.elapsed().as_nanos() as f64 / (3 * x.len()) as f64;
        eprintln!("cost: {name}: {ns:.1} ns/sample ({:.2}% of one core at 48 kHz)", ns * 48_000.0 / 1e7);
    }
    let mut g = Gate::new(SR);
    g.set_params(&GateParams { auto_threshold: true, ..GateParams::default() });
    time("gate (auto)", g, &x);
    time("de-esser level", DeEsser::new(SR), &x);
    let mut d = DeEsser::new(SR);
    d.set_params(&DeEsserParams { detect: DeEssDetect::Ratio, auto_freq: true, ..DeEsserParams::default() });
    time("de-esser ratio+auto", d, &x);
    time("leveler", Leveler::new(SR), &x);
    time("breath", Breath::new(SR), &x);
    time("compressor (reference)", Compressor::new(SR), &x);
}
