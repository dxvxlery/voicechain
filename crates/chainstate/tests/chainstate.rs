use serde_json::{json, Value};
use voicechain_analysis::VoiceProfiler;
use voicechain_chainstate::presets::{builtin_chain, builtin_group, builtin_module, builtin_names};
use voicechain_chainstate::wizard::{build_report, GoalsDto};
use voicechain_chainstate::{module_ids, ChainState, MbDet, Solo, MODULES};
use voicechain_dsp::{ChainParams, Lookahead, MbDetector, Stage, STAGES};

#[test]
fn registry_covers_every_stage_once() {
    assert_eq!(MODULES.len(), STAGES);
    for s in Stage::ALL {
        let n = MODULES.iter().filter(|(_, st)| *st == s).count();
        assert_eq!(n, 1, "{s:?} must belong to exactly one module");
    }
}

#[test]
fn ui_defaults_match_dsp_defaults() {
    let dsp = ChainParams::default();
    let ui = ChainState::default();
    for &(id, stage) in MODULES {
        assert_eq!(ui.enabled(id).unwrap(), !dsp.bypass[stage as usize], "{id}: on/off by default differs from the DSP");
    }
}

#[test]
fn toggling_a_module_flips_exactly_its_bypass_bit() {
    for &(id, stage) in MODULES {
        let mut c = ChainState::default();
        let before = c.to_dsp(Solo::default()).bypass;
        let on = c.enabled(id).unwrap();
        c.set_enabled(id, !on).unwrap();
        let after = c.to_dsp(Solo::default()).bypass;
        for i in 0..STAGES {
            assert_eq!(before[i] != after[i], i == stage as usize, "toggling {id} touched stage {i}");
        }
    }
}

#[test]
fn module_values_round_trip_for_every_module() {
    let c = ChainState::default();
    for id in module_ids() {
        let v = c.module_values(id).unwrap();
        assert!(v.get("enabled").is_none());
        let mut d = ChainState::default();
        d.set_enabled(id, false).unwrap();
        d.apply_values(id, &v).unwrap();
        d.set_enabled(id, c.enabled(id).unwrap()).unwrap();
        assert_eq!(d, c, "{id}: values do not round-trip");
    }
    assert!(c.enabled("nope").is_err());
    assert!(c.module_values("nope").is_err());
}

#[test]
fn default_chain_sanitizes_to_itself() {
    let c = ChainState::default();
    assert_eq!(c.sanitize(), (c.clone(), vec![]));
}

#[test]
fn sanitize_clamps_and_reports_instead_of_dropping_silently() {
    let raw = json!({
        "gate": { "enabled": false, "thr": -500 },
        "mic": { "enabled": true, "model": "no-such-mic", "strength": 50 },
        "mb": { "count": 6, "xo": [100, 300, 900, 2700, 8100] },
        "post_tone": true,
    });
    let c: ChainState = serde_json::from_value(raw).unwrap();
    let (s, rejected) = c.sanitize();
    assert_eq!(s.gate.thr, -80.0);
    assert!(!s.gate.enabled);
    assert_eq!(s.mic.model, "none", "an unknown mic falls back to the default");
    assert_eq!(s.mic.strength, 50.0);
    assert!(s.mic.enabled);
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    assert!(rejected[0].starts_with("mic.model"));
    // `count` resets the crossovers, so it must be applied before `xo` whatever the key order.
    assert_eq!(s.mb.count, 6);
    assert_eq!(s.mb.xo, [100.0, 300.0, 900.0, 2700.0, 8100.0]);
    assert!(s.post_tone);
}

#[test]
fn a_rejected_value_leaves_the_module_untouched() {
    let mut c = ChainState::default();
    let before = c.clone();
    let bad = json!([{ "f": 100, "g": 1, "q": 1 }, { "f": 200, "g": 1, "q": 1 }, { "f": 300, "g": "x", "q": 1 }, { "f": 400, "g": 1, "q": 1 }]);
    assert!(c.set_param("eq", "bands", &bad).is_err());
    let bad_mb = json!([{ "thr": -10 }, { "thr": "loud" }]);
    assert!(c.set_param("mb", "bands", &bad_mb).is_err());
    assert!(c.apply_values("comp", &json!({ "thr": -30, "ratio": "max" })).is_err());
    assert_eq!(c, before);
}

#[test]
fn every_builtin_preset_is_valid() {
    for (name, _) in builtin_names("chain") {
        let c = builtin_chain(&name).unwrap_or_else(|e| panic!("{e}"));
        let (s, rejected) = c.sanitize();
        assert!(rejected.is_empty(), "«{name}»: {rejected:?}");
        assert_eq!(s, c, "«{name}» is out of range somewhere");
        assert!(builtin_group(&name).is_some(), "«{name}» is in no preset group");
    }
    assert!(builtin_chain("Нет такого").is_err());
    for id in module_ids() {
        for (name, _, values) in builtin_module(id) {
            let mut c = ChainState::default();
            c.apply_values(id, &values).unwrap_or_else(|e| panic!("{id} «{name}»: {e}"));
            assert_eq!(c.sanitize().0, c, "{id} «{name}» is out of range somewhere");
        }
    }
}

