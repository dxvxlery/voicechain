//! What the Audition-like rack needs: long limiter look-ahead, an RMS multiband detector,
//! a wide de-esser and noise reduction after the compressors.

use std::f64::consts::PI;

use voicechain_dsp::*;

const SR: f32 = 48_000.0;
const SEC: usize = 48_000;

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32).collect()
}

fn tone_db(x: &[f32], freq: f64) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let ph = 2.0 * PI * freq * i as f64 / SR as f64;
        re += v as f64 * ph.cos();
        im += v as f64 * ph.sin();
    }
    let amp = 2.0 * (re * re + im * im).sqrt() / x.len() as f64;
    (20.0 * amp.max(1e-12).log10()) as f32
}

#[test]
fn lookahead_snaps_to_the_nearest_length() {
    assert_eq!(Lookahead::nearest(0.0), Lookahead::Off);
    assert_eq!(Lookahead::nearest(0.4), Lookahead::HalfMs);
    assert_eq!(Lookahead::nearest(1.0), Lookahead::OneMs);
    assert_eq!(Lookahead::nearest(4.2), Lookahead::FiveMs);
    assert_eq!(Lookahead::nearest(7.0), Lookahead::SevenMs);
    assert_eq!(Lookahead::nearest(50.0), Lookahead::SevenMs);
    assert_eq!(Lookahead::nearest(f32::NAN), Lookahead::Off);
}

#[test]
fn seven_ms_lookahead_delays_and_still_holds_the_ceiling() {
    let mut l = Limiter::new(SR);
    l.set_params(&LimiterParams { ceiling_db: -6.0, release_ms: 100.0, lookahead: Lookahead::SevenMs });
    assert_eq!(l.latency_samples(), 336);
    let mut x = sine(1000.0, 1.0, SEC);
    l.process(&mut x);
    let ceiling = 10f32.powf(-6.0 / 20.0);
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak <= ceiling + 1e-6, "peak {peak} over the ceiling {ceiling}");

    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.limiter.lookahead = Lookahead::SevenMs;
    c.set_params(&p);
    assert_eq!(c.latency_samples(), 336);
}

fn mb_band_gr(detector: MbDetector, x: &[f32]) -> f32 {
    let mut m = Multiband::new(SR);
    let mut p = MultibandParams { detector, ..MultibandParams::default() };
    for b in p.band.iter_mut() {
        *b = MbBand { enabled: true, threshold_db: -30.0, ratio: 4.0, attack_ms: 2.0, release_ms: 100.0, makeup_db: 0.0 };
    }
    m.set_params(&p);
    m.reset();
    let mut y = x.to_vec();
    let mut worst = 0.0f32;
    for chunk in y.chunks_mut(256) {
        m.process(chunk);
        worst = worst.max(m.gain_reduction_db());
    }
    worst
}

/// A sine's RMS is 3 dB under its peak, so at 4:1 the RMS detector presses ~2.3 dB less.
#[test]
fn rms_detector_presses_less_than_peak() {
    let x = sine(1000.0, 0.3, SEC);
    let peak = mb_band_gr(MbDetector::Peak, &x);
    let rms = mb_band_gr(MbDetector::Rms, &x);
    eprintln!("multiband 1 kHz at -10.5 dBFS: peak detector {peak:.1} dB, RMS {rms:.1} dB");
    assert!(peak - rms > 1.5 && peak - rms < 3.5, "peak {peak} vs rms {rms}");
}

fn de_ess_at(width_oct: f32, probe_hz: f64) -> f32 {
    let mut d = DeEsser::new(SR);
    d.set_params(&DeEsserParams { freq_hz: 6000.0, threshold_db: -40.0, range_db: 12.0, width_oct, ..DeEsserParams::default() });
    d.reset();
    let s = sine(6000.0, 0.1, SEC);
    let probe = sine(probe_hz, 0.01, SEC);
    let mut x: Vec<f32> = s.iter().zip(&probe).map(|(a, b)| a + b).collect();
    for chunk in x.chunks_mut(256) {
        d.process(chunk);
    }
    let tail = SEC / 2;
    tone_db(&probe[tail..], probe_hz) - tone_db(&x[tail..], probe_hz)
}

