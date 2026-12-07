//! Objective measurements of the compressor, multiband and limiter: distortion, pumping,
//! band-sum null and limiter overshoot. Numbers are printed (run with --nocapture).

use std::f64::consts::PI;

use voicechain_dsp::util::{allpass, db_to_lin, lowpass, Angle, Biquad};
use voicechain_dsp::compressor::CompressorOptions;
use voicechain_dsp::limiter::LimiterOptions;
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
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64 + phase).sin() as f32).collect()
}

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    sine_phase(freq, amp, 0.0, n)
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-15).log10()
}

fn run<M: Module>(m: &mut M, x: &mut [f32]) {
    for c in x.chunks_mut(128) {
        m.process(c);
    }
}

/// Complex amplitude of `freq` in `x` (exact when `x` holds whole cycles).
fn component(x: &[f32], freq: f64) -> (f64, f64) {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let ph = 2.0 * PI * freq * i as f64 / SR as f64;
        re += v as f64 * ph.cos();
        im += v as f64 * ph.sin();
    }
    let k = 2.0 / x.len() as f64;
    (re * k, im * k)
}

/// THD (harmonics 2..=20) and THD+N (everything but the fundamental), both in dB
/// relative to the fundamental. `x` must hold whole cycles of `freq`.
fn thd(x: &[f32], freq: f64) -> (f64, f64) {
    let (re, im) = component(x, freq);
    let fund = (re * re + im * im).sqrt();
    let mut h = 0.0;
    for k in 2..=20 {
        let f = freq * k as f64;
        if f < SR as f64 * 0.5 {
            let (a, b) = component(x, f);
            h += a * a + b * b;
        }
    }
    let mut res = 0.0;
    for (i, &v) in x.iter().enumerate() {
        let ph = 2.0 * PI * freq * i as f64 / SR as f64;
        let e = v as f64 - (re * ph.cos() + im * ph.sin());
        res += e * e;
    }
    let res_rms = (res / x.len() as f64).sqrt();
    (db(h.sqrt() / fund), db(res_rms / (fund / 2f64.sqrt())))
}

fn max_abs(x: &[f32]) -> f64 {
    x.iter().fold(0.0f64, |m, v| m.max(v.abs() as f64))
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0f64, 1.0f64);
    for k in 1..40 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// Peak of the band-limited waveform between samples: 8x Kaiser-windowed sinc
/// interpolation, 128 taps (flat within 0.01 dB to 20 kHz at 48 kHz).
fn true_peak(x: &[f32]) -> f64 {
    const UP: usize = 8;
    const HALF: isize = 64;
    let weights: Vec<Vec<f64>> = (1..UP)
        .map(|p| {
            let t = p as f64 / UP as f64;
            (-HALF + 1..=HALF)
                .map(|k| {
                    let d = k as f64 - t;
                    let r = (d / HALF as f64).clamp(-1.0, 1.0);
                    (PI * d).sin() / (PI * d) * bessel_i0(9.0 * (1.0 - r * r).sqrt()) / bessel_i0(9.0)
                })
                .collect()
        })
        .collect();
    let mut peak = max_abs(&x[HALF as usize..x.len() - HALF as usize]);
    // Only points with full support on both sides: a cut edge would read as a step.
    for n in HALF..x.len() as isize - HALF {
        for w in weights.iter() {
            let mut acc = 0.0f64;
            for (j, k) in (-HALF + 1..=HALF).enumerate() {
                let i = n + k;
                if i >= 0 && i < x.len() as isize {
                    acc += x[i as usize] as f64 * w[j];
                }
            }
            peak = peak.max(acc.abs());
        }
    }
    peak
}

#[test]
fn true_peak_meter_is_accurate() {
    for (f, ph) in [(12_000.0, PI / 4.0), (15_000.0, 0.3), (997.0, 0.1)] {
        let x = sine_phase(f, 0.5, ph, 4096);
        let tp = db(true_peak(&x[512..3584]) / 0.5);
        assert!(tp.abs() < 0.01, "{f} Hz reads {tp} dB");
    }
}

// ---------------------------------------------------------------- compressor

fn comp_params(threshold_db: f32, attack_ms: f32, release_ms: f32) -> CompressorParams {
    CompressorParams { threshold_db, ratio: 4.0, knee_db: 0.0, attack_ms, release_ms, makeup_db: 0.0, mix: 1.0 }
}

