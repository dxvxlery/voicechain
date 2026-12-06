use std::f64::consts::PI;

use voicechain_dsp::util::{
    db_to_amp40, high_shelf_amp, high_shelf_bilinear, low_shelf_amp, low_shelf_bilinear, Angle, Coefs,
};

const SR: f64 = 48_000.0;

type Design = fn(f64, f64, f64) -> Coefs;

fn digital_db(c: Coefs, f: f64) -> f64 {
    let w = 2.0 * PI * f / SR;
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let (b0, b1, b2, a1, a2) = (c.b0 as f64, c.b1 as f64, c.b2 as f64, c.a1 as f64, c.a2 as f64);
    let num = (b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2);
    let den = (1.0 + a1 * c1 + a2 * c2).powi(2) + (a1 * s1 + a2 * s2).powi(2);
    10.0 * (num / den).log10()
}

/// The analog shelf the EQ knobs describe (RBJ prototype).
fn analog_db(high: bool, f0: f64, q: f64, gain_db: f64, f: f64) -> f64 {
    let a = 10f64.powf(gain_db / 40.0);
    let x2 = (f / f0).powi(2);
    let k = a * x2 / (q * q);
    let (num, den) = ((1.0 - a * x2).powi(2) + k, (a - x2).powi(2) + k);
    10.0 * (a * a * if high { num / den } else { den / num }).log10()
}

fn design(f0: f64, q: f64, gain: f64, d: Design) -> Coefs {
    let a = Angle::new(SR as f32, f0 as f32);
    d(a.cos, a.alpha(q as f32), db_to_amp40(gain as f32))
}

fn worst_error(high: bool, f0: f64, q: f64, gain: f64, d: Design) -> f64 {
    let c = design(f0, q, gain, d);
    (0..200)
        .map(|i| 20.0 * 1000f64.powf(i as f64 / 199.0))
        .filter(|&f| f < 0.49 * SR)
        .map(|f| (digital_db(c, f) - analog_db(high, f0, q, gain, f)).abs())
        .fold(0.0, f64::max)
}

fn pair(high: bool) -> (Design, Design) {
    if high {
        (high_shelf_amp, high_shelf_bilinear)
    } else {
        (low_shelf_amp, low_shelf_bilinear)
    }
}

#[test]
fn air_and_tone_shelves_keep_their_analog_shape() {
    for (high, f0, q, gain) in [
        (true, 8_000.0, 0.7, 2.5),
        (true, 10_000.0, 0.707, 6.0),
        (true, 12_000.0, 0.7, -4.0),
        (true, 6_000.0, 0.7, 6.0),
        (false, 5_000.0, 0.7, -6.0),
        (false, 10_000.0, 0.7, 12.0),
    ] {
        let (m, b) = pair(high);
        let matched = worst_error(high, f0, q, gain, m);
        let bilinear = worst_error(high, f0, q, gain, b);
        let kind = if high { "high" } else { "low" };
        eprintln!("SHELF {kind} {f0} Hz Q{q} {gain:+} dB: matched {matched:.2} dB, bilinear {bilinear:.2} dB");
        assert!(matched < 0.2, "{kind} {f0} Hz Q{q} {gain:+} dB: matched is {matched:.2} dB off the analog shelf");
        assert!(matched < bilinear * 0.5, "{kind} {f0} Hz: matched {matched:.2} dB vs bilinear {bilinear:.2} dB");
    }
}

#[test]
fn matched_shelf_is_never_worse_than_bilinear() {
    let mut checked = 0;
    for high in [true, false] {
        let (m, b) = pair(high);
        for q in [0.1, 0.3, 0.5, 0.707, 1.0, 1.5, 2.0, 2.5, 5.0, 10.0] {
            for gain in [-24.0, -18.0, -12.0, -6.0, -3.0, -1.0, 1.0, 3.0, 6.0, 12.0, 18.0, 24.0] {
                for f0 in [500.0, 1_200.0, 2_000.0, 4_000.0, 8_000.0, 12_000.0, 16_000.0, 20_000.0, 21_600.0] {
                    let c = design(f0, q, gain, m);
                    assert!([c.b0, c.b1, c.b2, c.a1, c.a2].iter().all(|v| v.is_finite()));
                    let (em, eb) = (worst_error(high, f0, q, gain, m), worst_error(high, f0, q, gain, b));
                    assert!(em <= eb + 0.05, "high={high} {f0} Hz Q{q} {gain:+} dB: {em:.2} vs bilinear {eb:.2}");
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 2160);
}

#[test]
fn shelf_ends_are_exact() {
    for (f0, gain) in [(3_000.0, 9.0), (10_000.0, -12.0), (14_000.0, 4.0)] {
        let hs = design(f0, 0.707, gain, high_shelf_amp);
        assert!(digital_db(hs, 10.0).abs() < 0.02, "high shelf {f0} Hz must leave DC alone");
        let ls = design(f0, 0.707, gain, low_shelf_amp);
        assert!((digital_db(ls, 10.0) - gain).abs() < 0.02, "low shelf {f0} Hz DC gain");
    }
}

#[test]
fn zero_gain_shelf_is_transparent() {
    for high in [true, false] {
        for f0 in [500.0, 4_000.0, 11_000.0] {
            let c = design(f0, 0.707, 0.0, pair(high).0);
            for f in [50.0, 1_000.0, 8_000.0, 18_000.0] {
                assert!(digital_db(c, f).abs() < 0.01, "{f0} Hz shelf at 0 dB changes {f} Hz");
            }
        }
    }
}
