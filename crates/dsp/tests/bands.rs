use std::f64::consts::PI;

use voicechain_dsp::*;

const SR: f32 = 48_000.0;
const SEC: usize = 48_000;

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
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

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
}

/// Level change in dB of a steady tone after `m` has settled.
fn tone_gain<M: Module>(m: &mut M, freq: f64, amp: f32) -> f32 {
    let mut x = sine(freq, amp, SEC);
    run(m, &mut x);
    db(tone_amplitude(&x[SEC / 2..], freq) / amp)
}

// ---------- EQ: band on/off and solo ----------

#[test]
fn eq_disabled_band_is_transparent() {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[2] = EqBand { freq_hz: 1000.0, gain_db: 12.0, q: 1.0 };
    p.enabled[2] = false;
    eq.set_params(&p);
    eq.reset();
    let g = tone_gain(&mut eq, 1000.0, 0.25);
    assert!(g.abs() < 0.05, "disabled band still changes level by {g} dB");

    p.enabled[2] = true;
    eq.set_params(&p);
    let g = tone_gain(&mut eq, 1000.0, 0.25);
    assert!((g - 12.0).abs() < 0.3, "enabled band gives {g} dB");
}

#[test]
fn eq_band_toggle_does_not_click() {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[1] = EqBand { freq_hz: 300.0, gain_db: 12.0, q: 1.0 };
    eq.set_params(&p);
    eq.reset();
    let mut x = sine(300.0, 0.1, SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        if i == 100 || i == 250 {
            p.enabled[1] = i != 100;
            eq.set_params(&p);
        }
        eq.process(c);
    }
    let step = max_step(&x);
    assert!(step < 0.05, "step {step}");
}

#[test]
fn eq_solo_bell_passes_its_region_only() {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[2] = EqBand { freq_hz: 2000.0, gain_db: 0.0, q: 2.0 };
    p.solo = Some(2);
    eq.set_params(&p);
    eq.reset();
    let inside = tone_gain(&mut eq, 2000.0, 0.25);
    let below = tone_gain(&mut eq, 250.0, 0.25);
    let above = tone_gain(&mut eq, 12000.0, 0.25);
    eprintln!("eq solo: 2 kHz {inside:.2} dB, 250 Hz {below:.1} dB, 12 kHz {above:.1} dB");
    assert!(inside.abs() < 0.5, "solo centre {inside} dB");
    assert!(below < -15.0 && above < -15.0, "solo leaks: {below} / {above} dB");
}

#[test]
fn eq_solo_shelves_use_low_and_high_pass() {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[0].freq_hz = 200.0;
    p.solo = Some(0);
    eq.set_params(&p);
    eq.reset();
    let low = tone_gain(&mut eq, 60.0, 0.25);
    let high = tone_gain(&mut eq, 4000.0, 0.25);
    assert!(low.abs() < 1.0 && high < -25.0, "low shelf solo: {low} / {high} dB");

    p.solo = Some(3);
    p.bands[3].freq_hz = 6000.0;
    eq.set_params(&p);
    eq.reset();
    let low = tone_gain(&mut eq, 500.0, 0.25);
    let high = tone_gain(&mut eq, 15000.0, 0.25);
    assert!(high.abs() < 1.0 && low < -25.0, "high shelf solo: {low} / {high} dB");
}

#[test]
fn eq_solo_switching_is_smooth() {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[1] = EqBand { freq_hz: 400.0, gain_db: 0.0, q: 1.0 };
    eq.set_params(&p);
    eq.reset();
    let mut x = sine(400.0, 0.2, 2 * SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        match i {
            100 => p.solo = Some(1),
            200 => p.solo = Some(2),
            300 => p.solo = Some(0),
            400 => p.solo = None,
            _ => {}
        }
        eq.set_params(&p);
        eq.process(c);
    }
    let step = max_step(&x);
    assert!(step < 0.06, "step {step}");
    assert!(x.iter().all(|v| v.is_finite()));
}