/// A -6 dBFS tone against a threshold 8 dB lower at 4:1: 6 dB of reduction.
fn comp_thd(freq: f64, attack_ms: f32, release_ms: f32) -> (f64, f64, f32) {
    let mut c = Compressor::new(SR);
    c.set_params(&comp_params(-14.0, attack_ms, release_ms));
    c.reset();
    let mut x = sine(freq, 0.5, SEC);
    run(&mut c, &mut x);
    let (h, hn) = thd(&x[SEC / 2..], freq);
    (h, hn, c.gain_reduction_db())
}

#[test]
fn compressor_distortion_at_6_db_reduction() {
    for (attack, release) in [(5.0, 120.0), (1.0, 30.0)] {
        for freq in [60.0, 100.0, 1000.0] {
            let (h, hn, gr) = comp_thd(freq, attack, release);
            eprintln!("compressor {attack}/{release} ms, {freq} Hz, gr {gr:.2} dB: THD {h:.1} dB, THD+N {hn:.1} dB");
            assert!(h.is_finite() && (gr - 6.0).abs() < 1.0);
        }
    }
}

/// A steady voice-like tone (harmonics of 150 Hz from 300 Hz up) with 80 Hz rumble
/// bursts on top; returns the swing of the gain reduction over the second half.
fn pumping(c: &mut Compressor) -> f32 {
    let n = 2 * SEC;
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (2..=16).map(|k| (2.0 * PI * 150.0 * k as f64 * t).sin() / k as f64).sum::<f64>() as f32 * 0.12
        })
        .collect();
    let rumble = sine(80.0, 0.35, n);
    for i in 0..n {
        if (i / 7200) % 2 == 0 {
            x[i] += rumble[i];
        }
    }
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for (i, chunk) in x.chunks_mut(16).enumerate() {
        c.process(chunk);
        if i * 16 >= n / 2 {
            let g = c.gain_reduction_db();
            lo = lo.min(g);
            hi = hi.max(g);
        }
    }
    hi - lo
}

fn pump_comp() -> Compressor {
    let mut c = Compressor::new(SR);
    c.set_params(&comp_params(-24.0, 5.0, 120.0));
    c.reset();
    c
}

#[test]
fn compressor_pumping_from_low_end() {
    let swing = pumping(&mut pump_comp());
    eprintln!("compressor pumping from 80 Hz bursts: gain swing {swing:.2} dB");
    assert!(swing.is_finite());
}

// ---------------------------------------------------------------- multiband

fn transparent_mb(bands: usize) -> MultibandParams {
    let mut p = MultibandParams { bands, crossovers_hz: default_crossovers(bands), ..MultibandParams::default() };
    for b in p.band.iter_mut() {
        b.threshold_db = 0.0;
        b.ratio = 1.0;
    }
    p
}

/// With no gain change the band sum is the input through one allpass per crossover:
/// the time-domain null against that reference is deep and the magnitude is flat.
#[test]
fn multiband_band_sum_nulls_against_the_allpass_chain() {
    for bands in MB_MIN_BANDS..=MB_MAX_BANDS {
        let p = transparent_mb(bands);
        let mut m = Multiband::new(SR);
        m.set_params(&p);
        m.reset();
        let x = noise(SEC, 0.3, 5);
        let mut y = x.clone();
        run(&mut m, &mut y);
        let mut aps: Vec<Biquad> = p.crossovers_hz[..bands - 1]
            .iter()
            .map(|&f| Biquad::new(allpass(Angle::new(SR, f), std::f32::consts::FRAC_1_SQRT_2)))
            .collect();
        let reference: Vec<f32> = x.iter().map(|&v| aps.iter_mut().fold(v, |s, f| f.tick(s))).collect();
        let (mut err, mut sig) = (0.0f64, 0.0f64);
        for (a, b) in y.iter().zip(&reference) {
            err += ((a - b) as f64).powi(2);
            sig += (*b as f64).powi(2);
        }
        let null = 10.0 * (err / sig).log10();
        let mut worst = 0.0f64;
        let mut f = 20.0f64;
        while f < 20_000.0 {
            let mut m = Multiband::new(SR);
            m.set_params(&p);
            m.reset();
            let cycles = (f * 0.25).ceil();
            let len = (cycles * SR as f64 / f).round() as usize;
            let mut t = sine(f, 0.1, SEC / 2 + len);
            run(&mut m, &mut t);
            let tail = &t[SEC / 2..];
            let (re, im) = component(tail, f);
            let g = db((re * re + im * im).sqrt() / 0.1);
            worst = worst.max(g.abs());
            f *= 1.25;
        }
        eprintln!("multiband {bands} bands: null vs allpass chain {null:.1} dB, worst magnitude deviation {worst:.4} dB");
        assert!(null < -80.0, "{bands} bands: null only {null} dB");
        assert!(worst < 0.05, "{bands} bands: magnitude off by {worst} dB");
    }
}

