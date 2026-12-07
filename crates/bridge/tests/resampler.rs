use std::f64::consts::PI;
use voicechain_bridge::{ring, DriftResampler, RenderStats};

struct Sim {
    in_rate: u32,
    out_rate: u32,
    drift_ppm: f64,
    pblock: usize,
    cblock: usize,
    target: usize,
    seconds: f64,
    freq: f64,
    pause: Option<(f64, f64)>,
}

struct Run {
    out: Vec<f32>,
    stats: Vec<(f64, RenderStats)>,
}

fn run(s: &Sim) -> Run {
    let (mut p, mut c) = ring(s.target * 8 + s.pblock * 4);
    let mut rs = DriftResampler::new(s.in_rate, s.out_rate, s.target);
    let prate = s.in_rate as f64 * (1.0 + s.drift_ppm * 1e-6);
    let (mut tp, mut tc) = (0.0f64, 0.0f64);
    let mut phase = 0.0f64;
    let dph = 2.0 * PI * s.freq / s.in_rate as f64;
    let mut pbuf = vec![0.0f32; s.pblock];
    let mut cbuf = vec![0.0f32; s.cblock];
    let mut r = Run { out: Vec::new(), stats: Vec::new() };
    while tc < s.seconds {
        if tp <= tc {
            let paused = s.pause.is_some_and(|(a, b)| tp >= a && tp < b);
            if !paused {
                for v in pbuf.iter_mut() {
                    *v = (0.5 * phase.sin()) as f32;
                    phase = (phase + dph) % (2.0 * PI);
                }
                assert_eq!(p.push(&pbuf), s.pblock, "кольцо переполнено");
            }
            tp += s.pblock as f64 / prate;
        } else {
            let st = rs.render(&mut c, &mut cbuf);
            r.stats.push((tc, st));
            r.out.extend_from_slice(&cbuf);
            tc += s.cblock as f64 / s.out_rate as f64;
        }
    }
    r
}

fn goertzel(x: &[f32], f: f64, sr: f64) -> f64 {
    let k = 2.0 * (2.0 * PI * f / sr).cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s0 = v as f64 + k * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - k * s1 * s2
}

fn assert_finite(out: &[f32]) {
    assert!(out.iter().all(|v| v.is_finite()), "в выходе NaN или inf");
}

fn drift_case(ppm: f64) {
    let s = Sim {
        in_rate: 48000,
        out_rate: 48000,
        drift_ppm: ppm,
        pblock: 128,
        cblock: 96,
        target: 480,
        seconds: 60.0,
        freq: 440.0,
        pause: None,
    };
    let r = run(&s);
    assert_finite(&r.out);
    let (lo, hi) = (s.target / 2, s.target + s.target / 2);
    for (t, st) in r.stats.iter().filter(|(t, _)| *t >= 5.0) {
        assert!(!st.underrun, "underrun на {t:.2} с");
        assert!(st.fill >= lo && st.fill <= hi, "заполнение {} на {t:.2} с", st.fill);
    }
    let last = r.stats.last().unwrap().1;
    let expect = 1.0 + ppm * 1e-6;
    assert!((last.ratio - expect).abs() < 2e-4, "коэффициент {} вместо {expect}", last.ratio);
}

#[test]
fn holds_fill_when_source_clock_runs_fast() {
    drift_case(500.0);
}

#[test]
fn holds_fill_when_source_clock_runs_slow() {
    drift_case(-500.0);
}