/// A module preset is stored exactly as written: no value of it is clamped or dropped on load.
#[test]
fn module_presets_load_exactly_as_written() {
    for id in module_ids() {
        for (name, _, values) in builtin_module(id) {
            let mut c = ChainState::default();
            c.apply_values(id, &values).unwrap();
            let got = c.module_values(id).unwrap();
            for (k, want) in values.as_object().unwrap() {
                let have = &got[k];
                match (want.as_f64(), have.as_f64()) {
                    (Some(w), Some(h)) => assert!((w - h).abs() < 1e-3, "{id} «{name}».{k}: {w} → {h}"),
                    _ if want.is_boolean() || want.is_string() => assert_eq!(want, have, "{id} «{name}».{k}"),
                    _ => {}
                }
            }
        }
        let names: Vec<_> = builtin_module(id).into_iter().map(|(n, _, _)| n).collect();
        let mut uniq = names.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), names.len(), "{id}: повтор имени пресета");
    }
}

#[test]
fn audition_preset_puts_tone_after_dynamics() {
    let c = builtin_chain("Радио-диктор (как в Audition)").unwrap();
    let p = c.to_dsp(Solo::default());
    assert!(p.tone_after_dynamics);
    assert!(!p.bypass[Stage::Multiband as usize]);
    assert!(p.bypass[Stage::Compressor as usize]);
    assert!(p.bypass[Stage::Saturation as usize], "в стойке Audition нет сатурации");
    assert!(p.bypass[Stage::Gate as usize], "в стойке Audition нет гейта");
    assert!(!p.bypass[Stage::Exciter as usize], "в Мастеринге Audition включён Exciter Tube");
    assert!(p.denoise_after_dynamics, "ANR в Audition стоит после компрессии");
    assert_eq!(p.multiband.detector, MbDetector::Rms);
    assert_eq!(p.limiter.lookahead, Lookahead::SevenMs);
    assert_eq!(p.de_esser.width_oct, 1.5);
    assert_eq!((p.de_esser.attack_ms, p.de_esser.release_ms), (100.0, 10.0), "медленная атака, как у DeEsser Audition");
    assert_eq!(c.mb.count, 4);
}

#[test]
fn audition_rack_keys_are_validated() {
    let mut c = ChainState::default();
    c.set_param("lim", "look", &json!(4.2)).unwrap();
    assert_eq!(c.lim.look, 5.0);
    c.set_param("lim", "look", &json!(30)).unwrap();
    assert_eq!(c.lim.look, 7.0);
    c.set_param("nr", "post", &json!(true)).unwrap();
    assert!(c.nr.post);
    assert!(c.set_param("nr", "post", &json!("yes")).is_err());
    c.set_param("mb", "det", &json!("rms")).unwrap();
    assert_eq!(c.mb.det, MbDet::Rms);
    assert!(c.set_param("mb", "det", &json!("loud")).is_err());
    c.set_param("deess", "width", &json!(9)).unwrap();
    assert_eq!(c.deess.width, 3.0);
    c.set_param("deess", "att", &json!(1000)).unwrap();
    assert_eq!(c.deess.att, 300.0);
    c.set_param("deess", "rel", &json!(1)).unwrap();
    assert_eq!(c.deess.rel, 5.0);
    c.set_param("deess", "range", &json!(-30)).unwrap();
    assert_eq!(c.deess.range, -24.0);
    let p = c.to_dsp(Solo::default());
    assert!(p.denoise_after_dynamics);
    assert_eq!(p.multiband.detector, MbDetector::Rms);
    assert_eq!(p.limiter.lookahead, Lookahead::SevenMs);
}

#[test]
fn solo_reaches_the_dsp_and_is_validated() {
    let c = ChainState::default();
    let mut solo = Solo::default();
    solo.set("eq", &json!(2)).unwrap();
    solo.set("mb", &json!(5)).unwrap();
    let p = c.to_dsp(solo);
    assert_eq!((p.eq.solo, p.multiband.solo), (Some(2), Some(5)));
    solo.set("eq", &Value::Null).unwrap();
    assert_eq!(c.to_dsp(solo).eq.solo, None);
    assert!(solo.set("eq", &json!(4)).is_err());
    assert!(solo.set("gate", &json!(0)).is_err());
}

fn synth_voice(f0: f32) -> Vec<f32> {
    let sr = 48_000.0f32;
    let mut seed = 1u32;
    let mut ph = 0.0f32;
    (0..(sr as usize * 20))
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
            let t = i as f32 / sr;
            let syl = (t * 4.0).fract();
            let on = (t * 0.5).fract() < 0.85 && syl < 0.8;
            let f = f0 * (1.0 + 0.1 * (t * 1.3).sin());
            ph = (ph + f / sr).fract();
            let v = if on { (ph * 2.0 - 1.0) * 0.1 * (std::f32::consts::PI * syl / 0.8).sin() } else { 0.0 };
            v + n * 0.001
        })
        .collect()
}