// ---------------------------------------------------------------- limiter

fn limiter(la: Lookahead) -> Limiter {
    let mut l = Limiter::new(SR);
    l.set_params(&LimiterParams { ceiling_db: -1.0, release_ms: 50.0, lookahead: la });
    l.reset();
    l
}

struct LimReport {
    thdn_1k: f64,
    thdn_100: f64,
    sample_over: f64,
    /// True-peak overshoot: sudden bursts, an fs/4 tone sampled off its peaks, noise bursts.
    tp_burst: f64,
    tp_quarter: f64,
    tp_noise: f64,
}

/// Overshoot of `x` over the -1 dBFS ceiling in dB (sample peak, true peak).
fn overshoot(x: &[f32]) -> (f64, f64) {
    let c = db_to_lin(-1.0) as f64;
    (db(max_abs(x) / c), db(true_peak(x) / c))
}

/// Band-limits a test signal to 16 kHz, as a microphone chain does, so the true-peak
/// numbers are about the limiter and not about content at Nyquist.
fn band_limit(x: &mut [f32]) {
    let c = lowpass(Angle::new(SR, 16_000.0), std::f32::consts::FRAC_1_SQRT_2);
    let (mut f0, mut f1) = (Biquad::new(c), Biquad::new(c));
    for v in x.iter_mut() {
        *v = f1.tick(f0.tick(*v));
    }
}

fn limiter_report(make: impl Fn() -> Limiter) -> LimReport {
    let thdn = |freq: f64| {
        let mut l = make();
        let mut x = sine(freq, 2.0 * db_to_lin(-1.0), SEC);
        run(&mut l, &mut x);
        thd(&x[SEC / 2..], freq).1
    };
    let mut sample_over = f64::MIN;
    let mut note = |x: &[f32], tp: &mut f64| {
        let (s, t) = overshoot(x);
        sample_over = sample_over.max(s);
        *tp = tp.max(t);
    };
    let (mut tp_burst, mut tp_quarter, mut tp_noise) = (f64::MIN, f64::MIN, f64::MIN);
    for k in 0..4 {
        let mut l = make();
        let mut x = vec![0.0f32; SEC / 4];
        let burst = sine_phase(1000.0 + 37.0 * k as f64, 4.0, 0.7 * k as f64, SEC / 8);
        x[SEC / 8..].copy_from_slice(&burst);
        band_limit(&mut x);
        run(&mut l, &mut x);
        note(&x, &mut tp_burst);
    }
    let mut l = make();
    let mut x = sine_phase(12_000.0, 1.0, PI / 4.0, SEC / 4);
    run(&mut l, &mut x);
    note(&x[SEC / 8..], &mut tp_quarter);
    let mut l = make();
    let mut x = noise(SEC / 2, 4.0, 11);
    let burst = sine(200.0, 3.0, SEC / 2);
    for i in 0..x.len() {
        if (i / 4800) % 2 == 0 {
            x[i] = x[i] * 0.1 + burst[i];
        }
    }
    band_limit(&mut x);
    run(&mut l, &mut x);
    note(&x, &mut tp_noise);
    LimReport { thdn_1k: thdn(1000.0), thdn_100: thdn(100.0), sample_over, tp_burst, tp_quarter, tp_noise }
}

