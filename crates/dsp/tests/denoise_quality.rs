//! Objective quality of the noise reduction on a synthetic scene: speech-like harmonic
//! syllables with pitch glides and pauses, steady noise, a fan that gets 10 dB louder,
//! a long held vowel and keyboard-like clicks. Prints the numbers for the new denoiser
//! next to the previous one (kept below as `legacy`) and asserts the new one is not worse.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::PI;
use std::hint::black_box;
use std::time::{Duration, Instant};

use voicechain_dsp::util::{bandpass, Angle, Biquad};
use voicechain_dsp::{Denoise, DenoiseParams, Module, NrMode};

const SR: f32 = 48_000.0;
const SEC: usize = 48_000;
const LEN: usize = 14 * SEC;
const FRAME: usize = 480;
const FAN_STEP: usize = 8 * SEC;
const QUIET_END: usize = 11 * SEC;
const CLICKS_FROM: usize = 11 * SEC;

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    if ARMED.with(Cell::get) {
        COUNT.with(|c| c.set(c.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Allocations made by this thread inside `f` (the worker thread is not counted).
fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    COUNT.with(Cell::get)
}

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }

    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

struct Scene {
    speech: Vec<f32>,
    noise: Vec<f32>,
    /// Sample ranges of the syllables (with their release tails).
    syllables: Vec<(usize, usize)>,
    long_vowel: (usize, usize),
}

impl Scene {
    fn mix(&self) -> Vec<f32> {
        self.speech.iter().zip(&self.noise).map(|(s, n)| s + n).collect()
    }
}

fn one_pole_lp(x: &[f32], hz: f32) -> Vec<f32> {
    let c = 1.0 - (-2.0 * std::f32::consts::PI * hz / SR).exp();
    let mut s = 0.0;
    x.iter()
        .map(|v| {
            s += (v - s) * c;
            s
        })
        .collect()
}

fn add_syllable(speech: &mut [f32], r: &mut Lcg, start: usize, len: usize, level: f32) {
    let f0a = 105.0 + 60.0 * r.unit();
    let f0b = f0a * (0.75 + 0.5 * r.unit());
    let f1 = 450.0 + 350.0 * r.unit();
    let f2 = 1100.0 + 900.0 * r.unit();
    let formant = |f: f32| {
        let bump = |c: f32, w: f32| 1.0 / (1.0 + ((f - c) / w).powi(2));
        0.2 + bump(f1, 120.0) + 0.7 * bump(f2, 180.0) + 0.35 * bump(2700.0, 250.0)
    };
    let attack = (0.010 * SR) as usize;
    let release = (0.040 * SR) as usize;
    let mut phase = 0.0f64;
    for i in 0..len + release {
        let t = i as f32 / len as f32;
        let f0 = f0a + (f0b - f0a) * t.min(1.0);
        phase += 2.0 * PI * f0 as f64 / SR as f64;
        let env = if i < attack {
            0.5 - 0.5 * (std::f32::consts::PI * i as f32 / attack as f32).cos()
        } else if i < len {
            1.0
        } else {
            0.5 + 0.5 * (std::f32::consts::PI * (i - len) as f32 / release as f32).cos()
        };
        let mut v = 0.0f32;
        let mut k = 1;
        while (k as f32) * f0 < 7000.0 {
            let fk = k as f32 * f0;
            v += formant(fk) / (k as f32).powf(0.6) * ((k as f64 * phase).sin() as f32);
            k += 1;
        }
        if let Some(s) = speech.get_mut(start + i) {
            *s += v * env * level;
        }
    }
}

/// Syllables with random length, level and gaps between `from` and `to`.
fn fill(r: &mut Lcg, from: usize, to: usize, speech: &mut [f32], syllables: &mut Vec<(usize, usize)>) {
    let release = (0.040 * SR) as usize;
    let mut pos = from;
    loop {
        let len = ((0.12 + 0.23 * r.unit()) * SR) as usize;
        if pos + len + release >= to {
            break;
        }
        let level = 0.06 + 0.06 * r.unit();
        add_syllable(speech, r, pos, len, level);
        syllables.push((pos, pos + len + release));
        pos += len + release + ((0.15 + 0.45 * r.unit()) * SR) as usize;
    }
}

fn scene() -> Scene {
    let mut r = Lcg(12345);
    let white: Vec<f32> = (0..LEN).map(|_| r.next()).collect();
    let white2: Vec<f32> = (0..LEN).map(|_| r.next()).collect();
    let pink = one_pole_lp(&white, 900.0);
    let fan_lp = one_pole_lp(&white2, 250.0);

    let mut noise = vec![0.0f32; LEN];
    for i in 0..LEN {
        let t = i as f64 / SR as f64;
        let ramp = ((i as f32 - FAN_STEP as f32) / (0.2 * SR)).clamp(0.0, 1.0);
        let fan_gain = 1.0 + ramp * (3.162 - 1.0);
        let hum: f32 = (1..=4).map(|k| (2.0 * PI * 97.0 * k as f64 * t).sin() as f32 * 0.0025 / k as f32).sum();
        noise[i] = 0.002 * white[i] + 0.03 * pink[i] + fan_gain * (0.08 * fan_lp[i] + hum);
    }
    // Keyboard-like clicks: short bright bursts every 210 ms in the last part.
    let mut cr = Lcg(777);
    let mut at = CLICKS_FROM + SEC / 20;
    while at + 400 < LEN {
        let mut prev = 0.0;
        for j in 0..300 {
            let w = cr.next();
            noise[at + j] += (w - prev) * 0.08 * (-(j as f32) / 70.0).exp();
            prev = w;
        }
        at += (0.21 * SR) as usize;
    }

    let mut speech = vec![0.0f32; LEN];
    let mut syllables = Vec::new();
    let mut sr = Lcg(4242);
    let release = (0.040 * SR) as usize;
    let vowel_start = 5 * SEC;
    let vowel_len = 2 * SEC;
    fill(&mut sr, 5 * SEC / 2, vowel_start - SEC / 5, &mut speech, &mut syllables);
    add_syllable(&mut speech, &mut sr, vowel_start, vowel_len, 0.08);
    syllables.push((vowel_start, vowel_start + vowel_len + release));
    fill(&mut sr, vowel_start + vowel_len + SEC / 3, FAN_STEP - SEC / 5, &mut speech, &mut syllables);
    fill(&mut sr, QUIET_END, LEN, &mut speech, &mut syllables);
    Scene { speech, noise, syllables, long_vowel: (vowel_start, vowel_start + vowel_len) }
}

/// Third-octave-ish analysis bank (two cascaded band-passes per band), the same for every signal.
const AN_BANDS: usize = 22;

fn band_frames(x: &[f32]) -> Vec<[f64; AN_BANDS]> {
    let frames = x.len() / FRAME;
    let mut out = vec![[0.0f64; AN_BANDS]; frames];
    for b in 0..AN_BANDS {
        let f = 100.0 * 2f32.powf(b as f32 / 3.0);
        let c = bandpass(Angle::new(SR, f), 4.3);
        let (mut s1, mut s2) = (Biquad::new(c), Biquad::new(c));
        for (fi, chunk) in x[..frames * FRAME].chunks(FRAME).enumerate() {
            let mut e = 0.0f64;
            for &v in chunk {
                let y = s2.tick(s1.tick(v)) as f64;
                e += y * y;
            }
            out[fi][b] = e;
        }
    }
    out
}

fn energy(x: &[f32]) -> f64 {
    x.iter().map(|v| (*v as f64) * (*v as f64)).sum()
}

fn db(e: f64) -> f64 {
    10.0 * e.max(1e-30).log10()
}

#[derive(Debug, Default, Clone, Copy)]
struct Report {
    nr_pauses_db: f64,
    nr_fan_db: [f64; 6],
    nr_clicks_db: f64,
    speech_loss_db: f64,
    weak_speech_loss_db: f64,
    vowel_tail_loss_db: f64,
    onset_10ms_db: f64,
    onset_10ms_worst_db: f64,
    flicker_excess_db: f64,
}

fn in_speech(s: &Scene, i: usize, margin: usize) -> bool {
    s.syllables.iter().any(|&(a, b)| i + margin >= a && i < b + margin)
}

fn measure(s: &Scene, input: &[f32], output: &[f32]) -> Report {
    let mut r = Report::default();
    // Pauses (100 ms clear of any syllable), steady part: from 2 s until the fan step.
    let margin = SEC / 10;
    let pause = |from: usize, to: usize| {
        let (mut ei, mut eo) = (0.0, 0.0);
        for i in from..to {
            if !in_speech(s, i, margin) {
                ei += (input[i] as f64).powi(2);
                eo += (output[i] as f64).powi(2);
            }
        }
        db(ei) - db(eo)
    };
    r.nr_pauses_db = pause(2 * SEC, FAN_STEP);
    for (k, v) in r.nr_fan_db.iter_mut().enumerate() {
        let a = FAN_STEP + k * SEC / 2;
        *v = pause(a, a + SEC / 2);
    }
    r.nr_clicks_db = pause(CLICKS_FROM, LEN);

    // Speech cells: 10 ms frames fully inside a syllable body, band SNR from the separate parts.
    let (bs, bn, bi, bo) = (band_frames(&s.speech), band_frames(&s.noise), band_frames(input), band_frames(output));
    let (mut strong_i, mut strong_o, mut weak_i, mut weak_o, mut tail_i, mut tail_o) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let tail = (s.long_vowel.1 - SEC / 2, s.long_vowel.1);
    for f in 0..bs.len() {
        let (a, b) = (f * FRAME, f * FRAME + FRAME);
        let body = s.syllables.iter().any(|&(x, y)| a >= x + SEC / 50 && b + SEC / 20 <= y);
        if !body {
            continue;
        }
        let in_tail = a >= tail.0 && b <= tail.1;
        for k in 0..AN_BANDS {
            let snr = bs[f][k] / bn[f][k].max(1e-30);
            if snr >= 10.0 {
                strong_i += bi[f][k];
                strong_o += bo[f][k];
                if in_tail {
                    tail_i += bi[f][k];
                    tail_o += bo[f][k];
                }
            } else if snr >= 1.0 {
                weak_i += bi[f][k];
                weak_o += bo[f][k];
            }
        }
    }
    r.speech_loss_db = db(strong_i) - db(strong_o);
    r.weak_speech_loss_db = db(weak_i) - db(weak_o);
    r.vowel_tail_loss_db = db(tail_i) - db(tail_o);

    // First 10 ms of every syllable, broadband, against the clean speech (0 dB = kept).
    let n10 = SEC / 100;
    let mut sum = 0.0;
    let mut worst = f64::INFINITY;
    for &(a, _) in &s.syllables {
        let d = db(energy(&output[a..a + n10])) - db(energy(&s.speech[a..a + n10]));
        sum += d;
        worst = worst.min(d);
    }
    r.onset_10ms_db = sum / s.syllables.len() as f64;
    r.onset_10ms_worst_db = worst;

    // Musical-noise proxy: how much more the residue's band levels wobble than the input's,
    // in the steady noise before the first word (after a second of learning).
    let range = (3 * SEC / 2) / FRAME..(5 * SEC / 2) / FRAME;
    let wobble = |bands: &[[f64; AN_BANDS]]| {
        let mut acc = 0.0;
        for k in 0..AN_BANDS {
            let v: Vec<f64> = range.clone().map(|f| db(bands[f][k])).collect();
            let m = v.iter().sum::<f64>() / v.len() as f64;
            acc += (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        }
        acc / AN_BANDS as f64
    };
    r.flicker_excess_db = wobble(&bo) - wobble(&bi);
    r
}

fn onsets_db(s: &Scene, output: &[f32]) -> Vec<f64> {
    let n10 = SEC / 100;
    s.syllables.iter().map(|&(a, _)| db(energy(&output[a..a + n10]))).collect()
}

fn print(name: &str, r: &Report) {
    eprintln!(
        "{name:>8}: NR pauses {:5.1} dB | fan step NR per 0.5 s {:?} dB | NR with clicks {:4.1} dB",
        r.nr_pauses_db,
        r.nr_fan_db.map(|v| (v * 10.0).round() / 10.0),
        r.nr_clicks_db
    );
    eprintln!(
        "{name:>8}: speech loss strong {:4.2} dB, weak {:4.2} dB, vowel tail {:4.2} dB | onset 10 ms {:5.2} dB (worst {:5.2}) | flicker excess {:4.2} dB",
        r.speech_loss_db, r.weak_speech_loss_db, r.vowel_tail_loss_db, r.onset_10ms_db, r.onset_10ms_worst_db, r.flicker_excess_db
    );
}

fn run<M: Module>(m: &mut M, x: &mut [f32]) {
    for c in x.chunks_mut(128) {
        m.process(c);
    }
}

fn params(amount: f32) -> DenoiseParams {
    DenoiseParams { amount, sensitivity_db: 12.0, ..DenoiseParams::default() }
}

fn render<M: Module<Params = DenoiseParams>>(mut m: M, amount: f32, input: &[f32]) -> Vec<f32> {
    m.set_params(&params(amount));
    m.reset();
    let mut y = input.to_vec();
    run(&mut m, &mut y);
    y
}

fn ns_per_sample<M: Module<Params = DenoiseParams>>(mut m: M, input: &[f32]) -> f64 {
    m.set_params(&params(80.0));
    m.reset();
    let mut best = f64::INFINITY;
    for _ in 0..3 {
        let mut y = input[..10 * SEC].to_vec();
        let t = Instant::now();
        for c in y.chunks_mut(128) {
            m.process(black_box(c));
        }
        best = best.min(t.elapsed().as_secs_f64());
        black_box(&y);
    }
    best * 1e9 / (10 * SEC) as f64
}

/// The denoiser in `mode`, its output moved back by the mode's delay so it lines up with the input.
fn render_mode(mode: NrMode, amount: f32, input: &[f32]) -> (Vec<f32>, usize) {
    let mut d = Denoise::new(SR);
    d.set_params(&DenoiseParams { mode, ..params(amount) });
    d.reset();
    let mut y = input.to_vec();
    run(&mut d, &mut y);
    let lat = d.latency_samples();
    let mut out = y[lat..].to_vec();
    out.resize(input.len(), 0.0);
    (out, lat)
}

/// Each mode against the zero-delay one on the same scene: what the delay buys.
#[test]
fn denoise_modes_against_instant() {
    let s = scene();
    let x = s.mix();
    for amount in [60.0, 100.0] {
        eprintln!("amount {amount}:");
        let (y, _) = render_mode(NrMode::Instant, amount, &x);
        let base = measure(&s, &x, &y);
        print("0 ms", &base);
        let (y, lat) = render_mode(NrMode::Lookahead, amount, &x);
        let look = measure(&s, &x, &y);
        print(&format!("{:.1} ms", lat as f32 / SR * 1000.0), &look);
        // Look-ahead: the onsets keep their first 10 ms, nothing else gets worse.
        assert!(look.onset_10ms_db > base.onset_10ms_db + 6.0, "look-ahead onsets {look:?}");
        assert!(look.speech_loss_db < base.speech_loss_db + 0.2, "look-ahead speech {look:?}");
        assert!(look.vowel_tail_loss_db < base.vowel_tail_loss_db + 0.3, "look-ahead tail {look:?}");
        assert!(look.nr_pauses_db > base.nr_pauses_db - 1.0, "look-ahead pauses {look:?}");
        assert!(look.flicker_excess_db < base.flicker_excess_db + 0.1, "look-ahead flicker {look:?}");
        // Known price: clicks are no longer cut before the detector sees them.
        assert!(look.nr_clicks_db > base.nr_clicks_db - 14.0, "look-ahead clicks {look:?}");
        // Spectral modes: noise between the harmonics goes too, so speech keeps far more of itself.
        for mode in [NrMode::Clean, NrMode::Studio] {
            let (y, lat) = render_mode(mode, amount, &x);
            let r = measure(&s, &x, &y);
            print(&format!("{:.1} ms", lat as f32 / SR * 1000.0), &r);
            assert!(r.speech_loss_db < base.speech_loss_db * 0.6, "{mode:?} speech {r:?}");
            assert!(r.weak_speech_loss_db < base.weak_speech_loss_db, "{mode:?} weak speech {r:?}");
            assert!(r.vowel_tail_loss_db < base.vowel_tail_loss_db, "{mode:?} tail {r:?}");
            assert!(r.nr_pauses_db > base.nr_pauses_db, "{mode:?} pauses {r:?}");
            assert!(r.onset_10ms_db > base.onset_10ms_db + 6.0, "{mode:?} onsets {r:?}");
            assert!(r.flicker_excess_db < 0.3, "{mode:?} flicker {r:?}");
            let fan = |r: &Report| r.nr_fan_db.iter().sum::<f64>();
            assert!(fan(&r) > fan(&base) - 10.0, "{mode:?} fan step {r:?}");
            assert!(r.nr_clicks_db > base.nr_clicks_db - 10.0, "{mode:?} clicks {r:?}");
        }
    }
}

#[test]
fn denoise_quality_against_the_previous_version() {
    let s = scene();
    let x = s.mix();
    for amount in [60.0, 100.0] {
        eprintln!("amount {amount}:");
        let old = measure(&s, &x, &render(legacy::LegacyDenoise::new(SR), amount, &x));
        let new = measure(&s, &x, &render(Denoise::new(SR), amount, &x));
        print("old", &old);
        print("new", &new);
        // Speech keeps more of itself, onsets open sooner, the residue is steadier.
        assert!(new.speech_loss_db < old.speech_loss_db, "speech loss {new:?}");
        assert!(new.weak_speech_loss_db < old.weak_speech_loss_db, "weak speech loss {new:?}");
        assert!(new.vowel_tail_loss_db < old.vowel_tail_loss_db + 0.5, "held vowel {new:?}");
        assert!(new.onset_10ms_db > old.onset_10ms_db + 5.0, "onsets {new:?}");
        assert!(new.flicker_excess_db < old.flicker_excess_db.max(0.1), "flicker {new:?}");
        // Noise: about as deep in pauses, and a louder fan is learned sooner.
        assert!(new.nr_pauses_db > old.nr_pauses_db - 4.0, "pauses {new:?}");
        let fan = |r: &Report| r.nr_fan_db[3..5].iter().sum::<f64>() / 2.0;
        assert!(fan(&new) > fan(&old), "fan step {new:?}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn denoise_cpu_cost() {
    let x = scene().mix();
    let old = ns_per_sample(legacy::LegacyDenoise::new(SR), &x);
    let new = ns_per_sample(Denoise::new(SR), &x);
    eprintln!("cpu: old {old:.1} ns/sample, new {new:.1} ns/sample (realtime budget 20833)");
    assert!(new < 1500.0, "denoise costs {new} ns per sample");
}

/// Runs the scene with the neural hint at `speed` times real time (the worker needs wall
/// time). Returns the output, allocations on this (audio) thread and the share of blocks
/// that used fresh neural gains.
fn render_neural(x: &[f32], amount: f32, speed: f64) -> (Vec<f32>, usize, f64) {
    let mut d = Denoise::new(SR);
    d.set_params(&params(amount));
    d.set_ai_amount(100.0);
    d.reset();
    let mut y = x.to_vec();
    let (mut allocs, mut used, mut blocks) = (0, 0, 0);
    let t0 = Instant::now();
    for (k, c) in y.chunks_mut(FRAME).enumerate() {
        allocs += allocations(|| d.process(c));
        used += d.neural_active() as usize;
        blocks += 1;
        let due = Duration::from_secs_f64((k + 1) as f64 * FRAME as f64 / SR as f64 / speed);
        if let Some(wait) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(wait);
        }
    }
    (y, allocs, used as f64 / blocks as f64)
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn neural_hint_deepens_noise_but_spares_onsets() {
    fn is_send<T: Send>() {}
    is_send::<Denoise>();
    let s = scene();
    let x = s.mix();
    let classic = render(Denoise::new(SR), 100.0, &x);
    let (neural, allocs, used) = render_neural(&x, 100.0, 2.0);
    let (rc, rn) = (measure(&s, &x, &classic), measure(&s, &x, &neural));
    print("classic", &rc);
    print("neural", &rn);
    let worst = onsets_db(&s, &classic)
        .iter()
        .zip(onsets_db(&s, &neural))
        .map(|(c, n)| n - c)
        .fold(f64::INFINITY, f64::min);
    eprintln!("neural: fresh gains in {:.0} % of blocks, worst onset vs classic {worst:.2} dB", used * 100.0);
    assert_eq!(allocs, 0, "the audio thread allocated with the neural hint on");
    assert!(used > 0.5, "neural gains were fresh in only {:.0} % of blocks", used * 100.0);
    assert!(worst > -1.0, "an onset lost {worst} dB in its first 10 ms");
    // While the fan is louder than the learned noise, the hint cuts it deeper.
    let fan = |r: &Report| r.nr_fan_db[..3].iter().sum::<f64>();
    assert!(fan(&rn) >= fan(&rc), "fan step: neural {:?} vs classic {:?}", rn.nr_fan_db, rc.nr_fan_db);
}

/// The previous denoiser (minimum follower + smoothstep gain, 16 bands), kept as the baseline.
#[allow(dead_code)]
mod legacy {
    use voicechain_dsp::util::{
        clamp_or,
        bandpass, db_to_amp40, flush, high_shelf_amp, highpass, low_shelf_amp, lowpass, one_pole_coef,
        peaking_amp, power_to_db, Angle, Biquad, Coefs, Smoother,
    };
    use voicechain_dsp::{DenoiseParams, Module};

    const BANDS: usize = 16;
    const CTRL: usize = 16;
    const LOW_HZ: f32 = 80.0;
    const HIGH_HZ: f32 = 16_000.0;
    const DETECT_Q: f32 = 2.5;
    const CUT_Q: f32 = 2.0;
    const EDGE_Q: f32 = 0.7071;
    const MAX_REDUCTION_DB: f32 = 30.0;
    const SUB_WINDOWS: usize = 8;
    const SUB_WINDOW_MS: f32 = 200.0;
    const WARMUP_MS: f32 = 100.0;
    // The minimum of a smoothed noise power sits a few dB under its mean.
    const FLOOR_BIAS_DB: f32 = 3.0;
    const OPEN_MS: f32 = 3.0;
    const CLOSE_MS: f32 = 60.0;
    const FLOOR_FALL_MS: f32 = 30.0;
    const FLOOR_RISE_MS: f32 = 400.0;
    /// Once the minimum window has filled, the floor may climb at most this fast. A vowel,
    /// a sung note or a hum held longer than the window then stays above the floor for
    /// many seconds instead of being learned as noise after 1.6 s; a real rise in the
    /// noise is still followed, only gradually.
    const FLOOR_RISE_DB_PER_S: f32 = 3.0;
    const CAP_AFTER_ROTATIONS: usize = 2 * SUB_WINDOWS;
    const AMOUNT_GLIDE_MS: f32 = 50.0;
    const LEVEL_FLOOR_DB: f32 = -140.0;

    #[derive(Clone, Copy, PartialEq)]
    enum Shape {
        LowShelf,
        Peak,
        HighShelf,
    }

    #[derive(Clone, Copy)]
    struct Band {
        shape: Shape,
        cos: f64,
        alpha: f64,
        detector: Biquad,
        cut: Biquad,
        fast_coef: f32,
        slow_coef: f32,
        fast: f32,
        slow: f32,
        sub_min: f32,
        history: [f32; SUB_WINDOWS],
        floor_db: f32,
        floor_ready: bool,
        gain_db: f32,
    }

    impl Band {
        fn new(sample_rate: f32, index: usize) -> Self {
            let ratio = (HIGH_HZ / LOW_HZ).powf(1.0 / (BANDS - 1) as f32);
            let center = (LOW_HZ * ratio.powi(index as i32)).min(sample_rate * 0.45);
            let shape = if index == 0 {
                Shape::LowShelf
            } else if index == BANDS - 1 {
                Shape::HighShelf
            } else {
                Shape::Peak
            };
            let (detector, bandwidth, cut_freq, cut_q) = match shape {
                Shape::LowShelf => {
                    let edge = center * 1.4;
                    (lowpass(Angle::new(sample_rate, edge), EDGE_Q), edge, center * 1.2, EDGE_Q)
                }
                Shape::HighShelf => {
                    let edge = center / 1.4;
                    let bw = (sample_rate * 0.5 - edge).max(edge);
                    (highpass(Angle::new(sample_rate, edge), EDGE_Q), bw, center / 1.2, EDGE_Q)
                }
                Shape::Peak => (
                    bandpass(Angle::new(sample_rate, center), DETECT_Q),
                    center / DETECT_Q,
                    center,
                    CUT_Q,
                ),
            };
            let angle = Angle::new(sample_rate, cut_freq);
            // Narrow bands fluctuate more, so they average over longer windows.
            let fast_ms = (4000.0 / bandwidth).clamp(4.0, 80.0);
            let slow_ms = (16000.0 / bandwidth).clamp(20.0, 300.0);
            Band {
                shape,
                cos: angle.cos,
                alpha: angle.alpha(cut_q),
                detector: Biquad::new(detector),
                cut: Biquad::default(),
                fast_coef: one_pole_coef(fast_ms, sample_rate),
                slow_coef: one_pole_coef(slow_ms, sample_rate),
                fast: 0.0,
                slow: 0.0,
                sub_min: f32::INFINITY,
                history: [f32::INFINITY; SUB_WINDOWS],
                floor_db: 0.0,
                floor_ready: false,
                gain_db: 0.0,
            }
        }

        fn reset(&mut self) {
            self.detector.reset();
            self.cut.set(Coefs::IDENTITY);
            self.cut.reset();
            self.fast = 0.0;
            self.slow = 0.0;
            self.sub_min = f32::INFINITY;
            self.history = [f32::INFINITY; SUB_WINDOWS];
            self.floor_ready = false;
            self.gain_db = 0.0;
        }

        fn cut_coefs(&self) -> Coefs {
            let amp = db_to_amp40(self.gain_db);
            match self.shape {
                Shape::LowShelf => low_shelf_amp(self.cos, self.alpha, amp),
                Shape::Peak => peaking_amp(self.cos, self.alpha, amp),
                Shape::HighShelf => high_shelf_amp(self.cos, self.alpha, amp),
            }
        }
    }

    pub struct LegacyDenoise {
        params: DenoiseParams,
        bands: [Band; BANDS],
        amount: Smoother,
        open_coef: f32,
        close_coef: f32,
        fall_coef: f32,
        rise_coef: f32,
        rise_cap_db: f32,
        rotations: usize,
        ctrl_left: usize,
        sub_len: usize,
        sub_ticks: usize,
        history_pos: usize,
        warmup_len: usize,
        warmup: usize,
        active: bool,
        reduction_db: f32,
    }

    impl LegacyDenoise {
        pub fn new(sample_rate: f32) -> Self {
            let params = DenoiseParams::default();
            let mut d = Self {
                params,
                bands: std::array::from_fn(|i| Band::new(sample_rate, i)),
                amount: Smoother::new(params.amount),
                open_coef: 1.0,
                close_coef: 1.0,
                fall_coef: 1.0,
                rise_coef: 1.0,
                rise_cap_db: f32::INFINITY,
                rotations: 0,
                ctrl_left: CTRL,
                sub_len: 1,
                sub_ticks: 0,
                history_pos: 0,
                warmup_len: 1,
                warmup: 1,
                active: false,
                reduction_db: 0.0,
            };
            d.set_sample_rate(sample_rate);
            d
        }

        pub fn band_reduction_db(&self) -> [f32; BANDS] {
            std::array::from_fn(|i| -self.bands[i].gain_db)
        }

        fn control(&mut self) {
            let amount = self.amount.next();
            let max_red = amount * 0.01 * MAX_REDUCTION_DB;
            let sens = self.params.sensitivity_db;
            let (open, close, fall, rise) = (self.open_coef, self.close_coef, self.fall_coef, self.rise_coef);

            let warming = self.warmup > 0;
            let mut rotate = false;
            if warming {
                self.warmup -= 1;
            } else {
                self.sub_ticks += 1;
                if self.sub_ticks >= self.sub_len {
                    self.sub_ticks = 0;
                    rotate = true;
                }
            }
            let slot = self.history_pos;
            // The first window is biased low while the band averages settle, so the floor
            // keeps its quick rise until that part of the history has been replaced twice.
            let rise_cap = if self.rotations >= CAP_AFTER_ROTATIONS {
                self.rise_cap_db
            } else {
                f32::INFINITY
            };

            let mut active = false;
            let mut total = 0.0;
            for b in self.bands.iter_mut() {
                b.fast = flush(b.fast);
                b.slow = flush(b.slow);
                b.detector.flush();
                b.cut.flush();

                let want = if warming {
                    0.0
                } else {
                    let fast_db = power_to_db(b.fast).max(LEVEL_FLOOR_DB);
                    let slow_db = power_to_db(b.slow).max(LEVEL_FLOOR_DB);
                    b.sub_min = b.sub_min.min(slow_db);
                    let raw = b.history.iter().fold(b.sub_min, |m, &h| m.min(h));
                    let target = raw + FLOOR_BIAS_DB;
                    if b.floor_ready {
                        let d = target - b.floor_db;
                        b.floor_db += if d < 0.0 { d * fall } else { (d * rise).min(rise_cap) };
                    } else {
                        b.floor_db = target;
                        b.floor_ready = true;
                    }
                    if rotate {
                        b.history[slot] = b.sub_min;
                        b.sub_min = f32::INFINITY;
                    }
                    // Smoothstep from fully cut (snr 0) to fully open (snr = sensitivity): flat at
                    // both ends, so noise wobbling around the floor and speech wobbling above
                    // it barely move the gain, which is what keeps the residue free of chirps.
                    let u = ((fast_db - b.floor_db) / sens).clamp(0.0, 1.0);
                    let pass = u * u * (3.0 - 2.0 * u);
                    -max_red * (1.0 - pass)
                };

                if b.gain_db != want {
                    let d = want - b.gain_db;
                    let c = if d > 0.0 { open } else { close };
                    b.gain_db = if d.abs() < 1e-3 { want } else { b.gain_db + d * c };
                    let coefs = b.cut_coefs();
                    b.cut.set(coefs);
                }
                if b.gain_db != 0.0 {
                    active = true;
                }
                total += b.gain_db;
            }
            if rotate {
                self.history_pos = (self.history_pos + 1) % SUB_WINDOWS;
                if self.rotations < CAP_AFTER_ROTATIONS {
                    self.rotations += 1;
                }
            }
            if self.active && !active {
                for b in self.bands.iter_mut() {
                    b.cut.reset();
                }
            }
            self.active = active;
            self.reduction_db = -total / BANDS as f32;
        }
    }

    impl Module for LegacyDenoise {
        type Params = DenoiseParams;

        fn set_sample_rate(&mut self, sample_rate: f32) {
            let rate = sample_rate / CTRL as f32;
            self.bands = std::array::from_fn(|i| Band::new(sample_rate, i));
            self.amount.set_time(AMOUNT_GLIDE_MS, rate);
            self.open_coef = one_pole_coef(OPEN_MS, rate);
            self.close_coef = one_pole_coef(CLOSE_MS, rate);
            self.fall_coef = one_pole_coef(FLOOR_FALL_MS, rate);
            self.rise_coef = one_pole_coef(FLOOR_RISE_MS, rate);
            self.rise_cap_db = FLOOR_RISE_DB_PER_S / rate;
            self.sub_len = ((SUB_WINDOW_MS * 0.001 * rate) as usize).max(1);
            self.warmup_len = ((WARMUP_MS * 0.001 * rate) as usize).max(1);
            self.reset();
        }

        fn set_params(&mut self, p: &DenoiseParams) {
            self.params = DenoiseParams {
                amount: clamp_or(p.amount, 0.0, 100.0, 0.0),
                sensitivity_db: clamp_or(p.sensitivity_db, 3.0, 24.0, 12.0),
                ..DenoiseParams::default()
            };
            self.amount.set_target(self.params.amount);
        }

        fn params(&self) -> DenoiseParams {
            self.params
        }

        fn reset(&mut self) {
            for b in self.bands.iter_mut() {
                b.reset();
            }
            self.amount.snap();
            self.ctrl_left = CTRL;
            self.sub_ticks = 0;
            self.history_pos = 0;
            self.rotations = 0;
            self.warmup = self.warmup_len;
            self.active = false;
            self.reduction_db = 0.0;
        }

        fn process(&mut self, buf: &mut [f32]) {
            let mut i = 0;
            while i < buf.len() {
                let n = self.ctrl_left.min(buf.len() - i);
                let active = self.active;
                for x in buf[i..i + n].iter_mut() {
                    let input = *x;
                    let mut y = input;
                    for b in self.bands.iter_mut() {
                        let d = b.detector.tick(input);
                        let p = d * d;
                        b.fast += (p - b.fast) * b.fast_coef;
                        b.slow += (p - b.slow) * b.slow_coef;
                        if active {
                            y = b.cut.tick(y);
                        }
                    }
                    *x = y;
                }
                i += n;
                self.ctrl_left -= n;
                if self.ctrl_left == 0 {
                    self.ctrl_left = CTRL;
                    self.control();
                }
            }
        }

        fn gain_reduction_db(&self) -> f32 {
            self.reduction_db
        }
    }
}
