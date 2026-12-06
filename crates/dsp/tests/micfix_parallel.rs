use voicechain_dsp::{MicFix, MicFixParams, MicModel, Module, Parallel, ParallelParams, Room};

const SR: f32 = 48_000.0;

fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * std::f32::consts::PI * f * i as f32 / SR).sin()).collect()
}

fn rms_db(x: &[f32]) -> f32 {
    let ms = x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32;
    10.0 * ms.max(1e-20).log10()
}

fn tone_gain_db(m: &mut impl Module, f: f32) -> f32 {
    m.reset();
    let x = sine(f, 0.1, 24_000);
    let mut y = x.clone();
    m.process(&mut y);
    rms_db(&y[12_000..]) - rms_db(&x[12_000..])
}

#[test]
fn mic_none_is_bit_exact() {
    let mut m = MicFix::new(SR);
    m.set_params(&MicFixParams::default());
    let x = sine(1_000.0, 0.3, 4_800);
    let mut y = x.clone();
    m.process(&mut y);
    assert_eq!(x, y);
}

#[test]
fn mic_correction_matches_its_curve_and_strength() {
    let mut m = MicFix::new(SR);
    m.set_params(&MicFixParams { model: MicModel::Sm58, ..MicFixParams::default() });
    // SM58: −2.5 дБ на 5.5 кГц (плюс соседние полки), середина почти не тронута.
    let presence = tone_gain_db(&mut m, 5_500.0);
    let mid = tone_gain_db(&mut m, 1_000.0);
    assert!((presence - m.response_db(5_500.0)).abs() < 0.3, "{presence} vs {}", m.response_db(5_500.0));
    assert!(presence < -1.0, "присутствие {presence}");
    assert!(mid.abs() < 0.8, "середина {mid}");

    m.set_params(&MicFixParams { model: MicModel::Sm58, strength: 50.0, ..MicFixParams::default() });
    let half = tone_gain_db(&mut m, 5_500.0);
    assert!((half - presence * 0.5).abs() < 0.4, "половина силы {half} vs {presence}");
}

#[test]
fn mic_room_and_proximity_cut_the_low_mids() {
    let mut m = MicFix::new(SR);
    m.set_params(&MicFixParams { room: Room::Small, proximity: 100.0, ..MicFixParams::default() });
    assert!(tone_gain_db(&mut m, 250.0) < -3.0);
    assert!(tone_gain_db(&mut m, 80.0) < -3.0);
    assert!(tone_gain_db(&mut m, 3_000.0).abs() < 0.5);
    assert_eq!(MicModel::from_id("sm7b"), Some(MicModel::Sm7b));
    assert_eq!(Room::from_id("large"), Some(Room::Large));
}

#[test]
fn parallel_lifts_quiet_parts_more_than_loud() {
    let mut p = Parallel::new(SR);
    p.set_params(&ParallelParams { drive: 70.0, blend: 50.0, tone: 0.0, speed: 50.0 });
    let lift = |p: &mut Parallel, amp: f32| {
        p.reset();
        let x = sine(500.0, amp, 48_000);
        let mut y = x.clone();
        p.process(&mut y);
        rms_db(&y[24_000..]) - rms_db(&x[24_000..])
    };
    let quiet = lift(&mut p, 0.01);
    let loud = lift(&mut p, 0.5);
    assert!(quiet - loud > 3.0, "тихое +{quiet:.1} дБ, громкое +{loud:.1} дБ");
    assert!(loud.abs() < 3.0, "громкое не должно сильно меняться: {loud}");
    assert!(p.gain_reduction_db() > 10.0, "копия должна быть сильно сжата: {}", p.gain_reduction_db());
}

#[test]
fn parallel_at_zero_blend_keeps_the_level_and_stays_finite() {
    let mut p = Parallel::new(SR);
    p.set_params(&ParallelParams { blend: 0.0, ..ParallelParams::default() });
    p.reset(); // подмес плавно уезжает в ноль за 30 мс — сбрасываем, чтобы сравнивать сразу
    let x = sine(300.0, 0.3, 24_000);
    let mut y = x.clone();
    p.process(&mut y);
    for (a, b) in x.iter().zip(&y) {
        assert!((a - b).abs() < 1e-6);
    }
    p.set_params(&ParallelParams { drive: f32::NAN, blend: 500.0, tone: -3.0, speed: f32::INFINITY });
    let mut z: Vec<f32> = (0..4_800).map(|i| if i % 7 == 0 { 4.0 } else { -0.2 }).collect();
    p.process(&mut z);
    assert!(z.iter().all(|v| v.is_finite()));
}