fn print_report(name: &str, r: &LimReport) {
    eprintln!(
        "limiter {name}: THD+N 1 kHz {:.1} dB, 100 Hz {:.1} dB; over ceiling: sample {:+.2} dB, true peak bursts {:+.2} / fs/4 {:+.2} / noise {:+.2} dB",
        r.thdn_1k, r.thdn_100, r.sample_over, r.tp_burst, r.tp_quarter, r.tp_noise
    );
}

/// Speech stand-ins: a 150 Hz vowel (ten harmonics, phases aligned or scattered) and
/// noise with a 4 Hz syllable envelope. Used to see how much a detector change moves
/// the reduction on voice compared with the old detector.
fn voice_signals() -> [Vec<f32>; 3] {
    let n = 2 * SEC;
    let vowel = |scatter: bool| -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f64 / SR as f64;
                (1..=10)
                    .map(|k| {
                        let ph = if scatter { (k * k) as f64 * 1.3 } else { 0.0 };
                        (2.0 * PI * 150.0 * k as f64 * t + ph).sin() / k as f64
                    })
                    .sum::<f64>() as f32
                    * 0.15
            })
            .collect()
    };
    let mut syll = noise(n, 0.4, 3);
    for (i, v) in syll.iter_mut().enumerate() {
        let e = (PI * 4.0 * i as f64 / SR as f64).sin().abs() as f32;
        *v *= e * e;
    }
    band_limit(&mut syll);
    [vowel(false), vowel(true), syll]
}

/// Mean reduction (dB) over the second half, for the default compressor.
fn voice_gr(c: &mut Compressor, x: &[f32]) -> f32 {
    let mut y = x.to_vec();
    let (mut sum, mut cnt) = (0.0f32, 0);
    for (i, chunk) in y.chunks_mut(64).enumerate() {
        c.process(chunk);
        if i * 64 >= x.len() / 2 {
            sum += c.gain_reduction_db();
            cnt += 1;
        }
    }
    sum / cnt as f32
}

#[test]
fn compressor_reduction_on_voice() {
    let names = ["vowel", "vowel, scattered phases", "noise syllables"];
    for (name, x) in names.iter().zip(voice_signals().iter()) {
        let mut c = Compressor::new(SR);
        c.reset();
        let gr = voice_gr(&mut c, x);
        eprintln!("compressor defaults on {name}: mean reduction {gr:.2} dB");
        assert!(gr.is_finite());
    }
}

/// Old detector readings on the speech stand-ins (measured before the analytic-envelope
/// detector went in): the new detector must read voice the same.
const OLD_VOICE_GR: [f32; 3] = [3.35, 3.35, 3.82];

#[test]
fn new_detector_reads_voice_like_the_old_one() {
    for (x, old) in voice_signals().iter().zip(OLD_VOICE_GR) {
        let mut c = Compressor::new(SR);
        c.reset();
        let gr = voice_gr(&mut c, x);
        assert!((gr - old).abs() < 0.35, "reduction {gr} dB, was {old} dB");
    }
}

/// The detector now holds still between the peaks of a 60 Hz tone, so the gain does not
/// ripple: before, 1/30 ms at 60 Hz gave a THD of -50 dB.
#[test]
fn compressor_low_frequency_distortion_is_gone() {
    let (h, _, _) = comp_thd(60.0, 1.0, 30.0);
    assert!(h < -75.0, "THD at 60 Hz {h} dB");
    let (h, _, _) = comp_thd(60.0, 5.0, 120.0);
    assert!(h < -90.0, "THD at 60 Hz {h} dB");
}

#[test]
fn sidechain_high_pass_stops_low_end_pumping() {
    let off = pumping(&mut pump_comp());
    let mut last = off;
    for hz in [80.0, 100.0, 150.0] {
        let mut c = pump_comp();
        c.set_options(&CompressorOptions { sidechain_hpf_hz: hz, ..CompressorOptions::default() });
        let on = pumping(&mut c);
        eprintln!("compressor pumping from 80 Hz bursts: swing {off:.2} dB without the sidechain high-pass, {on:.2} dB with it at {hz} Hz");
        assert!(on < last, "{hz} Hz: swing {on} dB");
        last = on;
    }
    let mut c = pump_comp();
    c.set_options(&CompressorOptions { sidechain_hpf_hz: 100.0, ..CompressorOptions::default() });
    assert!(pumping(&mut c) < off * 0.6, "100 Hz");
}

