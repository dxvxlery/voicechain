use voicechain_analysis::{plan, Goals, Usage, VoiceProfiler, VoiceType};

const SR: f32 = 48_000.0;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

/// Пиковый биквад RBJ для «окраски» синтетического голоса резонансом.
struct Peak {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Peak {
    fn new(f: f32, q: f32, g: f32) -> Self {
        let a = 10f32.powf(g / 40.0);
        let w = 2.0 * std::f32::consts::PI * f / SR;
        let al = w.sin() / (2.0 * q);
        let a0 = 1.0 + al / a;
        Self {
            b: [(1.0 + al * a) / a0, -2.0 * w.cos() / a0, (1.0 - al * a) / a0],
            a: [-2.0 * w.cos() / a0, (1.0 - al / a) / a0],
            z: [0.0; 2],
        }
    }
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// ~24 с «чтения»: слоги 250 мс с плавающим тоном вокруг f0, паузы, шипящие, слабый шум.
fn synth_voice(f0: f32, resonance: Option<f32>) -> Vec<f32> {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut out = Vec::new();
    let mut phase = 0.0f32;
    let mut peak = resonance.map(|f| Peak::new(f, 8.0, 10.0));
    let mut hp_prev = 0.0f32;
    let syl = (0.25 * SR) as usize;
    for i in 0..96 {
        let kind = i % 8;
        for n in 0..syl {
            let t = n as f32 / syl as f32;
            let env = (std::f32::consts::PI * t).sin().powf(0.5);
            let noise = rng.next() * 0.0005;
            let x = match kind {
                7 => 0.0, // пауза
                5 => {
                    // «с»: белый шум через простой ФВЧ
                    let w = rng.next();
                    let y = w - hp_prev;
                    hp_prev = w;
                    y * 0.04 * env
                }
                _ => {
                    let glide = 1.0 + 0.12 * ((i as f32 * 1.7 + t * 2.0).sin());
                    let f = f0 * glide;
                    phase = (phase + f / SR).fract();
                    let mut v = 0.0;
                    let mut h = 1;
                    while (h as f32) * f < 7_000.0 {
                        v += (2.0 * std::f32::consts::PI * phase * h as f32).sin() / h as f32;
                        h += 1;
                    }
                    (v * 0.08 + rng.next() * 0.004) * env
                }
            };
            let x = match peak.as_mut() {
                Some(p) => p.tick(x),
                None => x,
            };
            out.push(x + noise);
        }
    }
    out
}

fn profile_of(samples: &[f32]) -> voicechain_analysis::VoiceProfile {
    let mut p = VoiceProfiler::new(SR as u32);
    for chunk in samples.chunks(480) {
        p.push(chunk);
    }
    p.profile().expect("профиль должен построиться")
}

#[test]
fn finds_pitch_and_voice_type() {
    let prof = profile_of(&synth_voice(112.0, None));
    assert!((prof.f0_hz - 112.0).abs() < 12.0, "f0 = {}", prof.f0_hz);
    assert_eq!(prof.voice_type, VoiceType::Baritone);
    assert!(prof.speech_seconds > 10.0, "речь {}", prof.speech_seconds);
    assert!(prof.noise_db < -55.0, "шум {}", prof.noise_db);
    assert!((4_000.0..=11_000.0).contains(&prof.sibilance_hz), "сибилянты {}", prof.sibilance_hz);
}

#[test]
fn finds_fixed_resonance() {
    let prof = profile_of(&synth_voice(115.0, Some(2_200.0)));
    let hit = prof.resonances.iter().any(|r| (r.freq_hz / 2_200.0).log2().abs() < 0.2);
    assert!(hit, "резонанс 2.2 кГц не найден: {:?}", prof.resonances);
}

#[test]
fn live_tracker_finds_resonance() {
    use voicechain_analysis::{LiveResonances, SpectrumAnalyzer};
    let x = synth_voice(115.0, Some(2_200.0));
    let mut sa = SpectrumAnalyzer::new(SR as u32, 4096, 140, 25.0, 19_000.0);
    let freqs = sa.bin_freqs().to_vec();
    let mut lr = LiveResonances::new(&freqs, 30.0, 4.0);
    for chunk in x.chunks(1600) {
        sa.push(chunk);
        lr.update(sa.bins_db());
    }
    let peaks = lr.peaks(6);
    assert!(peaks.iter().any(|p| (p.freq_hz / 2_200.0).log2().abs() < 0.2), "{peaks:?}");
    assert_eq!(lr.heat().len(), freqs.len());
}

#[test]
fn rejects_silence() {
    let mut p = VoiceProfiler::new(SR as u32);
    p.push(&vec![0.0; (SR * 12.0) as usize]);
    assert!(p.profile().is_err());
}

#[test]
fn radio_plan_is_sane() {
    let prof = profile_of(&synth_voice(110.0, Some(1_800.0)));
    let goals = Goals { usage: Usage::Radio, ..Goals::default() };
    let pl = plan(&prof, &goals);
    for (m, k, v) in &pl.params {
        assert!(v.is_finite(), "{m}.{k} = {v}");
    }
    let get = |m: &str, k: &str| pl.params.iter().find(|p| p.0 == m && p.1 == k).map(|p| p.2).unwrap();
    assert!((50.0..=120.0).contains(&get("hpf", "freq")));
    assert!((-50.0..=-6.0).contains(&get("comp", "thr")));
    assert!((0.0..=24.0).contains(&get("comp", "makeup")));
    for b in &pl.eq {
        assert!(b.g.abs() <= 7.0 && b.f > 20.0, "{b:?}");
    }
    assert_eq!(pl.target_db.len(), prof.grid_hz.len());
    assert_eq!(pl.predicted_db.len(), prof.grid_hz.len());
    assert!(pl.enabled.iter().any(|&(m, on)| m == "exc" && on));
    assert!(!pl.notes.is_empty());}