#[test]
fn eq_without_solo_and_gain_stays_bit_exact() {
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.solo = Some(1);
    eq.set_params(&p);
    eq.reset();
    p.solo = None;
    eq.set_params(&p);
    let mut warm = sine(300.0, 0.3, SEC / 10);
    run(&mut eq, &mut warm);
    let x = sine(777.0, 0.3, SEC / 10);
    let mut y = x.clone();
    run(&mut eq, &mut y);
    assert_eq!(x, y);
}

// ---------- multiband compressor ----------

fn transparent(bands: usize) -> MultibandParams {
    let mut p = MultibandParams { bands, crossovers_hz: default_crossovers(bands), ..MultibandParams::default() };
    for b in p.band.iter_mut() {
        b.threshold_db = 0.0;
        b.ratio = 1.0;
    }
    p
}

fn multiband(p: &MultibandParams) -> Multiband {
    let mut m = Multiband::new(SR);
    m.set_params(p);
    m.reset();
    m
}

#[test]
fn multiband_sums_flat_without_compression() {
    for bands in MB_MIN_BANDS..=MB_MAX_BANDS {
        let p = transparent(bands);
        let mut worst = 0.0f32;
        for f in [40.0, 100.0, 150.0, 200.0, 350.0, 500.0, 1000.0, 2000.0, 3000.0, 5000.0, 6000.0, 8000.0, 12000.0, 18000.0] {
            let mut m = multiband(&p);
            let g = tone_gain(&mut m, f, 0.1);
            worst = worst.max(g.abs());
            assert!(g.abs() < 0.1, "{bands} bands: {f} Hz changed by {g} dB");
        }
        eprintln!("multiband {bands} bands: worst deviation {worst:.3} dB");
    }
}

#[test]
fn multiband_has_no_latency() {
    let mut m = multiband(&transparent(6));
    assert_eq!(m.latency_samples(), 0);
    let mut x = vec![0.0f32; 1024];
    x[0] = 0.5;
    m.process(&mut x);
    assert!(x[0].abs() > 1e-6, "response starts late");
    assert!(x.iter().all(|v| v.is_finite()));
}

#[test]
fn multiband_compresses_only_the_loud_band() {
    // Wide band 2 so its neighbours (LR4 bands add in phase) hold almost none of the test tone.
    let mut p = transparent(4);
    p.crossovers_hz = [100.0, 2000.0, 8000.0, 10000.0, 14000.0];
    p.band[1] = MbBand { enabled: true, threshold_db: -30.0, ratio: 4.0, attack_ms: 1.0, release_ms: 100.0, makeup_db: 0.0 };
    let mut m = multiband(&p);
    let squashed = tone_gain(&mut m, 450.0, 0.5);
    let expected = -(db(0.5) + 30.0) * 0.75;
    let gr = m.band_gain_reduction_db();
    eprintln!("multiband: 450 Hz {squashed:.2} dB (expected about {expected:.2}), gr {gr:?}");
    assert!(squashed < expected + 2.5 && squashed > expected - 2.5, "band 2: {squashed} dB");
    assert!(gr[1] > 10.0 && gr[0] < 0.5 && gr[2] < 0.5 && gr[3] < 0.5, "{gr:?}");
    assert!(m.gain_reduction_db() > 10.0);

    let mut m = multiband(&p);
    let other = tone_gain(&mut m, 5000.0, 0.5);
    assert!(other.abs() < 0.3, "untouched band changed by {other} dB");
}

#[test]
fn multiband_disabled_band_passes_through() {
    let mut p = transparent(4);
    p.band[2] = MbBand { enabled: false, threshold_db: -40.0, ratio: 10.0, makeup_db: 6.0, ..MbBand::default() };
    let mut m = multiband(&p);
    let g = tone_gain(&mut m, 2500.0, 0.5);
    assert!(g.abs() < 0.3, "disabled band changed by {g} dB");
    assert_eq!(m.band_gain_reduction_db()[2], 0.0);
}