/// Time back under 3 dB of reduction after a burst, for an auto-release amount.
fn recovery_ms(auto_release: f32, burst: usize) -> f32 {
    let mut c = Compressor::new(SR);
    c.set_params(&comp_params(-30.0, 1.0, 100.0));
    c.set_options(&CompressorOptions { auto_release, ..CompressorOptions::default() });
    c.reset();
    let mut x = sine(1000.0, 0.5, burst);
    run(&mut c, &mut x);
    let mut silence = [0.0f32; 16];
    let mut n = 0;
    while c.gain_reduction_db() > 3.0 {
        c.process(&mut silence);
        n += silence.len();
        assert!(n < 20 * SEC, "never recovered");
    }
    n as f32 * 1000.0 / SR
}

#[test]
fn auto_release_spreads_short_and_long_recovery() {
    let mut spreads = [0.0f32; 3];
    for (i, amount) in [0.0, 50.0, 100.0].into_iter().enumerate() {
        let short = recovery_ms(amount, SEC * 30 / 1000);
        let long = recovery_ms(amount, SEC * 3 / 2);
        spreads[i] = long / short;
        eprintln!("compressor auto release {amount}%: back under 3 dB after {short:.0} ms (30 ms burst), {long:.0} ms (1.5 s)");
    }
    assert!(spreads[0] < 1.2, "plain release depends on the program: {spreads:?}");
    assert!(spreads[1] > 3.0 && spreads[2] > spreads[1] * 1.5, "{spreads:?}");
}

#[test]
fn compressor_options_default_to_the_earlier_behaviour() {
    let d = CompressorOptions::default();
    assert_eq!(d.auto_release, 50.0);
    assert_eq!(d.sidechain_hpf_hz, 0.0);
    let mut c = Compressor::new(SR);
    c.set_options(&CompressorOptions { auto_release: f32::NAN, sidechain_hpf_hz: f32::INFINITY });
    assert_eq!(c.options(), CompressorOptions { auto_release: 50.0, sidechain_hpf_hz: 0.0 });
    c.set_options(&CompressorOptions { auto_release: 400.0, sidechain_hpf_hz: 5.0 });
    assert_eq!(c.options(), CompressorOptions { auto_release: 100.0, sidechain_hpf_hz: 20.0 });
}

fn limiter_with(la: Lookahead, o: LimiterOptions) -> Limiter {
    let mut l = limiter(la);
    l.set_options(&o);
    l.reset();
    l
}

#[test]
fn limiter_overshoot_and_distortion_table() {
    let hold = LimiterOptions { hold_ms: 10.0, ..LimiterOptions::default() };
    for la in [Lookahead::Off, Lookahead::HalfMs, Lookahead::OneMs, Lookahead::FiveMs] {
        let r = limiter_report(|| limiter(la));
        print_report(&format!("{la:?}"), &r);
        assert!(r.sample_over < 0.001, "{la:?}: sample peak over the ceiling by {} dB", r.sample_over);
        if la != Lookahead::Off {
            assert!(r.tp_burst.max(r.tp_quarter) < 0.05 && r.tp_noise < 0.2, "{la:?}: true peak over the ceiling");
        }
        let r = limiter_report(|| limiter_with(la, hold));
        print_report(&format!("{la:?} + hold 10 ms"), &r);
        assert!(r.thdn_100 < -60.0, "{la:?} with hold: THD+N at 100 Hz {} dB", r.thdn_100);
        let r = limiter_report(|| limiter_with(la, LimiterOptions { true_peak: false, ..LimiterOptions::default() }));
        print_report(&format!("{la:?}, sample peak only"), &r);
    }
    for o in [LimiterOptions { soft_clip: true, ..LimiterOptions::default() }, LimiterOptions { soft_clip: true, ..hold }] {
        let r = limiter_report(|| limiter_with(Lookahead::Off, o));
        print_report(&format!("Off + soft clip, hold {} ms", o.hold_ms), &r);
        assert!(r.sample_over < 0.001);
    }
}

// ---------------------------------------------------------------- multiband: link, upward

fn mb_bands(threshold_db: f32) -> MultibandParams {
    let mut p = MultibandParams::default();
    for b in p.band.iter_mut() {
        *b = MbBand { enabled: true, threshold_db, ratio: 4.0, attack_ms: 2.0, release_ms: 100.0, makeup_db: 0.0 };
    }
    p
}

