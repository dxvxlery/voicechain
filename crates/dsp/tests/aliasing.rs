use std::f64::consts::PI;

use voicechain_dsp::*;

const SR: f32 = 48_000.0;
const SEC: usize = 48_000;

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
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

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn run<M: Module>(m: &mut M, x: &mut [f32]) {
    for c in x.chunks_mut(128) {
        m.process(c);
    }
}

/// A 9 kHz tone driven hard: its 5th and 7th harmonics (45 and 63 kHz) do not exist at 48 kHz
/// and fold back to 3 and 15 kHz, which are no harmonics of 9 kHz. Returns the louder fold,
/// relative to the 9 kHz tone.
fn worst_fold<M: Module>(m: &mut M) -> f32 {
    let mut x = sine(9_000.0, 0.5, SEC);
    run(m, &mut x);
    let t = &x[SEC / 2..];
    let tone = tone_amplitude(t, 9_000.0);
    [3_000.0, 15_000.0].iter().map(|&f| db(tone_amplitude(t, f) / tone)).fold(f32::MIN, f32::max)
}

#[test]
fn hard_saturation_does_not_fold_harmonics_back() {
    for mode in [SatMode::Tape, SatMode::Tube, SatMode::Hard] {
        let mut s = Saturation::new(SR);
        s.set_params(&SaturationParams { mode, drive: 100.0, tone: 0.0, mix: 1.0 });
        s.reset();
        let fold = worst_fold(&mut s);
        eprintln!("ALIAS saturation {mode:?}: {fold:.1} dB");
        // Without oversampling (antiderivative antialiasing alone) tape folded back at −27 dB.
        assert!(fold < -65.0, "{mode:?}: folded harmonics at {fold:.1} dB");
    }
}

#[test]
fn exciter_does_not_fold_harmonics_back() {
    for mode in [ExciterMode::Tape, ExciterMode::Tube] {
        let mut e = Exciter::new(SR);
        e.set_params(&ExciterParams { freq_hz: 4_000.0, drive: 1.0, mix: 1.0, mode });
        e.reset();
        let fold = worst_fold(&mut e);
        eprintln!("ALIAS exciter {mode:?}: {fold:.1} dB");
        // Was −63 dB without oversampling.
        assert!(fold < -78.0, "{mode:?}: folded harmonics at {fold:.1} dB");
    }
}

#[test]
fn oversampling_is_transparent_where_nothing_saturates() {
    let mut s = Saturation::new(SR);
    s.set_params(&SaturationParams { mode: SatMode::Tape, drive: 0.0, tone: 0.0, mix: 0.0 });
    s.reset();
    for f in [100.0, 1_000.0, 10_000.0, 18_000.0, 20_000.0] {
        let mut x = sine(f, 0.3, SEC);
        run(&mut s, &mut x);
        let g = db(tone_amplitude(&x[SEC / 2..], f) / 0.3);
        assert!(g.abs() < 0.01, "{f} Hz changed by {g:.4} dB through the oversampler");
    }
}

#[test]
fn oversampling_adds_only_a_few_samples_of_delay() {
    fn check<M: Module>(name: &str, mut m: M, max_peak: usize) {
        assert_eq!(m.latency_samples(), 0, "{name}");
        let mut x = vec![0.0f32; 1024];
        x[0] = 0.5;
        m.process(&mut x);
        let peak = (0..x.len()).max_by(|&a, &b| x[a].abs().total_cmp(&x[b].abs())).unwrap();
        eprintln!("DELAY {name}: impulse peaks at sample {peak}");
        assert!(x[0].abs() > 1e-6, "{name}: response must start at once");
        assert!(peak <= max_peak, "{name}: impulse peaks {peak} samples late");
        assert!(x.iter().all(|v| v.is_finite()));
    }
    check("saturation", Saturation::new(SR), 4);
    // The exciter's dry path is a 5 kHz allpass, which already delays the impulse by ~4 samples.
    check("exciter", Exciter::new(SR), 8);
}
