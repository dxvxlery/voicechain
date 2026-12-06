use std::f64::consts::PI;

use voicechain_dsp::util::{db_to_amp40, peaking_amp, peaking_bilinear, Angle, Coefs};
use voicechain_dsp::*;

const SR: f64 = 48_000.0;

fn digital_db(c: Coefs, f: f64) -> f64 {
    let w = 2.0 * PI * f / SR;
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let (b0, b1, b2, a1, a2) = (c.b0 as f64, c.b1 as f64, c.b2 as f64, c.a1 as f64, c.a2 as f64);
    let num = (b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2);
    let den = (1.0 + a1 * c1 + a2 * c2).powi(2) + (a1 * s1 + a2 * s2).powi(2);
    10.0 * (num / den).log10()
}

/// The analog bell the EQ knobs describe.
fn analog_db(f0: f64, q: f64, gain_db: f64, f: f64) -> f64 {
    let a = 10f64.powf(gain_db / 40.0);
    let x = f / f0;
    let num = (1.0 - x * x).powi(2) + (x * a / q).powi(2);
    let den = (1.0 - x * x).powi(2) + (x / (a * q)).powi(2);
    10.0 * (num / den).log10()
}

fn worst_error(f0: f64, q: f64, gain: f64, design: impl Fn(f64, f64, f64) -> Coefs) -> f64 {
    let a = Angle::new(SR as f32, f0 as f32);
    let c = design(a.cos, a.alpha(q as f32), db_to_amp40(gain as f32));
    (0..200)
        .map(|i| 100.0 * (16_000.0f64 / 100.0).powf(i as f64 / 199.0))
        .map(|f| (digital_db(c, f) - analog_db(f0, q, gain, f)).abs())
        .fold(0.0, f64::max)
}

#[test]
fn high_bells_keep_their_analog_shape() {
    for (f0, q, gain) in [(8400.0, 0.53, 5.0), (10_000.0, 1.0, 6.0), (6_500.0, 2.0, -10.0), (3_500.0, 1.0, 3.0), (12_000.0, 0.7, 4.0)] {
        let matched = worst_error(f0, q, gain, peaking_amp);
        let bilinear = worst_error(f0, q, gain, peaking_bilinear);
        eprintln!("BELL {f0} Hz Q{q} {gain:+} dB: matched {matched:.2} dB, bilinear {bilinear:.2} dB");
        assert!(matched < 0.3, "{f0} Hz Q{q} {gain:+} dB: matched is {matched:.2} dB off the analog bell");
        assert!(matched < bilinear, "{f0} Hz: matched {matched:.2} dB should beat bilinear {bilinear:.2} dB");
    }
}

#[test]
fn bell_peak_is_exact_and_dc_untouched() {
    for (f0, q, gain) in [(2_000.0, 1.0, 9.0), (9_000.0, 0.8, -12.0), (15_000.0, 3.0, 6.0)] {
        let a = Angle::new(SR as f32, f0 as f32);
        let c = peaking_amp(a.cos, a.alpha(q as f32), db_to_amp40(gain as f32));
        assert!((digital_db(c, f0) - gain).abs() < 0.05, "{f0} Hz centre");
        assert!(digital_db(c, 20.0).abs() < 0.05, "{f0} Hz bell must leave DC alone");
    }
}

#[test]
fn zero_gain_bell_is_transparent() {
    for f0 in [500.0, 3_000.0, 11_000.0] {
        let a = Angle::new(SR as f32, f0 as f32);
        let c = peaking_amp(a.cos, a.alpha(1.0), 1.0);
        for f in [50.0, 1_000.0, 8_000.0, 18_000.0] {
            assert!(digital_db(c, f).abs() < 0.01, "{f0} Hz bell at 0 dB changes {f} Hz");
        }
    }
}

#[test]
fn eq_air_band_is_audibly_wider_than_before() {
    // The Audition preset's air shelf region: a +5 dB bell at 8.4 kHz must still lift 14 kHz
    // about as much as the analog bell does.
    let a = Angle::new(SR as f32, 8_400.0);
    let c = peaking_amp(a.cos, a.alpha(0.53), db_to_amp40(5.0));
    let want = analog_db(8_400.0, 0.53, 5.0, 14_000.0);
    assert!((digital_db(c, 14_000.0) - want).abs() < 0.6, "14 kHz: {:.2} vs analog {want:.2}", digital_db(c, 14_000.0));
    let mut eq = Equalizer::new(SR as f32);
    let mut p = EqParams::default();
    p.bands[2] = EqBand { freq_hz: 9_000.0, gain_db: 6.0, q: 1.0 };
    eq.set_params(&p);
    let mut buf: Vec<f32> = (0..4800).map(|i| (2.0 * std::f32::consts::PI * 9_000.0 * i as f32 / SR as f32).sin() * 0.1).collect();
    eq.process(&mut buf);
    assert!(buf.iter().all(|x| x.is_finite()));
}