/// A loud 2.5 kHz tone (band 3 of 4) next to quiet tones in bands 2 and 4.
fn mb_link_gr(link: f32) -> [f32; MB_MAX_BANDS] {
    let mut m = Multiband::new(SR);
    m.set_params(&MultibandParams { link, ..mb_bands(-30.0) });
    m.reset();
    let mut x = sine(2500.0, 0.5, SEC / 2);
    for (v, (a, b)) in x.iter_mut().zip(sine(500.0, 0.01, SEC / 2).iter().zip(sine(8000.0, 0.01, SEC / 2).iter())) {
        *v += a + b;
    }
    run(&mut m, &mut x);
    m.band_gain_reduction_db()
}

#[test]
fn linked_bands_share_the_reduction_of_a_loud_neighbour() {
    let free = mb_link_gr(0.0);
    let half = mb_link_gr(50.0);
    let full = mb_link_gr(100.0);
    eprintln!("multiband link 0 %: {free:.1?}; 50 %: {half:.1?}; 100 %: {full:.1?}");
    assert!(free[2] > 10.0 && free[1] < 1.0 && free[3] < 1.0, "{free:?}");
    for j in [1, 3] {
        assert!((half[j] - 0.5 * half[2]).abs() < 1.0, "band {j} at 50 %: {half:?}");
        assert!((full[j] - full[2]).abs() < 1.0, "band {j} at 100 %: {full:?}");
    }
    assert!(half[0] < 0.1, "link reaches only the next band: {half:?}");
}

