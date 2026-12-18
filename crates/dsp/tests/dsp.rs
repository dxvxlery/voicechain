use std::f64::consts::PI;
use std::hint::black_box;
use std::time::Instant;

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

fn sine_at(freq: f64, amp: f32, n: usize, sr: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (2.0 * PI * freq * i as f64 / sr as f64).sin() as f32)
        .collect()
}

fn sine(freq: f64, amp: f32, n: usize) -> Vec<f32> {
    sine_at(freq, amp, n, SR)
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

fn first_nonzero(x: &[f32]) -> Option<usize> {
    x.iter().position(|v| v.abs() > 1e-9)
}

fn argmax_abs(x: &[f32]) -> usize {
    let mut best = 0;
    for (i, v) in x.iter().enumerate() {
        if v.abs() > x[best].abs() {
            best = i;
        }
    }
    best
}

fn max_abs(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn high_pass_cuts_30hz_and_passes_1khz() {
    for slope in [Slope::Db12, Slope::Db18, Slope::Db24] {
        let mut h = HighPass::new(SR);
        h.set_params(&HighPassParams { freq_hz: 80.0, slope });
        h.reset();
        let mut low = sine(30.0, 1.0, 2 * SEC);
        run(&mut h, &mut low);
        let low_db = db(tone_amplitude(&low[SEC..], 30.0));

        h.reset();
        let mut mid = sine(1000.0, 1.0, 2 * SEC);
        run(&mut h, &mut mid);
        let mid_db = db(tone_amplitude(&mid[SEC..], 1000.0));

        eprintln!("hpf {slope:?}: 30 Hz {low_db:.1} dB, 1 kHz {mid_db:.2} dB");
        assert!(low_db < -15.0, "{slope:?}: 30 Hz only down {low_db} dB");
        assert!(mid_db.abs() < 0.5, "{slope:?}: 1 kHz changed by {mid_db} dB");
    }
}

#[test]
fn eq_is_bit_exact_flat_at_zero_gain() {
    let mut eq = Equalizer::new(SR);
    let x = noise(SEC / 10, 0.5, 1);
    let mut y = x.clone();
    run(&mut eq, &mut y);
    assert_eq!(x, y);
}

#[test]
fn eq_gain_change_does_not_click() {
    let mut eq = Equalizer::new(SR);
    let mut x = sine(1000.0, 0.25, SEC);
    for (i, c) in x.chunks_mut(128).enumerate() {
        if i == 50 {
            let mut p = EqParams::default();
            p.bands[2] = EqBand { freq_hz: 1000.0, gain_db: 12.0, q: 1.0 };
            eq.set_params(&p);
        }
        eq.process(c);
    }
    let max_step = x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let tail = db(tone_amplitude(&x[SEC / 2..], 1000.0) / 0.25);
    assert!(max_step < 0.2, "step {max_step}");
    assert!((tail - 12.0).abs() < 0.3, "gain {tail}");
}

fn check_zero_latency<M: Module>(name: &str, mut m: M) {
    assert_eq!(m.latency_samples(), 0, "{name}");
    let mut x = vec![0.0f32; 2048];
    x[0] = 0.5;
    m.process(&mut x);
    assert_eq!(first_nonzero(&x), Some(0), "{name}: response starts late");
    assert_eq!(argmax_abs(&x), 0, "{name}: response peaks late");
    assert!(x.iter().all(|v| v.is_finite()), "{name}");
}

#[test]
fn every_module_has_zero_latency() {
    check_zero_latency("gate", Gate::new(SR));
    check_zero_latency("denoise", Denoise::new(SR));
    check_zero_latency("high_pass", HighPass::new(SR));
    check_zero_latency("de_esser", DeEsser::new(SR));
    check_zero_latency("eq_flat", Equalizer::new(SR));
    let mut eq = Equalizer::new(SR);
    let mut p = EqParams::default();
    p.bands[1].gain_db = -4.0;
    p.bands[2].gain_db = 6.0;
    p.bands[3].gain_db = 3.0;
    eq.set_params(&p);
    eq.reset();
    check_zero_latency("eq_shaped", eq);
    check_zero_latency("compressor", Compressor::new(SR));
    // Saturation and the exciter run oversampled: a few samples of filter delay, see tests/aliasing.rs.
    check_zero_latency("limiter", Limiter::new(SR));
}

#[test]
fn limiter_lookahead_reports_its_latency() {
    for (la, expect) in [(Lookahead::HalfMs, 24), (Lookahead::OneMs, 48)] {
        let mut l = Limiter::new(SR);
        l.set_params(&LimiterParams { lookahead: la, ..LimiterParams::default() });
        assert_eq!(l.latency_samples(), expect);
        let mut x = vec![0.0f32; 512];
        x[0] = 0.5;
        l.process(&mut x);
        assert_eq!(argmax_abs(&x), expect);
        assert!((x[expect] - 0.5).abs() < 1e-6);
    }
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.limiter.lookahead = Lookahead::OneMs;
    c.set_params(&p);
    assert_eq!(c.latency_samples(), 48);
}

#[test]
fn denoise_reduces_stationary_noise() {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { amount: 100.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
    d.reset();
    let x = noise(5 * SEC, 0.01, 7);
    let mut y = x.clone();
    run(&mut d, &mut y);
    let tail = 4 * SEC..;
    let red = db(rms(&x[tail.clone()])) - db(rms(&y[tail]));
    eprintln!("denoise: white noise reduced by {red:.1} dB, meter {:.1} dB", d.gain_reduction_db());
    assert!(red >= 10.0, "only {red} dB");
}

#[test]
fn denoise_keeps_a_tone_above_the_noise() {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { amount: 100.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
    d.reset();
    let n = 4 * SEC;
    let mut x = noise(n, 0.01, 3);
    let tone = sine(1000.0, 0.3, n);
    for i in 3 * SEC..n {
        x[i] += tone[i];
    }
    run(&mut d, &mut x);
    let amp = tone_amplitude(&x[3 * SEC + SEC / 2..], 1000.0);
    let change = db(amp / 0.3);
    eprintln!("denoise: 1 kHz tone changed by {change:.2} dB");
    assert!(change.abs() < 1.5, "tone changed by {change} dB");
}

const NR_MODES: [NrMode; 4] = [NrMode::Instant, NrMode::Lookahead, NrMode::Clean, NrMode::Studio];

/// At amount 0 every mode passes the input through, only delayed by what it reports.
#[test]
fn denoise_modes_pass_through_at_zero_amount_with_their_latency() {
    for mode in NR_MODES {
        let mut d = Denoise::new(SR);
        d.set_params(&DenoiseParams { amount: 0.0, sensitivity_db: 12.0, mode });
        d.reset();
        let lat = d.latency_samples();
        let x = noise(SEC, 0.3, 11);
        let mut y = x.clone();
        run(&mut d, &mut y);
        let err: Vec<f32> = (lat..x.len()).map(|i| y[i] - x[i - lat]).collect();
        let err_db = db(rms(&err) / rms(&x));
        eprintln!("{mode:?}: latency {lat} samples ({:.1} ms), error {err_db:.1} dB", lat as f32 / SR * 1000.0);
        assert!(lat as f32 <= 0.025 * SR, "{mode:?}: latency {lat}");
        assert!(err_db < -80.0, "{mode:?}: does not pass through ({err_db:.1} dB)");
    }
}

/// Switching modes while running never clicks: the delay changes in a short fade through silence.
#[test]
fn denoise_mode_switch_is_click_free() {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { amount: 80.0, sensitivity_db: 12.0, mode: NrMode::Instant });
    d.reset();
    let n = 5 * SEC;
    let mut x = noise(n, 0.01, 5);
    let tone = sine(200.0, 0.3, n);
    for i in 0..n {
        x[i] += tone[i];
    }
    let mut worst = 0.0f32;
    let mut prev = 0.0f32;
    for (k, block) in x.chunks_mut(256).enumerate() {
        if k % 90 == 89 {
            let mode = NR_MODES[(k / 90 + 1) % NR_MODES.len()];
            d.set_params(&DenoiseParams { amount: 80.0, sensitivity_db: 12.0, mode });
        }
        d.process(block);
        for &v in block.iter() {
            assert!(v.is_finite());
            worst = worst.max((v - prev).abs());
            prev = v;
        }
    }
    eprintln!("mode switches: largest step between samples {worst:.4}");
    assert!(worst < 0.1, "a switch clicks: step {worst}");
}

#[test]
fn denoise_is_bit_exact_at_zero_amount() {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { amount: 0.0, sensitivity_db: 12.0, ..DenoiseParams::default() });
    d.reset();
    let x = noise(2 * SEC, 0.05, 9);
    let mut y = x.clone();
    run(&mut d, &mut y);
    assert_eq!(x, y);
}

#[test]
fn gate_closes_below_threshold_and_opens_above() {
    let p = GateParams { threshold_db: -40.0, range_db: 40.0, ..GateParams::default() };
    let mut g = Gate::new(SR);
    g.set_params(&p);
    g.reset();
    let x = noise(SEC, 0.001, 5);
    let mut y = x.clone();
    run(&mut g, &mut y);
    let red = db(rms(&x[SEC / 2..])) - db(rms(&y[SEC / 2..]));
    assert!(red > 35.0, "gate only reduced {red} dB");

    let mut g = Gate::new(SR);
    g.set_params(&p);
    g.reset();
    let mut s = sine(440.0, 0.316, SEC);
    run(&mut g, &mut s);
    let change = db(tone_amplitude(&s[SEC / 2..], 440.0) / 0.316);
    assert!(change.abs() < 0.5, "open gate changed level by {change} dB");
}

#[test]
fn compressor_static_gain_reduction() {
    let mut c = Compressor::new(SR);
    c.set_params(&CompressorParams {
        threshold_db: -18.0,
        ratio: 4.0,
        knee_db: 0.0,
        attack_ms: 1.0,
        release_ms: 200.0,
        makeup_db: 0.0,
        mix: 1.0,
    });
    c.reset();
    let mut x = sine(1000.0, 0.5, SEC);
    run(&mut c, &mut x);
    let expected = (db(0.5) + 18.0) * 0.75;
    let gr = c.gain_reduction_db();
    let out = db(tone_amplitude(&x[SEC / 2..], 1000.0));
    eprintln!("compressor: gr {gr:.2} dB (expected {expected:.2}), out {out:.2} dB");
    assert!((gr - expected).abs() < 0.6, "gr {gr} vs {expected}");
    assert!((out - (db(0.5) - expected)).abs() < 0.8, "out {out}");
}

#[test]
fn limiter_never_exceeds_ceiling() {
    for la in [Lookahead::Off, Lookahead::HalfMs, Lookahead::OneMs] {
        let mut l = Limiter::new(SR);
        l.set_params(&LimiterParams { ceiling_db: -1.0, release_ms: 50.0, lookahead: la });
        l.reset();
        let mut x = noise(SEC, 4.0, 11);
        let burst = sine(200.0, 3.0, SEC);
        for i in 0..SEC {
            if (i / 4800) % 2 == 0 {
                x[i] = x[i] * 0.1 + burst[i];
            }
        }
        run(&mut l, &mut x);
        let c = db_to_lin(-1.0);
        let peak = max_abs(&x);
        assert!(peak <= c * 1.000_01, "{la:?}: peak {peak} over ceiling {c}");
    }
}

fn harsh_params() -> ChainParams {
    let mut p = ChainParams::default();
    p.input_gain_db = 12.0;
    p.output_gain_db = 12.0;
    p.denoise.amount = 100.0;
    p.de_esser.range_db = 24.0;
    p.de_esser.threshold_db = -60.0;
    p.eq.bands[0].gain_db = 18.0;
    p.eq.bands[1] = EqBand { freq_hz: 300.0, gain_db: -24.0, q: 10.0 };
    p.eq.bands[2] = EqBand { freq_hz: 3000.0, gain_db: 24.0, q: 8.0 };
    p.eq.bands[3].gain_db = 18.0;
    p.compressor.ratio = 30.0;
    p.compressor.threshold_db = -60.0;
    p.compressor.makeup_db = 24.0;
    p.saturation = SaturationParams { mode: SatMode::Tube, drive: 100.0, tone: 1.0, mix: 1.0 };
    p.limiter.lookahead = Lookahead::OneMs;
    p
}

#[test]
fn chain_stays_finite_on_hostile_input() {
    for sr in [44_100.0f32, 48_000.0, 96_000.0] {
        for mode in [SatMode::Tape, SatMode::Tube, SatMode::Hard] {
            let mut c = Chain::new(sr);
            let mut p = harsh_params();
            p.saturation.mode = mode;
            c.set_params(&p);
            c.reset();
            let n = sr as usize;
            let mut signals: Vec<Vec<f32>> = vec![
                vec![0.0; n],
                (0..n).map(|i| if (i / 50) % 2 == 0 { 1.0 } else { -1.0 }).collect(),
                noise(n, 1.0, 13),
                sine_at(7000.0, 1.0, n, sr),
                (0..n).map(|i| if i % 997 == 0 { 1.0 } else { 0.0 }).collect(),
                vec![1e-30; n],
            ];
            let mut weird = noise(n, 0.5, 17);
            weird[100] = f32::NAN;
            weird[200] = f32::INFINITY;
            weird[300] = 1e30;
            signals.push(weird);
            for (k, s) in signals.iter_mut().enumerate() {
                for chunk in s.chunks_mut(97) {
                    c.process(chunk);
                }
                assert!(s.iter().all(|v| v.is_finite()), "sr {sr} {mode:?} signal {k}");
                let ceiling = db_to_lin(-1.0);
                assert!(max_abs(s) <= ceiling * 1.000_01, "sr {sr} {mode:?} signal {k}");
            }
            let m = c.meters();
            for g in m.gain_reduction_db.iter() {
                assert!(g.load().is_finite());
            }
        }
    }
}

#[test]
fn fully_bypassed_chain_is_transparent() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.bypass = [true; STAGES];
    c.set_params(&p);
    c.reset();
    let x = noise(SEC / 2, 0.3, 21);
    let mut y = x.clone();
    for chunk in y.chunks_mut(128) {
        c.process(chunk);
    }
    assert_eq!(x, y);
}

#[test]
fn bypassed_lookahead_limiter_adds_no_delay() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.bypass = [true; STAGES];
    p.limiter.lookahead = Lookahead::SevenMs;
    c.set_params(&p);
    c.reset();
    let x = noise(SEC / 4, 0.3, 41);
    let mut y = x.clone();
    for chunk in y.chunks_mut(100) {
        c.process(chunk);
    }
    assert_eq!(y, x);
    assert_eq!(c.latency_samples(), 0);
}

