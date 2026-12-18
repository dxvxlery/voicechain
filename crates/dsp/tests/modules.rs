use std::f64::consts::PI;

use voicechain_dsp::util::db_to_lin;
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

/// A voiced vowel stand-in: 150 Hz with ten falling harmonics.
fn voice(n: usize, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (1..=10).map(|k| (2.0 * PI * 150.0 * k as f64 * t).sin() / k as f64).sum::<f64>() as f32 * amp
        })
        .collect()
}

fn add(a: &mut [f32], b: &[f32]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += *y;
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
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

fn all_res_bands_on() -> ResonanceParams {
    let mut p = ResonanceParams::default();
    for b in p.bands.iter_mut() {
        b.enabled = true;
    }
    p
}

// ---------- shared properties ----------

#[test]
fn new_modules_add_no_latency_and_stay_finite() {
    for sr in [44_100.0f32, 48_000.0, 96_000.0] {
        let n = sr as usize / 2;
        let signals: Vec<Vec<f32>> = vec![
            vec![0.0; n],
            vec![1e-30; n],
            noise(n, 1.0, 3),
            (0..n).map(|i| if (i / 40) % 2 == 0 { 1.0 } else { -1.0 }).collect(),
            (0..n).map(|i| if i % 991 == 0 { 1.0 } else { 0.0 }).collect(),
        ];
        let mut breath = Breath::new(sr);
        breath.set_params(&BreathParams { amount_db: 20.0, sensitivity: 1.0 });
        let mut lev = Leveler::new(sr);
        lev.set_params(&LevelerParams { target_db: -10.0, range_db: 18.0, speed: 1.0, floor_db: -70.0 });
        let mut res = Resonance::new(sr);
        let mut rp = all_res_bands_on();
        rp.depth_db = 18.0;
        rp.speed = 1.0;
        res.set_params(&rp);
        let mut exc = Exciter::new(sr);
        exc.set_params(&ExciterParams { freq_hz: 12_000.0, drive: 1.0, mix: 1.0, mode: ExciterMode::Tube });
        assert_eq!(breath.latency_samples(), 0);
        assert_eq!(lev.latency_samples(), 0);
        assert_eq!(res.latency_samples(), 0);
        assert_eq!(exc.latency_samples(), 0);
        for (k, s) in signals.iter().enumerate() {
            let mut a = s.clone();
            run(&mut breath, &mut a);
            run(&mut lev, &mut a);
            run(&mut res, &mut a);
            run(&mut exc, &mut a);
            assert!(a.iter().all(|v| v.is_finite()), "sr {sr} signal {k}");
            assert!(a.iter().all(|v| v.abs() < 64.0), "sr {sr} signal {k} blew up");
            for g in [breath.gain_reduction_db(), lev.gain_reduction_db(), res.gain_reduction_db()] {
                assert!(g.is_finite(), "sr {sr} signal {k}: meter {g}");
            }
        }
    }
}

#[test]
fn hostile_parameters_are_clamped() {
    let mut b = Breath::new(SR);
    b.set_params(&BreathParams { amount_db: f32::NAN, sensitivity: f32::INFINITY });
    let p = b.params();
    assert!(p.amount_db.is_finite() && (0.0..=1.0).contains(&p.sensitivity));

    let mut l = Leveler::new(SR);
    l.set_params(&LevelerParams { target_db: f32::NAN, range_db: 1e9, speed: -5.0, floor_db: f32::NEG_INFINITY });
    let p = l.params();
    assert!(p.target_db.is_finite() && p.range_db <= 24.0 && p.speed == 0.0 && p.floor_db.is_finite());

    let mut r = Resonance::new(SR);
    let mut rp = all_res_bands_on();
    rp.bands[0].freq_hz = f32::NAN;
    rp.bands[1].freq_hz = 1e9;
    rp.bands[2].q = 0.0;
    rp.depth_db = 1e9;
    r.set_params(&rp);
    let p = r.params();
    assert!(p.bands.iter().all(|b| b.freq_hz.is_finite() && b.q >= 1.0 && b.q <= 20.0));
    assert!(p.depth_db <= 24.0);

    let mut e = Exciter::new(SR);
    e.set_params(&ExciterParams { freq_hz: 1.0, drive: f32::NAN, mix: 7.0, mode: ExciterMode::Tape });
    let p = e.params();
    assert!(p.freq_hz >= 1500.0 && p.drive.is_finite() && p.mix <= 1.0);
}

// ---------- breath ----------

#[test]
fn breath_turns_down_quiet_noise_between_words_but_not_words() {
    let floor = |n: usize, seed: u32| noise(n, 1e-4, seed);
    let mut x = Vec::new();
    x.extend(voice(500 * MS, 0.3));
    x.extend(floor(300 * MS, 1));
    let breath_at = x.len();
    x.extend(noise(400 * MS, 0.01, 2));
    let breath_end = x.len();
    x.extend(floor(200 * MS, 3));
    let word_at = x.len();
    x.extend(voice(500 * MS, 0.3));
    let dry = x.clone();

    let mut b = Breath::new(SR);
    b.set_params(&BreathParams { amount_db: 10.0, sensitivity: 0.5 });
    b.reset();
    run(&mut b, &mut x);

    let late = breath_at + 200 * MS..breath_end;
    let cut = change_db(&dry[late.clone()], &x[late]);
    assert!(cut < -7.0, "breath only {cut:.1} dB quieter");

    let first = 50 * MS..500 * MS;
    let w1 = change_db(&dry[first.clone()], &x[first]);
    let second = word_at + 30 * MS..x.len();
    let w2 = change_db(&dry[second.clone()], &x[second]);
    assert!(w1.abs() < 0.3 && w2.abs() < 0.3, "words changed by {w1:.2} / {w2:.2} dB");
}

#[test]
fn breath_leaves_loud_hiss_alone() {
    // A loud «с» right after a vowel is speech, not a breath.
    let mut x = voice(400 * MS, 0.3);
    let at = x.len();
    x.extend(noise(300 * MS, 0.2, 9));
    let dry = x.clone();
    let mut b = Breath::new(SR);
    b.set_params(&BreathParams { amount_db: 20.0, sensitivity: 1.0 });
    b.reset();
    run(&mut b, &mut x);
    let r = at + 30 * MS..x.len();
    let c = change_db(&dry[r.clone()], &x[r]);
    assert!(c.abs() < 0.3, "loud hiss changed by {c:.2} dB");
    assert!(!b.is_breath());
}

#[test]
fn breath_amount_zero_changes_nothing() {
    let mut x = voice(300 * MS, 0.3);
    x.extend(noise(300 * MS, 1e-4, 4));
    x.extend(noise(500 * MS, 0.01, 5));
    let dry = x.clone();
    let mut b = Breath::new(SR);
    b.set_params(&BreathParams { amount_db: 0.0, sensitivity: 1.0 });
    b.reset();
    run(&mut b, &mut x);
    let worst = x.iter().zip(&dry).fold(0.0f32, |m, (a, d)| m.max((a - d).abs()));
    assert!(worst < 1e-6, "differs by {worst}");
}

// ---------- leveler ----------

fn settle(l: &mut Leveler, amp: f32, secs: usize) -> f32 {
    let mut x = sine(300.0, amp, secs * SEC);
    run(l, &mut x);
    db(rms(&x[(secs - 1) * SEC..]))
}

fn leveler(target: f32, range: f32) -> Leveler {
    let mut l = Leveler::new(SR);
    l.set_params(&LevelerParams { target_db: target, range_db: range, speed: 1.0, floor_db: -50.0 });
    l.reset();
    l
}

#[test]
fn leveler_brings_quiet_and_loud_voice_to_the_target() {
    let mut l = leveler(-20.0, 18.0);
    let out = settle(&mut l, 0.02, 4);
    assert!((out + 20.0).abs() < 1.0, "quiet voice ends at {out:.1} dB, gain {:.1}", l.gain_db());
    assert!(l.gain_db() > 15.0 && l.gain_reduction_db() < -15.0);

    let mut l = leveler(-20.0, 18.0);
    let out = settle(&mut l, 0.5, 4);
    assert!((out + 20.0).abs() < 1.0, "loud voice ends at {out:.1} dB, gain {:.1}", l.gain_db());
    assert!(l.gain_db() < -8.0);
}

#[test]
fn leveler_never_goes_past_its_range() {
    let mut l = leveler(-20.0, 9.0);
    settle(&mut l, 0.008, 4);
    assert!((l.gain_db() - 9.0).abs() < 0.3, "gain {:.2} dB with range 9", l.gain_db());

    let mut l = leveler(-20.0, 0.0);
    let mut x = sine(300.0, 0.01, 2 * SEC);
    let dry = x.clone();
    run(&mut l, &mut x);
    assert_eq!(x, dry);
}

#[test]
fn leveler_freezes_in_pauses() {
    let mut l = leveler(-20.0, 18.0);
    settle(&mut l, 0.02, 4);
    let before = l.gain_db();
    let mut pause = noise(2 * SEC, 1e-5, 11);
    run(&mut l, &mut pause);
    assert!(l.is_frozen());
    assert!((l.gain_db() - before).abs() < 0.5, "gain moved {before:.2} -> {:.2} in a pause", l.gain_db());
}

#[test]
fn leveler_catches_a_sudden_loud_word() {
    let mut l = leveler(-20.0, 18.0);
    settle(&mut l, 0.02, 4);
    let mut x = sine(300.0, 0.5, SEC / 2);
    run(&mut l, &mut x);
    // A plain 300 ms rider would still be near +17 dB here; the catch pulls it down within ~0.1 s.
    let tail = db(rms(&x[200 * MS..]));
    assert!(tail < -6.0, "loud word after a boost still at {tail:.1} dB");
}

// ---------- resonance ----------

#[test]
fn resonance_cuts_a_ringing_tone_in_its_band_only() {
    let mut r = Resonance::new(SR);
    let mut p = ResonanceParams::default();
    p.depth_db = 12.0;
    p.bands[0] = ResBand { enabled: true, freq_hz: 1000.0, q: 6.0 };
    r.set_params(&p);
    r.reset();
    let n = 2 * SEC;
    let mut x = sine(1000.0, 0.3, n);
    add(&mut x, &sine(4000.0, 0.1, n));
    add(&mut x, &noise(n, 0.02, 21));
    run(&mut r, &mut x);
    let tail = &x[3 * SEC / 2..];
    let ring = db(tone_amplitude(tail, 1000.0) / 0.3);
    let other = db(tone_amplitude(tail, 4000.0) / 0.1);
    assert!(ring < -9.0, "ringing tone cut by only {ring:.1} dB");
    assert!(other.abs() < 0.5, "tone outside the band changed by {other:.2} dB");
    let gr = r.band_gain_reduction_db();
    assert!(gr[0] > 9.0 && gr[1..].iter().all(|g| *g == 0.0), "{gr:?}");
    assert!((r.gain_reduction_db() - gr[0]).abs() < 1e-6);
}

#[test]
fn resonance_leaves_flat_noise_mostly_alone() {
    let mut r = Resonance::new(SR);
    r.set_params(&all_res_bands_on());
    r.reset();
    let mut x = noise(3 * SEC, 0.3, 23);
    let dry = x.clone();
    let mut sum = [0.0f32; RES_BANDS];
    let mut blocks = 0;
    for (i, c) in x.chunks_mut(128).enumerate() {
        r.process(c);
        if i * 128 >= SEC {
            for (s, g) in sum.iter_mut().zip(r.band_gain_reduction_db()) {
                *s += g;
            }
            blocks += 1;
        }
    }
    for (k, s) in sum.iter().enumerate() {
        let mean = s / blocks as f32;
        assert!(mean < 1.5, "band {k} cuts flat noise by {mean:.2} dB on average");
    }
    let c = change_db(&dry[SEC..], &x[SEC..]);
    assert!(c.abs() < 1.0, "flat noise changed by {c:.2} dB");
}

#[test]
fn resonance_with_every_band_off_is_bit_exact() {
    let mut r = Resonance::new(SR);
    r.set_params(&ResonanceParams::default());
    r.reset();
    let mut x = noise(SEC, 0.3, 25);
    add(&mut x, &sine(800.0, 0.3, SEC));
    let dry = x.clone();
    run(&mut r, &mut x);
    assert_eq!(x, dry);
    assert_eq!(r.gain_reduction_db(), 0.0);
}

#[test]
fn resonance_band_switched_off_releases_smoothly() {
    let mut r = Resonance::new(SR);
    let mut p = ResonanceParams::default();
    p.depth_db = 18.0;
    p.speed = 1.0;
    p.bands[2] = ResBand { enabled: true, freq_hz: 800.0, q: 8.0 };
    r.set_params(&p);
    r.reset();
    let mut x = sine(800.0, 0.3, 2 * SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        if i == SEC / 128 {
            p.bands[2].enabled = false;
            r.set_params(&p);
        }
        r.process(c);
    }
    let step = x[SEC - 128..].windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let sine_step = (2.0 * PI * 800.0 / SR as f64) as f32 * 0.3;
    assert!(step < sine_step * 1.5, "click {step} vs {sine_step}");
    assert_eq!(r.gain_reduction_db(), 0.0);
    let tail = db(tone_amplitude(&x[3 * SEC / 2..], 800.0) / 0.3);
    assert!(tail.abs() < 0.2, "band still cuts {tail:.2} dB after switching off");
}

// ---------- exciter ----------

fn exciter(freq: f32, drive: f32, mix: f32, mode: ExciterMode) -> Exciter {
    let mut e = Exciter::new(SR);
    e.set_params(&ExciterParams { freq_hz: freq, drive, mix, mode });
    e.reset();
    e
}

#[test]
fn exciter_at_zero_mix_keeps_every_level() {
    let mut e = exciter(4000.0, 1.0, 0.0, ExciterMode::Tube);
    let n = SEC;
    let mut x = sine(200.0, 0.2, n);
    add(&mut x, &sine(4000.0, 0.2, n));
    add(&mut x, &sine(10_000.0, 0.2, n));
    run(&mut e, &mut x);
    for f in [200.0, 4000.0, 10_000.0] {
        let g = db(tone_amplitude(&x[SEC / 2..], f) / 0.2);
        assert!(g.abs() < 0.05, "{f} Hz changed by {g:.3} dB at zero mix");
    }
}

#[test]
fn exciter_touches_only_the_top() {
    let mut e = exciter(4000.0, 0.5, 0.5, ExciterMode::Tube);
    let n = SEC;
    let mut x = sine(200.0, 0.3, n);
    add(&mut x, &sine(6000.0, 0.1, n));
    run(&mut e, &mut x);
    let tail = &x[SEC / 2..];
    let low = db(tone_amplitude(tail, 200.0) / 0.3);
    let high = db(tone_amplitude(tail, 6000.0) / 0.1);
    assert!(low.abs() < 0.1, "200 Hz changed by {low:.2} dB");
    assert!(high > 1.5, "6 kHz raised by only {high:.2} dB");
    let h2 = tone_amplitude(tail, 12_000.0);
    assert!(h2 > 1e-3, "tube made no second harmonic ({h2})");
}

#[test]
fn exciter_modes_differ_in_harmonics() {
    let run_mode = |mode| {
        let mut e = exciter(4000.0, 0.6, 1.0, mode);
        let mut x = sine(5000.0, 0.1, SEC);
        run(&mut e, &mut x);
        let t = &x[SEC / 2..];
        (tone_amplitude(t, 10_000.0), tone_amplitude(t, 15_000.0))
    };
    let (tube2, tube3) = run_mode(ExciterMode::Tube);
    let (tape2, tape3) = run_mode(ExciterMode::Tape);
    assert!(tube2 > tube3, "tube: 2nd {tube2} vs 3rd {tube3}");
    assert!(tape3 > tape2 * 5.0, "tape: 3rd {tape3} vs 2nd {tape2}");
    assert!(tape2 < tube2 * 0.1, "tape even {tape2} vs tube even {tube2}");
}

// ---------- in the chain ----------

#[test]
fn chain_stages_are_in_enum_order() {
    assert_eq!(STAGES, Stage::ALL.len());
    for (i, s) in Stage::ALL.iter().enumerate() {
        assert_eq!(*s as usize, i);
    }
    let p = ChainParams::default();
    for s in [Stage::Breath, Stage::Leveler, Stage::Resonance, Stage::Exciter, Stage::Multiband, Stage::Mic, Stage::Parallel, Stage::Clarity, Stage::Chest, Stage::DynEq, Stage::Match, Stage::MultiSat] {
        assert!(p.bypass[s as usize], "{s:?} should start bypassed");
    }
}

#[test]
fn new_modules_do_not_change_chain_latency() {
    let mut c = Chain::new(SR);
    let base = c.latency_samples();
    let mut p = ChainParams::default();
    p.bypass = [false; STAGES];
    p.resonance = all_res_bands_on();
    c.set_params(&p);
    assert_eq!(c.latency_samples(), base);
}

#[test]
fn chain_reports_resonance_per_band() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.bypass = [true; STAGES];
    p.bypass[Stage::Resonance as usize] = false;
    p.resonance.depth_db = 12.0;
    p.resonance.bands[3] = ResBand { enabled: true, freq_hz: 1500.0, q: 6.0 };
    c.set_params(&p);
    c.reset();
    let mut x = sine(1500.0, 0.3, SEC);
    for chunk in x.chunks_mut(128) {
        c.process(chunk);
    }
    let m = c.meters();
    assert!(m.res_gain_reduction_db[3].load() > 6.0);
    assert!((0..RES_BANDS).filter(|&i| i != 3).all(|i| m.res_gain_reduction_db[i].load() == 0.0));
    assert!(m.gain_reduction_db[Stage::Resonance as usize].load() > 6.0);
}