#[test]
fn multiband_makeup_and_mix() {
    let mut p = transparent(5);
    for b in p.band.iter_mut() {
        b.makeup_db = 6.0;
    }
    let mut m = multiband(&p);
    let g = tone_gain(&mut m, 1000.0, 0.1);
    assert!((g - 6.0).abs() < 0.3, "makeup {g} dB");

    p.mix = 0.0;
    let mut m = multiband(&p);
    let g = tone_gain(&mut m, 1000.0, 0.1);
    assert!(g.abs() < 0.1, "mix 0 still changes level by {g} dB");

    p.mix = 1.0;
    p.output_db = -6.0;
    let mut m = multiband(&p);
    let g = tone_gain(&mut m, 1000.0, 0.1);
    assert!(g.abs() < 0.3, "makeup +6 and output -6 give {g} dB");
}

#[test]
fn multiband_solo_isolates_one_band() {
    let mut p = transparent(4);
    p.crossovers_hz = [200.0, 1000.0, 5000.0, 10000.0, 14000.0];
    p.solo = Some(2);
    let mut m = multiband(&p);
    let inside = tone_gain(&mut m, 2200.0, 0.3);
    let mut m = multiband(&p);
    let outside = tone_gain(&mut m, 100.0, 0.3);
    eprintln!("multiband solo: inside {inside:.2} dB, outside {outside:.1} dB");
    assert!(inside.abs() < 1.0, "solo band {inside} dB");
    assert!(outside < -30.0, "other band leaks {outside} dB");
}

#[test]
fn multiband_solo_and_band_count_changes_are_smooth() {
    let mut p = transparent(4);
    let mut m = multiband(&p);
    let mut x = sine(700.0, 0.2, 2 * SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        match i {
            60 => p.solo = Some(1),
            120 => p.solo = Some(2),
            180 => p.solo = None,
            240 => {
                p.bands = 6;
                p.crossovers_hz = default_crossovers(6);
            }
            320 => p.crossovers_hz[2] = 2500.0,
            400 => {
                p.bands = 5;
                p.crossovers_hz = default_crossovers(5);
            }
            _ => {}
        }
        m.set_params(&p);
        m.process(c);
    }
    let step = max_step(&x);
    assert!(step < 0.08, "step {step}");
    assert!(x.iter().all(|v| v.is_finite()));
    assert_eq!(m.active_bands(), 5);
}

#[test]
fn multiband_survives_hostile_input() {
    let mut p = MultibandParams::default();
    p.bands = 6;
    p.crossovers_hz = [5.0, f32::NAN, 1e9, 3.0, 40000.0];
    for b in p.band.iter_mut() {
        b.threshold_db = -60.0;
        b.ratio = 20.0;
        b.makeup_db = 24.0;
        b.attack_ms = 0.0;
    }
    let mut m = multiband(&p);
    let mut x: Vec<f32> = (0..SEC).map(|i| if (i / 40) % 2 == 0 { 1.0 } else { -1.0 }).collect();
    x[10] = 0.0;
    run(&mut m, &mut x);
    assert!(x.iter().all(|v| v.is_finite()));
    let xo = m.params().crossovers_hz;
    for k in 0..5 {
        assert!(xo[k].is_finite() && xo[k] >= 30.0 && xo[k] < SR * 0.45, "{xo:?}");
        if k > 0 {
            assert!(xo[k] > xo[k - 1], "{xo:?}");
        }
    }
}

#[test]
fn chain_meters_multiband_per_band() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    assert!(p.bypass[Stage::Multiband as usize], "multiband should be off by default");
    p.bypass = [true; STAGES];
    p.bypass[Stage::Multiband as usize] = false;
    p.multiband.band[0].threshold_db = -40.0;
    p.multiband.band[0].ratio = 8.0;
    c.set_params(&p);
    c.reset();
    let mut x = sine(80.0, 0.5, SEC);
    for chunk in x.chunks_mut(128) {
        c.process(chunk);
    }
    let m = c.meters();
    let low = m.mb_gain_reduction_db[0].load();
    assert!(low > 10.0, "band 1 meter {low}");
    assert!(m.mb_gain_reduction_db[4].load() == 0.0 && m.mb_gain_reduction_db[5].load() == 0.0);
    assert!(m.gain_reduction_db[Stage::Multiband as usize].load() > 10.0);
    assert_eq!(Stage::ALL.len(), STAGES);
}