/// Switching the look-ahead limiter off and on again: the delay goes and comes back, each
/// time behind a 5 + 5 ms dip, and outside the dips the audio is exactly the input at the
/// path's current delay (nothing stale is replayed, nothing is skipped silently).
#[test]
fn limiter_bypass_toggle_changes_the_delay_behind_a_dip() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.bypass = [true; STAGES];
    p.bypass[Stage::Limiter as usize] = false;
    p.limiter.lookahead = Lookahead::OneMs;
    c.set_params(&p);
    c.reset();
    let x = noise(SEC, 0.3, 43);
    let mut y = x.clone();
    let (off_at, on_at, dip) = (40 * 128, 120 * 128, 2 * 240 + 2);
    for (i, chunk) in y.chunks_mut(128).enumerate() {
        if i * 128 == off_at || i * 128 == on_at {
            p.bypass[Stage::Limiter as usize] = i * 128 == off_at;
            c.set_params(&p);
        }
        c.process(chunk);
    }
    let check = |from: usize, to: usize, delay: usize| {
        let worst = (from..to).fold(0.0f32, |m, i| m.max((y[i] - x[i - delay]).abs()));
        assert!(worst < 1e-6, "samples {from}..{to} off by {worst} at delay {delay}");
    };
    check(48, off_at, 48);
    check(off_at + dip, on_at, 0);
    check(on_at + dip, SEC, 48);
    for (from, to) in [(off_at, off_at + dip), (on_at, on_at + dip)] {
        let mid = (from + to) / 2;
        assert!(y[mid - 2..mid + 2].iter().all(|v| v.abs() < 0.02), "no dip around {mid}");
        let max_step = y[from..to].windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(max_step < 0.7, "jump {max_step} inside the switch at {from}");
    }
}