#[test]
fn every_questionnaire_answer_gives_a_valid_chain() {
    let usages = ["radio", "stream", "podcast", "voiceover", "vocal", "call"];
    let accent_sets = [
        json!({}),
        json!({ "deep": true, "warm": true }),
        json!({ "bright": true, "air": true }),
        json!({ "dense": true }),
        json!({ "natural": true }),
        json!({ "deep": true, "warm": true, "bright": true, "air": true, "dense": true, "natural": true }),
    ];
    let fix_sets = [
        json!({}),
        json!({ "noise": true, "boom": true, "sibilance": true, "resonance": true, "level": true, "breath": true }),
    ];
    for f0 in [110.0, 220.0] {
        let mut prof = VoiceProfiler::new(48_000);
        prof.push(&synth_voice(f0));
        let profile = prof.profile().expect("profile");
        for usage in usages {
            for accents in &accent_sets {
                for fixes in &fix_sets {
                    for (strength, mic) in [(0.0, "none"), (0.7, "sm7b"), (1.0, "laptop")] {
                        let dto: GoalsDto = serde_json::from_value(json!({
                            "usage": usage, "accents": accents, "fixes": fixes,
                            "strength": strength, "mic": mic, "room": "small",
                        }))
                        .unwrap();
                        let r = build_report(&profile, &dto, ChainState::default(), 48_000);
                        let case = format!("{f0} Гц, {usage}, {accents}, {fixes}, {strength}, {mic}");
                        assert!(r.rejected.is_empty(), "{case}: план пишет неверные ключи {:?}", r.rejected);
                        let (s, rejected) = r.chain.sanitize();
                        assert!(rejected.is_empty(), "{case}: {rejected:?}");
                        assert_eq!(s, r.chain, "{case}: цепочка вне диапазонов");
                        assert!(r.chain.lim.enabled, "{case}: лимитер всегда включён");
                    }
                }
            }
        }
    }
}

#[test]
fn exported_ranges_are_the_ones_validation_clamps_to() {
    let ranges = voicechain_chainstate::module_ranges();
    assert_eq!(ranges.len(), MODULES.len());
    for (id, rs) in ranges {
        for (key, lo, hi) in rs {
            let mut c = ChainState::default();
            c.set_param(id, key, &json!(hi + 1.0e6)).unwrap();
            assert_eq!(c.module_values(id).unwrap()[key], json!(hi), "{id}.{key} max");
            c.set_param(id, key, &json!(lo - 1.0e6)).unwrap();
            assert_eq!(c.module_values(id).unwrap()[key], json!(lo), "{id}.{key} min");
        }
    }
}

#[test]
fn a_module_that_does_not_parse_resets_alone() {
    let raw = json!({ "sat": { "enabled": true, "mode": "laser" }, "comp": { "enabled": true, "thr": -30.0 }, "post_tone": true });
    let (c, rejected) = ChainState::from_map_lenient(raw.as_object().unwrap());
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    assert!(rejected[0].starts_with("sat:"), "{rejected:?}");
    assert_eq!(c.sat, ChainState::default().sat);
    assert_eq!(c.comp.thr, -30.0);
    assert!(c.comp.enabled);
    assert!(c.post_tone);
}

/// The user-preset copy in docs/research loads without rejected values and plays the same
/// rack as the built-in preset.
#[test]
fn audition_user_preset_matches_the_builtin() {
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/research/audition-vox.chain-preset.json")).unwrap();
    let file: Value = serde_json::from_str(&raw).unwrap();
    let c: ChainState = serde_json::from_value(file["values"].clone()).unwrap();
    let (s, rejected) = c.sanitize();
    assert!(rejected.is_empty(), "{rejected:?}");
    let b = builtin_chain("Радио-диктор (как в Audition)").unwrap();
    let (u, bp) = (s.to_dsp(Solo::default()), b.to_dsp(Solo::default()));
    assert_eq!(u.bypass, bp.bypass);
    assert_eq!((u.tone_after_dynamics, u.denoise_after_dynamics), (bp.tone_after_dynamics, bp.denoise_after_dynamics));
    assert_eq!(u.eq, bp.eq);
    assert_eq!(u.multiband, bp.multiband);
    assert_eq!(u.de_esser, bp.de_esser);
    assert_eq!(u.limiter, bp.limiter);
    assert_eq!(u.denoise, bp.denoise);
    assert_eq!(u.exciter, bp.exciter);
}

#[test]
fn chain_presets_come_grouped() {
    let groups: Vec<&str> = builtin_names("chain").iter().map(|(n, _)| builtin_group(n).unwrap()).collect();
    let mut seen: Vec<&str> = Vec::new();
    for g in &groups {
        if seen.last() != Some(g) {
            assert!(!seen.contains(g), "group «{g}» is split in the list");
            seen.push(g);
        }
    }
    assert_eq!(builtin_group("Мой голос"), None);
}
