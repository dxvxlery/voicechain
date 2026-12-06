use voicechain_analysis::{LoudnessMeter, SpectrumAnalyzer};

const SR: u32 = 48_000;

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn sine(freq: f32, amp: f32, secs: f32) -> Vec<f32> {
    let n = (SR as f32 * secs) as usize;
    (0..n)
        .map(|i| amp * (2.0 * std::f64::consts::PI * freq as f64 * i as f64 / SR as f64).sin() as f32)
        .collect()
}

fn pink(n: usize, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed);
    let mut b = [0.0f32; 7];
    (0..n)
        .map(|_| {
            let w = r.next();
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.1538520;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.0168980;
            let out = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
            b[6] = w * 0.115926;
            out * 0.1
        })
        .collect()
}

fn push_chunks<F: FnMut(&[f32])>(data: &[f32], mut f: F) {
    for c in data.chunks(480) {
        f(c);
    }
}

#[test]
fn bin_freqs_are_log_spaced_over_the_requested_range() {
    let sa = SpectrumAnalyzer::new(SR, 4096, 140, 25.0, 19_000.0);
    let f = sa.bin_freqs();
    assert_eq!(f.len(), 140);
    assert!((f[0] - 25.0).abs() < 0.5);
    assert!((f[139] - 19_000.0).abs() < 50.0);
    assert!(f.windows(2).all(|w| w[1] > w[0]));
}

#[test]
fn full_scale_sine_peaks_at_zero_db_in_its_bin() {
    let mut sa = SpectrumAnalyzer::new(SR, 4096, 140, 25.0, 19_000.0);
    push_chunks(&sine(1000.0, 1.0, 1.0), |c| sa.push(c));
    let freqs = sa.bin_freqs().to_vec();
    let bins = sa.bins_db();
    let (idx, &peak) = bins
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    assert!((freqs[idx] - 1000.0).abs() < 60.0, "peak at {} Hz", freqs[idx]);
    assert!(peak.abs() < 1.0, "peak {peak} dB");
}

#[test]
fn pink_noise_reads_roughly_flat() {
    let mut sa = SpectrumAnalyzer::new(SR, 8192, 140, 25.0, 19_000.0);
    push_chunks(&pink(SR as usize * 20, 7), |c| sa.push(c));
    let freqs = sa.bin_freqs().to_vec();
    let bins = sa.bins_db().to_vec();
    let pts: Vec<(f64, f64)> = freqs
        .iter()
        .zip(&bins)
        .filter(|(f, _)| (1000.0..=12_000.0).contains(*f))
        .map(|(&f, &d)| ((f as f64).log2(), d as f64))
        .collect();
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pts.iter().map(|p| p.1).sum::<f64>() / n;
    let slope = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>()
        / pts.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>();
    assert!(slope.abs() < 1.0, "slope {slope} dB/oct");
}

#[test]
fn silence_sits_on_the_floor() {
    let mut sa = SpectrumAnalyzer::new(SR, 2048, 64, 25.0, 19_000.0);
    sa.push(&vec![0.0; 8192]);
    assert!(sa.bins_db().iter().all(|&d| d == -120.0));
}

#[test]
fn spectrum_survives_non_finite_input() {
    let mut sa = SpectrumAnalyzer::new(SR, 2048, 64, 25.0, 19_000.0);
    let mut data = sine(440.0, 0.5, 0.2);
    data[100] = f32::NAN;
    data[200] = f32::INFINITY;
    sa.push(&data);
    assert!(sa.bins_db().iter().all(|d| d.is_finite()));
}

#[test]
fn sine_at_minus_20_dbfs_is_minus_23_lufs() {
    let mut lm = LoudnessMeter::new(SR);
    push_chunks(&sine(1000.0, 0.1, 3.5), |c| lm.push(c));
    let m = lm.momentary_lufs();
    let s = lm.short_term_lufs();
    assert!((m + 23.0).abs() < 0.5, "momentary {m}");
    assert!((s + 23.0).abs() < 0.5, "short-term {s}");
}

#[test]
fn loudness_floor_before_first_block_and_on_silence() {
    let mut lm = LoudnessMeter::new(SR);
    lm.push(&[0.5; 10]);
    assert_eq!(lm.momentary_lufs(), -120.0);
    let mut lm = LoudnessMeter::new(SR);
    lm.push(&vec![0.0; SR as usize]);
    assert_eq!(lm.momentary_lufs(), -120.0);
    assert_eq!(lm.short_term_lufs(), -120.0);
}