#[test]
fn bypass_toggle_is_smooth() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.saturation = SaturationParams { mode: SatMode::Hard, drive: 100.0, tone: 0.0, mix: 1.0 };
    c.set_params(&p);
    c.reset();
    let mut x = sine(220.0, 0.1, SEC);
    for (i, chunk) in x.chunks_mut(128).enumerate() {
        if i == 100 {
            p.bypass[Stage::Saturation as usize] = true;
            p.bypass[Stage::Eq as usize] = true;
            c.set_params(&p);
        }
        if i == 200 {
            p.bypass = [false; STAGES];
            c.set_params(&p);
        }
        c.process(chunk);
    }
    let max_step = x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(max_step < 0.05, "step {max_step}");
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn full_chain_is_much_faster_than_realtime() {
    let mut c = Chain::new(SR);
    let mut p = ChainParams::default();
    p.denoise.amount = 80.0;
    p.eq.bands[1].gain_db = -3.0;
    p.eq.bands[2].gain_db = 3.0;
    p.limiter.lookahead = Lookahead::OneMs;
    c.set_params(&p);
    c.reset();
    let mut x = noise(10 * SEC, 0.05, 31);
    let voice = sine(180.0, 0.3, 10 * SEC);
    for i in 0..x.len() {
        if (i / 9600) % 3 != 0 {
            x[i] += voice[i];
        }
    }
    let t = Instant::now();
    for chunk in x.chunks_mut(128) {
        c.process(black_box(chunk));
    }
    let el = t.elapsed().as_secs_f64();
    black_box(&x);
    eprintln!("bench: 10 s of 48 kHz audio in {:.1} ms ({:.0}x realtime)", el * 1000.0, 10.0 / el);
    assert!(el < 0.2, "took {el} s");
}

