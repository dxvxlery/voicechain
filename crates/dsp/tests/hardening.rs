use voicechain_dsp::*;

const SR: f32 = 48_000.0;

fn voice_like() -> Vec<f32> {
    (0..SR as usize / 2)
        .map(|i| {
            let t = i as f32 / SR;
            0.3 * (2.0 * std::f32::consts::PI * 180.0 * t).sin() + 0.1 * (2.0 * std::f32::consts::PI * 5200.0 * t).sin()
        })
        .collect()
}

fn all_finite(buf: &[f32]) -> bool {
    buf.iter().all(|x| x.is_finite())
}

fn run<M: Module>(mut m: M, p: M::Params) -> Vec<f32> {
    m.set_params(&p);
    let mut buf = voice_like();
    m.process(&mut buf);
    buf
}

#[test]
fn hostile_params_never_poison_the_audio() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let out = run(
            Compressor::new(SR),
            CompressorParams {
                threshold_db: bad,
                ratio: bad,
                knee_db: bad,
                attack_ms: bad,
                release_ms: bad,
                makeup_db: bad,
                mix: bad,
            },
        );
        assert!(all_finite(&out), "compressor with {bad}");

        let out = run(
            Gate::new(SR),
            GateParams { threshold_db: bad, range_db: bad, attack_ms: bad, hold_ms: bad, release_ms: bad, hysteresis_db: bad, auto_threshold: true, auto_margin_db: bad },
        );
        assert!(all_finite(&out), "gate with {bad}");

        let out = run(
            DeEsser::new(SR),
            DeEsserParams {
                freq_hz: bad,
                threshold_db: bad,
                range_db: bad,
                width_oct: bad,
                shape: DeEssShape::Bell,
                attack_ms: bad,
                release_ms: bad,
                detect: DeEssDetect::Ratio,
                ratio_db: bad,
                auto_freq: true,
            },
        );
        assert!(all_finite(&out), "de-esser with {bad}");

        let out = run(Saturation::new(SR), SaturationParams { mode: SatMode::Tube, drive: bad, tone: bad, mix: bad });
        assert!(all_finite(&out), "saturation with {bad}");

        let out = run(Limiter::new(SR), LimiterParams { ceiling_db: bad, release_ms: bad, lookahead: Lookahead::OneMs });
        assert!(all_finite(&out), "limiter with {bad}");

        for mode in [NrMode::Instant, NrMode::Lookahead, NrMode::Clean, NrMode::Studio] {
            let mut d = Denoise::new(SR);
            d.set_params(&DenoiseParams { amount: bad, sensitivity_db: bad, mode });
            d.reset();
            let mut buf = voice_like();
            d.process(&mut buf);
            assert!(all_finite(&buf), "denoise {mode:?} with {bad}");
        }

        let band = EqBand { freq_hz: bad, gain_db: bad, q: bad };
        let out = run(Equalizer::new(SR), EqParams { bands: [band; 4], enabled: [true; 4], solo: None });
        assert!(all_finite(&out), "eq with {bad}");

        let out = run(HighPass::new(SR), HighPassParams { freq_hz: bad, slope: Slope::Db24 });
        assert!(all_finite(&out), "high-pass with {bad}");
    }
}

#[test]
fn chain_survives_nan_everywhere() {
    let mut p = ChainParams::default();
    p.input_gain_db = f32::NAN;
    p.output_gain_db = f32::INFINITY;
    p.compressor.threshold_db = f32::NAN;
    p.gate.threshold_db = f32::NAN;
    p.de_esser.freq_hz = f32::NAN;
    p.saturation.drive = f32::NAN;
    p.limiter.ceiling_db = f32::NAN;
    p.eq.bands[1].gain_db = f32::NAN;
    p.high_pass.freq_hz = f32::NAN;
    p.denoise.amount = f32::NAN;
    p.bypass = [false; STAGES];
    let mut chain = Chain::new(SR);
    chain.set_params(&p);
    let mut buf = voice_like();
    chain.process(&mut buf);
    assert!(all_finite(&buf));
    assert!(buf.iter().any(|x| x.abs() > 1e-4), "the voice must still come through");
}

#[test]
fn stage_numbers_match_their_position() {
    for (i, s) in Stage::ALL.iter().enumerate() {
        assert_eq!(*s as usize, i);
    }
}

#[test]
fn each_bypass_bit_drives_exactly_its_own_slot() {
    let mut chain = Chain::new(SR);
    for on in Stage::ALL {
        let mut p = ChainParams::default();
        p.bypass = [true; STAGES];
        p.bypass[on as usize] = false;
        chain.set_params(&p);
        for s in Stage::ALL {
            assert_eq!(chain.is_bypassed(s), s != on, "enabling {on:?} must touch only {on:?}, {s:?} differs");
        }
    }
}

#[test]
fn latency_follows_what_is_switched_on() {
    let mut chain = Chain::new(SR);
    let mut p = ChainParams::default();
    p.limiter.lookahead = Lookahead::SevenMs;
    p.bypass = [false; STAGES];
    chain.set_params(&p);
    chain.reset();
    let mut buf = vec![0.0f32; SR as usize / 50];
    chain.process(&mut buf);
    assert_eq!(chain.latency_samples(), 336, "a 7 ms look-ahead must show up as latency");
    // Everything but the limiter off: the look-ahead stays.
    p.bypass = [true; STAGES];
    p.bypass[Stage::Limiter as usize] = false;
    chain.set_params(&p);
    chain.process(&mut buf);
    assert_eq!(chain.latency_samples(), 336);
    // Limiter off: its delay leaves with it once the 10 ms switch is over.
    p.bypass = [true; STAGES];
    chain.set_params(&p);
    assert_eq!(chain.latency_samples(), 336, "the switch has not run yet");
    chain.process(&mut buf);
    assert_eq!(chain.latency_samples(), 0);
    p.bypass[Stage::Limiter as usize] = false;
    chain.set_params(&p);
    chain.process(&mut buf);
    assert_eq!(chain.latency_samples(), 336);
    // The denoiser's studio mode adds its frame, and the chain can compensate all of it.
    p.denoise.mode = NrMode::Studio;
    p.denoise.amount = 50.0;
    p.bypass[Stage::Denoise as usize] = false;
    chain.set_params(&p);
    chain.process(&mut buf);
    chain.process(&mut buf);
    assert_eq!(chain.latency_samples(), 336 + 1024, "studio denoise frame");
}