#[test]
fn converts_48k_to_44k1_without_shifting_pitch() {
    let s = Sim {
        in_rate: 48000,
        out_rate: 44100,
        drift_ppm: 0.0,
        pblock: 480,
        cblock: 441,
        target: 960,
        seconds: 4.0,
        freq: 1000.0,
        pause: None,
    };
    let r = run(&s);
    assert_finite(&r.out);
    assert!(r.stats.iter().filter(|(t, _)| *t >= 2.0).all(|(_, st)| !st.underrun));
    let tail = &r.out[r.out.len() - 44100..];
    let rms = (tail.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
    assert!(rms > 0.3, "rms {rms}");
    let crossings = tail.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    assert!((998..=1002).contains(&crossings), "переходов через ноль: {crossings}");
    let wanted = goertzel(tail, 1000.0, 44100.0);
    let wrong = goertzel(tail, 1000.0 * 48000.0 / 44100.0, 44100.0);
    assert!(wanted > wrong * 100.0, "1 кГц {wanted}, сдвинутая {wrong}");
}

#[test]
fn recovers_softly_after_source_stalls() {
    let s = Sim {
        in_rate: 48000,
        out_rate: 48000,
        drift_ppm: 0.0,
        pblock: 128,
        cblock: 128,
        target: 480,
        seconds: 3.0,
        freq: 440.0,
        pause: Some((1.0, 1.1)),
    };
    let r = run(&s);
    assert_finite(&r.out);
    let underruns = r.stats.iter().filter(|(_, st)| st.underrun).count();
    assert!((1..=2).contains(&underruns), "underrun {underruns} раз");
    assert!(r.stats.iter().filter(|(t, _)| *t >= 1.5).all(|(_, st)| !st.underrun));
    let max_jump = r.out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(max_jump < 0.1, "скачок {max_jump} — щелчок");
}

#[test]
fn drops_backlog_after_a_burst() {
    let target = 480;
    let (mut p, mut c) = ring(8192);
    let mut rs = DriftResampler::new(48000, 48000, target);
    let burst: Vec<f32> = (0..target * 6)
        .map(|i| (0.5 * (2.0 * PI * 440.0 * i as f64 / 48000.0).sin()) as f32)
        .collect();
    assert_eq!(p.push(&burst), burst.len());
    let mut out = vec![0.0f32; 128];
    let first = rs.render(&mut c, &mut out);
    assert!(!first.underrun);
    assert_eq!(first.fill, target * 6);
    assert_finite(&out);
    assert!(out.last().unwrap().abs() < 0.01, "блок перед сбросом не затух");
    let second = rs.render(&mut c, &mut out);
    assert!(second.fill.abs_diff(target) <= 8, "заполнение {}", second.fill);
    assert_finite(&out);
}

#[test]
fn waits_for_target_before_starting() {
    let (mut p, mut c) = ring(4096);
    let mut rs = DriftResampler::new(48000, 48000, 480);
    p.push(&[0.5; 200]);
    let mut out = vec![1.0f32; 64];
    let st = rs.render(&mut c, &mut out);
    assert!(!st.underrun);
    assert!(out.iter().all(|v| *v == 0.0));
    assert_eq!(c.len(), 200);
}

/// Two clocks a few ppm apart sweep the fractional phase several times a second. The level of
/// the top end must not follow it: a cubic lost 1–5 dB at 18 kHz depending on the phase, and
/// the air of the voice audibly fluttered in the cable.
#[test]
fn top_end_keeps_its_level_under_drift() {
    let s = Sim {
        in_rate: 48000,
        out_rate: 48000,
        drift_ppm: 30.0,
        pblock: 128,
        cblock: 96,
        target: 480,
        seconds: 20.0,
        freq: 18000.0,
        pause: None,
    };
    let r = run(&s);
    assert_finite(&r.out);
    let tail = &r.out[r.out.len() - 48000 * 10..];
    let want = 0.5 / 2f64.sqrt();
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for w in tail.chunks_exact(480) {
        let rms = (w.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / w.len() as f64).sqrt();
        let db = 20.0 * (rms / want).log10();
        lo = lo.min(db);
        hi = hi.max(db);
    }
    assert!(lo > -0.3 && hi < 0.3, "18 кГц гуляет от {lo:.2} до {hi:.2} дБ");
}