#[test]
fn chain_with_everything_on_stays_finite_and_under_the_ceiling() {
    for sr in [44_100.0f32, 48_000.0] {
        let mut c = Chain::new(sr);
        let mut p = ChainParams::default();
        p.bypass = [false; STAGES];
        p.input_gain_db = 12.0;
        p.breath = BreathParams { amount_db: 20.0, sensitivity: 1.0 };
        p.leveler = LevelerParams { target_db: -10.0, range_db: 18.0, speed: 1.0, floor_db: -70.0 };
        p.resonance = all_res_bands_on();
        p.resonance.depth_db = 18.0;
        p.exciter = ExciterParams { freq_hz: 3000.0, drive: 1.0, mix: 1.0, mode: ExciterMode::Tape };
        c.set_params(&p);
        c.reset();
        let n = sr as usize;
        let mut weird = noise(n, 0.5, 31);
        weird[100] = f32::NAN;
        weird[200] = f32::INFINITY;
        let mut signals = vec![vec![0.0; n], noise(n, 1.0, 29), voice(n, 0.5), weird];
        let ceiling = db_to_lin(-1.0);
        for (k, s) in signals.iter_mut().enumerate() {
            for chunk in s.chunks_mut(97) {
                c.process(chunk);
            }
            assert!(s.iter().all(|v| v.is_finite()), "sr {sr} signal {k}");
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak <= ceiling * 1.000_01, "sr {sr} signal {k}: peak {peak}");
        }
        let m = c.meters();
        assert!(m.gain_reduction_db.iter().all(|g| g.load().is_finite()));
        assert!(m.res_gain_reduction_db.iter().all(|g| g.load().is_finite()));
    }
}
