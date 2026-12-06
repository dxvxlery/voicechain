use std::f64::consts::PI;

use voicechain_dsp::*;

const SR: f32 = 48_000.0;

fn two_tones(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (0.25 * (2.0 * PI * 100.0 * t).sin() + 0.25 * (2.0 * PI * 3_000.0 * t).sin()) as f32
        })
        .collect()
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

/// Only EQ (+6 дБ низа) and a hard 4-band multiband are active.
fn params(post: bool) -> ChainParams {
    let mut p = ChainParams::default();
    p.bypass = [true; STAGES];
    p.bypass[Stage::Eq as usize] = false;
    p.bypass[Stage::Multiband as usize] = false;
    p.eq.bands[0] = EqBand { freq_hz: 200.0, gain_db: 6.0, q: 0.7 };
    for (i, b) in p.eq.bands.iter_mut().enumerate().skip(1) {
        b.gain_db = 0.0;
        let _ = i;
    }
    p.multiband.bands = 4;
    p.multiband.crossovers_hz = default_crossovers(4);
    for b in p.multiband.band.iter_mut() {
        *b = MbBand { enabled: true, threshold_db: -50.0, ratio: 20.0, attack_ms: 1.0, release_ms: 50.0, makeup_db: 0.0 };
    }
    p.multiband.mix = 1.0;
    p.tone_after_dynamics = post;
    p
}

fn balance(post: bool) -> f32 {
    let mut c = Chain::new(SR);
    c.set_params(&params(post));
    c.reset();
    let mut x = two_tones(48_000);
    for chunk in x.chunks_mut(256) {
        c.process(chunk);
    }
    let tail = &x[24_000..];
    tone_db(tail, 100.0) - tone_db(tail, 3_000.0)
}

#[test]
fn eq_after_dynamics_keeps_the_tonal_shaping() {
    let pre = balance(false);
    let post = balance(true);
    eprintln!("низ относительно верха: EQ до компрессии {pre:+.1} дБ, после {post:+.1} дБ");
    assert!(post > 4.0, "после компрессии подъём низа должен сохраниться: {post}");
    assert!(post - pre > 3.0, "до компрессии мультибенд выравнивает подъём: {pre} vs {post}");
}

#[test]
fn switching_order_is_smooth_and_settles() {
    let mut c = Chain::new(SR);
    let mut p = params(false);
    c.set_params(&p);
    c.reset();
    let mut x = two_tones(48_000);
    let mut switched_at = None;
    for (i, chunk) in x.chunks_mut(128).enumerate() {
        if i == 120 {
            p.tone_after_dynamics = true;
            c.set_params(&p);
            switched_at = Some(i * 128);
        }
        c.process(chunk);
    }
    assert!(c.tone_after_dynamics());
    let s = switched_at.unwrap();
    let max_step = x[s - 2_000..s + 4_000].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    let normal_step = x[1_000..s - 2_000].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(max_step <= normal_step * 1.2 + 1e-3, "щелчок при смене порядка: {max_step} vs {normal_step}");
    // После перехода баланс тот же, что у цепочки, сразу собранной в новом порядке.
    let tail = &x[36_000..];
    let got = tone_db(tail, 100.0) - tone_db(tail, 3_000.0);
    assert!((got - balance(true)).abs() < 0.5, "{got} vs {}", balance(true));
}
