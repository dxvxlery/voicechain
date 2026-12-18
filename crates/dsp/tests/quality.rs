//! Measurements of how the modules behave on voice-like signals, beyond plain correctness.

use std::f64::consts::PI;

use voicechain_dsp::util::db_to_lin;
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

fn sine_phase(freq: f64, amp: f32, phase: f64, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64 + phase).sin() as f32)
        .collect()
}

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    sine_phase(freq, amp, 0.0, n)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt() as f32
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

fn max_abs(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

// ---------------------------------------------------------------- gate

/// The detector listens through a 120 Hz high-pass: rumble or hum above the threshold
/// keeps the gate shut, while a voice-range tone at the same level opens it.
#[test]
fn gate_is_not_opened_by_rumble() {
    let p = GateParams { threshold_db: -30.0, range_db: 40.0, ..GateParams::default() };
    let amp = 0.06; // -24.4 dBFS, 5.6 dB over the threshold

    let mut g = Gate::new(SR);
    g.set_params(&p);
    g.reset();
    let x = sine(50.0, amp, SEC);
    let mut y = x.clone();
    run(&mut g, &mut y);
    let red = db(rms(&x[SEC / 2..])) - db(rms(&y[SEC / 2..]));
    eprintln!("gate: 50 Hz rumble at {:.1} dBFS reduced by {red:.1} dB", db(amp));
    assert!(red > 35.0, "rumble opened the gate, only {red} dB down");

    let mut g = Gate::new(SR);
    g.set_params(&p);
    g.reset();
    let mut s = sine(300.0, amp, SEC);
    run(&mut g, &mut s);
    let change = db(tone_amplitude(&s[SEC / 2..], 300.0) / amp);
    eprintln!("gate: 300 Hz tone at the same level changed by {change:.2} dB");
    assert!(change.abs() < 0.5, "voice-range tone changed by {change} dB");
}

// ---------------------------------------------------------------- de-esser

fn vowel(n: usize, peak: f32) -> Vec<f32> {
    // 150 Hz voice with a -12 dB/octave spectral tilt, like a sustained "a".
    let mut x = vec![0.0f32; n];
    for k in 1..=40 {
        let f = 150.0 * k as f64;
        let a = 1.0 / (k * k) as f64;
        for (i, v) in x.iter_mut().enumerate() {
            *v += (a * (2.0 * PI * f * i as f64 / SR as f64).sin()) as f32;
        }
    }
    let m = max_abs(&x);
    x.iter_mut().for_each(|v| *v *= peak / m);
    x
}

fn max_de_ess(x: &mut [f32], p: &DeEsserParams, from: usize) -> f32 {
    let mut d = DeEsser::new(SR);
    d.set_params(p);
    d.reset();
    let mut worst = 0.0f32;
    let mut at = 0;
    for c in x.chunks_mut(64) {
        d.process(c);
        at += c.len();
        if at > from {
            worst = worst.max(d.gain_reduction_db());
        }
    }
    worst
}

/// The detector weighs the sibilant band against the whole signal: a loud vowel whose
/// low harmonics leak into the detector no longer triggers a cut, a sibilant still does.
#[test]
fn de_esser_tells_sibilance_from_loud_vowels() {
    let p = DeEsserParams { threshold_db: -40.0, range_db: 12.0, ..DeEsserParams::default() };

    let mut v = vowel(SEC, 0.9);
    let vowel_gr = max_de_ess(&mut v, &p, SEC / 2);
    eprintln!("de-esser: loud vowel, worst reduction {vowel_gr:.2} dB");
    assert!(vowel_gr < 1.0, "loud vowel was de-essed by {vowel_gr} dB");

    let mut s = sine(7000.0, 0.05, SEC);
    let sib_gr = max_de_ess(&mut s, &p, SEC / 2);
    eprintln!("de-esser: 7 kHz sibilant at -26 dBFS, reduction {sib_gr:.2} dB");
    assert!(sib_gr > 8.0, "sibilant only reduced by {sib_gr} dB");
}

// ---------------------------------------------------------------- compressor

fn comp(attack_ms: f32, release_ms: f32) -> Compressor {
    let mut c = Compressor::new(SR);
    c.set_params(&CompressorParams {
        threshold_db: -30.0,
        ratio: 4.0,
        knee_db: 0.0,
        attack_ms,
        release_ms,
        makeup_db: 0.0,
        mix: 1.0,
    });
    c.reset();
    c
}

/// Fast settings on a low voice: the held peak plus RMS detector keeps the gain from
/// following each half-cycle, so it adds little distortion.
#[test]
fn compressor_does_not_ripple_on_a_low_voice() {
    let mut c = comp(1.0, 30.0);
    let mut x = sine(100.0, 0.5, SEC);
    run(&mut c, &mut x);
    let tail = &x[SEC / 2..];
    let fund = tone_amplitude(tail, 100.0);
    let h3 = db(tone_amplitude(tail, 300.0) / fund);
    let h2 = db(tone_amplitude(tail, 200.0) / fund);
    eprintln!("compressor: 100 Hz at 4:1, 1/30 ms -> 3rd harmonic {h3:.1} dB, 2nd {h2:.1} dB");
    assert!(h3 < -36.0, "3rd harmonic {h3} dB");
    assert!(h2 < -36.0, "2nd harmonic {h2} dB");
}

fn recovery_ms(burst: usize) -> f32 {
    let mut c = comp(1.0, 100.0);
    let mut x = sine(1000.0, 0.5, burst);
    run(&mut c, &mut x);
    let peak = c.gain_reduction_db();
    assert!(peak > 15.0, "burst of {burst} only reached {peak} dB");
    let mut silence = [0.0f32; 16];
    let mut n = 0;
    while c.gain_reduction_db() > 3.0 {
        c.process(&mut silence);
        n += silence.len();
        assert!(n < 10 * SEC, "never recovered");
    }
    n as f32 * 1000.0 / SR
}

/// Release depends on the program: a short peak lets go quickly, a long stretch of
/// compression lets go slowly, as an optical compressor does.
#[test]
fn compressor_release_depends_on_how_long_it_compressed() {
    let short = recovery_ms(SEC * 30 / 1000);
    let long = recovery_ms(SEC * 3 / 2);
    eprintln!("compressor: back under 3 dB after {short:.0} ms (30 ms burst), {long:.0} ms (1.5 s)");
    assert!(long > 3.0 * short, "short {short} ms, long {long} ms");
    assert!(short < 120.0, "short burst held for {short} ms");
}

// ---------------------------------------------------------------- limiter

/// A tone at fs/4 sampled 45° off its peaks reads 3 dB below its true peak; the
/// limiter now sees the peak between the samples.
#[test]
fn limiter_controls_inter_sample_peaks() {
    for la in [Lookahead::Off, Lookahead::OneMs] {
        let mut l = Limiter::new(SR);
        l.set_params(&LimiterParams { ceiling_db: -1.0, release_ms: 50.0, lookahead: la });
        l.reset();
        let mut x = sine_phase(12_000.0, 1.0, PI / 4.0, SEC / 2);
        run(&mut l, &mut x);
        let true_peak = db(tone_amplitude(&x[SEC / 4..], 12_000.0));
        eprintln!("limiter {la:?}: true peak {true_peak:.2} dBFS with ceiling -1");
        assert!(true_peak < -0.5, "{la:?}: true peak {true_peak} dBFS");
        assert!(max_abs(&x) <= db_to_lin(-1.0) * 1.000_01);
    }
}

/// Changing the lookahead while audio runs fades between read positions instead of
/// dropping the delay line, so there is no gap and no click.
#[test]
fn limiter_lookahead_change_does_not_click() {
    let mut l = Limiter::new(SR);
    let mut p = LimiterParams { ceiling_db: -1.0, release_ms: 50.0, lookahead: Lookahead::Off };
    l.set_params(&p);
    l.reset();
    let mut x = sine(200.0, 0.3, SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        if i == 50 || i == 150 || i == 250 {
            p.lookahead = match i {
                50 => Lookahead::OneMs,
                150 => Lookahead::HalfMs,
                _ => Lookahead::Off,
            };
            l.set_params(&p);
        }
        l.process(c);
    }
    let step = max_step(&x[128..]);
    eprintln!("limiter: max step across lookahead changes {step:.4}");
    assert!(step < 0.02, "step {step}");
}

// ---------------------------------------------------------------- saturation

#[test]
fn saturation_mode_change_does_not_click() {
    let mut s = Saturation::new(SR);
    let mut p = SaturationParams { mode: SatMode::Tape, drive: 50.0, tone: 0.0, mix: 1.0 };
    s.set_params(&p);
    s.reset();
    // Both switches land near a crest (not a zero crossing), where the curves differ most.
    let mut x = sine(220.0, 0.5, SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        if i == 100 {
            p.mode = SatMode::Hard;
            s.set_params(&p);
        }
        if i == 200 {
            p.mode = SatMode::Tube;
            s.set_params(&p);
        }
        s.process(c);
    }
    let step = max_step(&x[128..]);
    eprintln!("saturation: max step across mode changes {step:.4}");
    assert!(step < 0.045, "step {step}");
}

// ---------------------------------------------------------------- high-pass

#[test]
fn high_pass_slope_change_does_not_click() {
    let mut h = HighPass::new(SR);
    let mut p = HighPassParams { freq_hz: 120.0, slope: Slope::Db12 };
    h.set_params(&p);
    h.reset();
    let mut x = sine(150.0, 0.5, SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        if i == 100 {
            p.slope = Slope::Db24;
            h.set_params(&p);
        }
        if i == 200 {
            p.slope = Slope::Db18;
            h.set_params(&p);
        }
        h.process(c);
    }
    let step = max_step(&x[128..]);

    let mut r = HighPass::new(SR);
    r.set_params(&p);
    r.reset();
    let mut y = sine(150.0, 0.5, SEC);
    run(&mut r, &mut y);
    // The last switch is at 200·128 samples (~0.53 s); measure well after its crossfade.
    let diff = db(tone_amplitude(&x[SEC * 3 / 4..], 150.0)) - db(tone_amplitude(&y[SEC * 3 / 4..], 150.0));
    eprintln!("high-pass: max step across slope changes {step:.4}, settled level off by {diff:.3} dB");
    assert!(step < 0.02, "step {step}");
    assert!(diff.abs() < 0.05, "ends {diff} dB away from a fresh filter");
}

// ---------------------------------------------------------------- denoise

/// A note held for six seconds over steady noise stays intact: the floor estimate no
/// longer catches up with anything that lasts longer than its 1.6 s window.
#[test]
fn denoise_does_not_learn_a_held_note_as_noise() {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { amount: 100.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
    d.reset();
    let n = 9 * SEC;
    let mut x = noise(n, 0.01, 3);
    let tone = sine(1000.0, 0.3, n);
    for i in 3 * SEC..n {
        x[i] += tone[i];
    }
    run(&mut d, &mut x);
    let change = db(tone_amplitude(&x[8 * SEC..], 1000.0) / 0.3);
    eprintln!("denoise: 1 kHz note after 5 s changed by {change:.2} dB");
    assert!(change.abs() < 1.5, "note changed by {change} dB");
}

/// In steady noise the per-band cuts barely flicker, which is what keeps the leftover
/// noise from turning into chirps.
#[test]
fn denoise_residue_is_steady() {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { amount: 100.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
    d.reset();
    let mut x = noise(6 * SEC, 0.01, 17);
    let mut frames: Vec<[f32; 16]> = Vec::new();
    for (i, c) in x.chunks_mut(128).enumerate() {
        d.process(c);
        if i * 128 >= 4 * SEC {
            frames.push(d.band_reduction_db());
        }
    }
    let k = frames.len() as f32;
    let mut mean_std = 0.0;
    let mut mean_red = 0.0;
    for b in 0..16 {
        let m = frames.iter().map(|f| f[b]).sum::<f32>() / k;
        let var = frames.iter().map(|f| (f[b] - m) * (f[b] - m)).sum::<f32>() / k;
        mean_std += var.sqrt() / 16.0;
        mean_red += m / 16.0;
    }
    eprintln!("denoise: band cuts {mean_red:.1} dB on average, flicker {mean_std:.2} dB");
    assert!(mean_red > 15.0, "average cut {mean_red} dB");
    assert!(mean_std < 1.0, "band cuts flicker by {mean_std} dB");
}