/// Width 2 octaves around 6 kHz reaches down to 3 kHz; the classic 1 octave barely does.
#[test]
fn wider_de_esser_cuts_further_from_the_centre() {
    let narrow = de_ess_at(1.0, 3000.0);
    let wide = de_ess_at(2.0, 3000.0);
    eprintln!("de-esser cut at 3 kHz: 1 oct {narrow:.1} dB, 2 oct {wide:.1} dB");
    assert!(wide - narrow > 2.0, "narrow {narrow} vs wide {wide}");
    assert!((octaves_to_q(1.0) - std::f32::consts::SQRT_2).abs() < 1e-5);
}

fn nr_params(post: bool) -> ChainParams {
    let mut p = ChainParams::default();
    p.bypass = [true; STAGES];
    p.bypass[Stage::Denoise as usize] = false;
    p.bypass[Stage::Multiband as usize] = false;
    p.denoise = DenoiseParams { amount: 80.0, sensitivity_db: 12.0, ..DenoiseParams::default() };
    p.denoise_after_dynamics = post;
    p
}

#[test]
fn moving_denoise_after_dynamics_is_smooth_and_settles() {
    let mut c = Chain::new(SR);
    let mut p = nr_params(false);
    c.set_params(&p);
    c.reset();
    assert!(!c.denoise_after_dynamics());
    let mut x = sine(300.0, 0.2, SEC);
    let at = 200 * 128;
    for (i, chunk) in x.chunks_mut(128).enumerate() {
        if i == 200 {
            p.denoise_after_dynamics = true;
            c.set_params(&p);
        }
        c.process(chunk);
    }
    assert!(c.denoise_after_dynamics());
    let max_step = x[at - 2_000..at + 4_000].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    let normal_step = x[1_000..at - 2_000].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(max_step <= normal_step * 1.2 + 1e-3, "click when moving the denoiser: {max_step} vs {normal_step}");
    assert!(x[at + 4_000..].iter().all(|v| v.is_finite()));
}

/// Reduction of a 6 kHz burst `ms` after it starts, for a de-esser with the given attack.
fn de_ess_after(attack_ms: f32, ms: usize) -> f32 {
    let mut d = DeEsser::new(SR);
    d.set_params(&DeEsserParams { freq_hz: 6000.0, threshold_db: -40.0, range_db: 24.0, attack_ms, ..DeEsserParams::default() });
    d.reset();
    let mut x = sine(6000.0, 0.3, ms * SEC / 1000);
    for chunk in x.chunks_mut(64) {
        d.process(chunk);
    }
    d.gain_reduction_db()
}

/// Audition's DeEsser lets the start of an "s" through and presses its body (~100 ms);
/// the default attack still catches the very start.
#[test]
fn slow_de_esser_attack_lets_the_onset_through() {
    let (fast, slow_early, slow_late) = (de_ess_after(0.5, 10), de_ess_after(100.0, 10), de_ess_after(100.0, 400));
    eprintln!("de-esser after 10 ms: fast {fast:.1} dB, slow {slow_early:.1} dB; slow after 400 ms {slow_late:.1} dB");
    assert!(fast > 20.0, "fast attack only {fast} dB after 10 ms");
    assert!(slow_early < fast * 0.3, "slow attack already {slow_early} dB after 10 ms");
    assert!(slow_late > fast - 1.0, "slow attack reaches only {slow_late} dB");
}

/// Audition's multiband lets go within ~50 ms of a loud passage, with release 100 ms set in
/// its UI; the 1 ms RMS detector with a 30 ms release recovers in the same time.
#[test]
fn rms_multiband_recovers_quickly_after_a_loud_passage() {
    let mut m = Multiband::new(SR);
    let mut p = MultibandParams { detector: MbDetector::Rms, ..MultibandParams::default() };
    for b in p.band.iter_mut() {
        *b = MbBand { enabled: true, threshold_db: -40.0, ratio: 2.6, attack_ms: 2.0, release_ms: 30.0, makeup_db: 0.0 };
    }
    m.set_params(&p);
    m.reset();
    let mut loud = sine(1000.0, 0.3, SEC / 2);
    for chunk in loud.chunks_mut(64) {
        m.process(chunk);
    }
    let pressed = m.gain_reduction_db();
    let mut quiet = sine(1000.0, 0.01, SEC / 20);
    for chunk in quiet.chunks_mut(64) {
        m.process(chunk);
    }
    let after = m.gain_reduction_db();
    eprintln!("multiband RMS: {pressed:.1} dB while loud, {after:.1} dB 50 ms later");
    assert!(pressed > 10.0 && after < pressed * 0.25, "pressed {pressed}, after 50 ms {after}");
}
