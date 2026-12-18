//! The baritone podcast presets must add warmth (100–200 Hz) without adding box (250–450 Hz):
//! a synthetic baritone goes through the whole chain and the tone of the result is compared with
//! the input's, level-matched on the 500 Hz – 4 kHz middle of the voice.

use std::f64::consts::PI;

use voicechain_chainstate::presets::builtin_chain;
use voicechain_chainstate::{ChainState, Solo, MODULES};
use voicechain_dsp::Chain;

const RATE: f64 = 48_000.0;
const PRESETS: [&str; 4] =
    ["Подкаст · баритон тёплый", "Подкаст · баритон бархатный", "Подкаст · баритон у микрофона", "Подкаст · баритон ночной эфир"];

/// RBJ biquad, direct form I in f64.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn bandpass(f: f64, q: f64) -> Self {
        let w = 2.0 * PI * f / RATE;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self { b: [alpha / a0, 0.0, -alpha / a0], a: [-2.0 * w.cos() / a0, (1.0 - alpha) / a0], x: [0.0; 2], y: [0.0; 2] }
    }

    fn peak(f: f64, q: f64, db: f64) -> Self {
        let w = 2.0 * PI * f / RATE;
        let alpha = w.sin() / (2.0 * q);
        let a = 10f64.powf(db / 40.0);
        let a0 = 1.0 + alpha / a;
        Self {
            b: [(1.0 + alpha * a) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * a) / a0],
            a: [-2.0 * w.cos() / a0, (1.0 - alpha / a) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, v: f64) -> f64 {
        let y = self.b[0] * v + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [v, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Twelve seconds of a baritone-like voice at a sensible mic level (about −20 dBFS RMS while
/// talking): phrases of eight syllables with 0.4 s pauses between them, a pitch contour that falls
/// from ~135 to ~92 Hz over each phrase, voiced vowels with short near-silent gaps between
/// syllables, a −12 dB/oct glottal source and three vowel formant sets, over a −70 dBFS hiss.
/// `boom` adds the bloat of a voice too close to the mic (+dB at 170 and 320 Hz).
fn baritone(boom: f64) -> Vec<f32> {
    const SYL: f64 = 0.22;
    const PHRASE: f64 = 8.0 * SYL + 0.4;
    let n = (RATE * 12.0) as usize;
    // Three vowels (a, e, o), each a parallel bank of formant resonators with its own state.
    let table = [[700.0, 1220.0, 2600.0], [400.0, 1900.0, 2550.0], [500.0, 900.0, 2450.0]];
    let mut vowels: Vec<Vec<Biquad>> = table.iter().map(|fs| fs.iter().map(|&f| Biquad::bandpass(f, 6.0)).collect()).collect();
    let mut out = vec![0.0f32; n];
    let mut phase = 0.0f64;
    // Two one-pole lowpasses make the pulse train fall off like a voice source (~ −12 dB/oct).
    let (mut lp1, mut lp2) = (0.0f64, 0.0f64);
    let k = 1.0 - (-2.0 * PI * 300.0 / RATE).exp();
    let mut bloat = [Biquad::peak(170.0, 1.0, boom), Biquad::peak(320.0, 1.2, boom)];
    let mut noise = 0x1234_5678u32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE;
        let (p, tp) = ((t / PHRASE) as usize, t % PHRASE);
        let syl = (tp / SYL) as usize;
        let in_syl = (tp % SYL) / SYL;
        // The vowel takes the middle 75 % of a syllable; the rest is a near-silent consonant gap.
        let env = if syl >= 8 || !(0.1..0.85).contains(&in_syl) { 0.0 } else { (PI * (in_syl - 0.1) / 0.75).sin().powf(0.5) };
        // Stress: every third syllable is 4 dB louder.
        let env = env * if (syl + p) % 3 == 0 { 1.6 } else { 1.0 };
        let f0 = 135.0 - 43.0 * (tp / (8.0 * SYL)).min(1.0) + 6.0 * ((syl + 2 * p) % 4) as f64 + 2.0 * (2.0 * PI * 5.5 * t).sin();
        phase += f0 / RATE;
        let pulse = if phase >= 1.0 {
            phase -= 1.0;
            1.0
        } else {
            0.0
        };
        lp1 += k * (pulse - lp1);
        lp2 += k * (lp1 - lp2);
        let src = lp2 * 40.0;
        let y: f64 = vowels[(syl + p) % 3].iter_mut().map(|b| b.run(src) * 3.0).sum();
        let mut s = (src + y) * env;
        for b in bloat.iter_mut() {
            s = b.run(s);
        }
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = (noise as f64 / u32::MAX as f64 - 0.5) * 0.001;
        *o = (s * 0.5 + hiss) as f32;
    }
    out
}

/// Energy per band in dB, one-third-octave-ish band-passes at the given centres.
fn bands_db(x: &[f32], centres: &[f64]) -> Vec<f64> {
    centres
        .iter()
        .map(|&f| {
            let mut bp = Biquad::bandpass(f, 4.3);
            let e: f64 = x.iter().skip(RATE as usize).map(|&v| bp.run(v as f64).powi(2)).sum();
            10.0 * (e + 1e-20).log10()
        })
        .collect()
}

const WARM: [f64; 4] = [100.0, 125.0, 160.0, 200.0];
const BOX: [f64; 3] = [250.0, 315.0, 400.0];
/// The reference: the middle of the voice, where a baritone's lows do not dominate the mean.
const VOICE: [f64; 7] = [500.0, 800.0, 1250.0, 2000.0, 2500.0, 3150.0, 4000.0];

fn mean_db(d: &[f64]) -> f64 {
    10.0 * (d.iter().map(|v| 10f64.powf(v / 10.0)).sum::<f64>() / d.len() as f64).log10()
}

/// (warmth change, box change) in dB relative to the middle of the voice.
fn tone_change_of(state: &ChainState, input: &[f32]) -> (f64, f64) {
    let mut x = input.to_vec();
    let mut chain = Chain::new(RATE as f32);
    chain.set_params(&state.to_dsp(Solo::default()));
    chain.reset();
    for block in x.chunks_mut(128) {
        chain.process(block);
    }
    assert!(x.iter().all(|v| v.is_finite()), "NaN on the output");
    let rel = |s: &[f32], set: &[f64]| mean_db(&bands_db(s, set)) - mean_db(&bands_db(s, &VOICE));
    (rel(&x, &WARM) - rel(input, &WARM), rel(&x, &BOX) - rel(input, &BOX))
}

fn tone_change(name: &str, input: &[f32]) -> (f64, f64) {
    tone_change_of(&builtin_chain(name).unwrap(), input)
}

/// The preset with every module but `id` switched off.
fn only(state: &ChainState, id: &str) -> ChainState {
    let mut c = state.clone();
    for (other, _) in MODULES {
        if *other != id {
            c.set_enabled(other, false).unwrap();
        }
    }
    c
}

#[test]
fn baritone_presets_warm_the_lows_without_box() {
    let clean = baritone(0.0);
    let boomy = baritone(6.0);
    for name in PRESETS {
        let (warm, boxy) = tone_change(name, &clean);
        let (warm_b, boxy_b) = tone_change(name, &boomy);
        eprintln!("{name}: тепло {warm:+.2} дБ, бочка {boxy:+.2} дБ | гулкий вход: тепло {warm_b:+.2}, бочка {boxy_b:+.2}");
        assert!(warm > 0.5, "«{name}»: низ не теплее ({warm:+.2} дБ)");
        assert!(boxy < -0.5, "«{name}»: бочка не убрана ({boxy:+.2} дБ)");
        assert!(warm - boxy > 2.0, "«{name}»: тепло и бочка почти не разведены");
        // A boomy voice gets its box cut at least as hard as a clean one: the dynamic EQ works.
        assert!(boxy_b <= boxy + 0.3, "«{name}»: на гулком голосе бочка режется слабее ({boxy_b:+.2} против {boxy:+.2})");
    }
}

/// Noise reduction alone on a clean voice: a baritone's steady low harmonics are not noise, even
/// when the pauses between phrases are short (0.4 s).
#[test]
fn noise_reduction_keeps_a_baritones_lows() {
    let clean = baritone(0.0);
    for mode in ["instant", "fast", "clean", "studio"] {
        for amt in [35, 86] {
            let mut c = only(&ChainState::default(), "nr");
            c.apply_values("nr", &serde_json::json!({ "enabled": true, "amt": amt, "mode": mode })).unwrap();
            let (warm, boxy) = tone_change_of(&c, &clean);
            eprintln!("шумодав {mode} {amt} %: тепло {warm:+.2} дБ, бочка {boxy:+.2} дБ");
            assert!(warm > -0.6, "шумодав {mode} {amt} % съедает низ баритона ({warm:+.2} дБ)");
            assert!(boxy > -0.6, "шумодав {mode} {amt} % съедает 250–400 Гц ({boxy:+.2} дБ)");
        }
    }
}

/// Which module moves the tone how: `cargo test --test baritone_presets -- --ignored --nocapture`.
#[test]
#[ignore]
fn diag_per_module() {
    let clean = baritone(0.0);
    for name in PRESETS {
        let full = builtin_chain(name).unwrap();
        for (id, _) in MODULES {
            if full.enabled(id).unwrap() {
                let (warm, boxy) = tone_change_of(&only(&full, id), &clean);
                eprintln!("{name} / {id}: тепло {warm:+.2}, бочка {boxy:+.2}");
            }
        }
    }
}