#[test]
fn stage_order_runs_every_stage_once_and_the_limiter_last() {
    for tone in [false, true] {
        for nr in [false, true] {
            let order = stage_order(tone, nr);
            for s in Stage::ALL {
                assert_eq!(order.iter().filter(|&&o| o == s).count(), 1, "{s:?} in order({tone}, {nr})");
            }
            assert_eq!(order[STAGES - 1], Stage::Limiter);
            let pos = |s: Stage| order.iter().position(|&o| o == s).unwrap();
            assert_eq!(pos(Stage::Eq) > pos(Stage::Compressor), tone);
            assert_eq!(pos(Stage::Denoise) > pos(Stage::MultiSat), nr);
            assert!(nr || pos(Stage::Denoise) < pos(Stage::Gate), "the denoiser must hear ungated pauses");
        }
    }
}

#[test]
fn denoiser_reports_the_latency_the_window_shows() {
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        for mode in [NrMode::Instant, NrMode::Lookahead, NrMode::Clean, NrMode::Studio, NrMode::Neural] {
            let mut d = Denoise::new(sr);
            d.set_params(&DenoiseParams { amount: 50.0, sensitivity_db: 12.0, mode });
            d.reset();
            assert_eq!(d.latency_samples(), denoise_latency_samples(mode, sr), "{mode:?} at {sr}");
        }
    }
}