fn level_db(x: &[f32]) -> f64 {
    db((x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt())
}

/// A quiet voice-range tone is lifted 2:1 below the upward threshold; noise in the pause
/// after it is not, because the boost only grows while the input is present.
fn upward_run(gate_db: f32) -> (f64, f64) {
    let mut m = Multiband::new(SR);
    let p = MultibandParams { upward_db: 14.0, upward_threshold_db: -30.0, upward_gate_db: gate_db, ..mb_bands(-10.0) };
    m.set_params(&p);
    m.reset();
    let tone = sine(450.0, db_to_lin(-45.0), SEC);
    let mut y = tone.clone();
    run(&mut m, &mut y);
    let lift = tone_gain(&y[SEC / 2..], &tone[SEC / 2..], 450.0);
    let pause = noise(SEC, db_to_lin(-72.0), 9);
    let mut z = pause.clone();
    run(&mut m, &mut z);
    (lift, level_db(&z[SEC / 2..]) - level_db(&pause[SEC / 2..]))
}

fn tone_gain(out: &[f32], inp: &[f32], freq: f64) -> f64 {
    let (a, b) = component(out, freq);
    let (c, d) = component(inp, freq);
    db((a * a + b * b).sqrt() / (c * c + d * d).sqrt())
}

#[test]
fn upward_compression_lifts_quiet_voice_but_not_the_pause() {
    let (lift, noise_lift) = upward_run(-60.0);
    let (_, ungated) = upward_run(-90.0);
    eprintln!("multiband upward 14 dB, threshold -30: -45 dBFS tone lifted {lift:+.1} dB; pause noise {noise_lift:+.1} dB (gate off: {ungated:+.1} dB)");
    assert!((lift - 7.5).abs() < 1.0, "lift {lift} dB");
    assert!(noise_lift < 1.0, "pause noise raised by {noise_lift} dB");
    assert!(ungated > 10.0, "without the gate the noise should rise: {ungated}");
}

#[test]
fn multiband_new_params_are_sanitized() {
    let mut m = Multiband::new(SR);
    let bad = MultibandParams { link: f32::NAN, upward_db: 99.0, upward_threshold_db: f32::INFINITY, upward_gate_db: -500.0, ..mb_bands(-20.0) };
    m.set_params(&bad);
    let p = m.params();
    assert_eq!((p.link, p.upward_db, p.upward_threshold_db, p.upward_gate_db), (0.0, 18.0, -40.0, -90.0));
    let mut x = noise(SEC / 4, 0.5, 4);
    run(&mut m, &mut x);
    assert!(x.iter().all(|v| v.is_finite()));
}

// ---------------------------------------------------------------- no allocation

struct Counting;

thread_local! {
    static ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        if ARMED.with(|a| a.get()) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        if ARMED.with(|a| a.get()) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    COUNT.with(|c| c.get())
}

/// Every new option, switched while audio runs, stays off the allocator.
#[test]
fn new_options_do_not_allocate_on_the_audio_thread() {
    let mut comp = Compressor::new(SR);
    let mut mb = Multiband::new(SR);
    let mut lim = Limiter::new(SR);
    let mut buf = noise(4096, 0.8, 21);
    let las = [Lookahead::Off, Lookahead::HalfMs, Lookahead::OneMs, Lookahead::FiveMs, Lookahead::SevenMs];
    let n = allocations(|| {
        for i in 0..60 {
            comp.set_options(&CompressorOptions { auto_release: (i * 17 % 101) as f32, sidechain_hpf_hz: [0.0, 100.0, 150.0][i % 3] });
            mb.set_params(&MultibandParams {
                link: (i * 13 % 101) as f32,
                upward_db: [0.0, 6.0, 14.0][i % 3],
                upward_gate_db: -50.0,
                bands: 4 + i % 3,
                ..mb_bands(-30.0)
            });
            lim.set_params(&LimiterParams { ceiling_db: -1.0, release_ms: 50.0, lookahead: las[i % las.len()] });
            lim.set_options(&LimiterOptions { true_peak: i % 2 == 0, hold_ms: [0.0, 10.0, 20.0][i % 3], soft_clip: i % 4 == 0 });
            let len = [1usize, 64, 97, 512, 4096][i % 5];
            comp.process(&mut buf[..len]);
            mb.process(&mut buf[..len]);
            lim.process(&mut buf[..len]);
        }
    });
    assert_eq!(n, 0, "allocations on the audio thread: {n}");
    assert!(buf.iter().all(|v| v.is_finite()));
}

// ---------------------------------------------------------------- CPU

fn ns_per_sample<M: Module>(m: &mut M) -> f64 {
    let mut x = noise(10 * SEC, 0.5, 77);
    let voice = sine(180.0, 0.3, 10 * SEC);
    for (i, v) in x.iter_mut().enumerate() {
        if (i / 9600) % 3 != 0 {
            *v += voice[i];
        }
    }
    let t = std::time::Instant::now();
    for chunk in x.chunks_mut(128) {
        m.process(std::hint::black_box(chunk));
    }
    let el = t.elapsed().as_secs_f64();
    std::hint::black_box(&x);
    el * 1e9 / x.len() as f64
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn cpu_cost_per_sample() {
    let mut c = Compressor::new(SR);
    let base = ns_per_sample(&mut c);
    c.set_options(&CompressorOptions { auto_release: 100.0, sidechain_hpf_hz: 100.0 });
    let hpf = ns_per_sample(&mut c);
    eprintln!("cpu compressor: {base:.1} ns/sample, with sidechain high-pass {hpf:.1}");
    let mut m = Multiband::new(SR);
    m.set_params(&MultibandParams { bands: 6, crossovers_hz: default_crossovers(6), ..mb_bands(-30.0) });
    let base = ns_per_sample(&mut m);
    m.set_params(&MultibandParams { bands: 6, crossovers_hz: default_crossovers(6), link: 50.0, upward_db: 12.0, upward_gate_db: -50.0, ..mb_bands(-30.0) });
    let full = ns_per_sample(&mut m);
    eprintln!("cpu multiband 6 bands: {base:.1} ns/sample, with link + upward {full:.1}");
    for la in [Lookahead::Off, Lookahead::OneMs, Lookahead::SevenMs] {
        let mut l = limiter(la);
        let tp = ns_per_sample(&mut l);
        let mut l = limiter_with(la, LimiterOptions { true_peak: false, ..LimiterOptions::default() });
        let sp = ns_per_sample(&mut l);
        eprintln!("cpu limiter {la:?}: {tp:.1} ns/sample with true peak, {sp:.1} without");
    }
    let mut l = limiter_with(Lookahead::Off, LimiterOptions { soft_clip: true, hold_ms: 10.0, ..LimiterOptions::default() });
    eprintln!("cpu limiter Off + soft clip + hold: {:.1} ns/sample", ns_per_sample(&mut l));
}
