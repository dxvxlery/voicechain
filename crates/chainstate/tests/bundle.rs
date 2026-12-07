use serde_json::{json, Value};
use voicechain_chainstate::bundle::{clean_name, free_name, parse, to_json, Entry};
use voicechain_chainstate::presets::builtin_chain;
use voicechain_chainstate::ChainState;

fn chain_entry(name: &str) -> Entry {
    Entry { scope: "chain".into(), name: name.into(), values: serde_json::to_value(builtin_chain("Стрим").unwrap()).unwrap() }
}

#[test]
fn a_written_bundle_reads_back_the_same() {
    let lim = Entry { scope: "lim".into(), name: "Мой лимитер".into(), values: json!({"ceil": -1.5, "rel": 60.0, "look": 1.0}) };
    let text = to_json(vec![chain_entry("Мой голос"), lim]);
    let p = parse(&text).unwrap();
    assert!(p.rejected.is_empty(), "{:?}", p.rejected);
    assert_eq!(p.ok.len(), 2);
    assert_eq!(p.ok[0], chain_entry("Мой голос"));
    assert_eq!((p.ok[1].scope.as_str(), p.ok[1].name.as_str()), ("lim", "Мой лимитер"));
    assert_eq!(p.ok[1].values["ceil"], json!(-1.5));
    assert!(p.ok[1].values.get("enabled").is_none(), "module presets never carry «enabled»");
}

#[test]
fn a_copied_user_preset_file_is_a_chain() {
    let file = json!({"name": "Из папки", "values": serde_json::to_value(ChainState::default()).unwrap()});
    let p = parse(&file.to_string()).unwrap();
    assert_eq!(p.ok.len(), 1);
    assert_eq!(p.ok[0].scope, "chain");
}

#[test]
fn bad_presets_are_listed_and_good_ones_still_import() {
    let text = json!({"format": "voicechain-presets", "version": 1, "presets": [
        {"scope": "lim", "name": "Хороший", "values": {"ceil": -1}},
        {"scope": "lim", "name": "Плохой", "values": {"ceil": "громко"}},
        {"scope": "nope", "name": "Чужой", "values": {}},
        {"scope": "chain", "name": "  ", "values": {}},
        {"name": "Без раздела", "values": {"ceil": -1}},
    ]})
    .to_string();
    let p = parse(&text).unwrap();
    assert_eq!(p.ok.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Хороший"]);
    assert_eq!(p.rejected.len(), 4, "{:?}", p.rejected);
    assert!(p.rejected[0].contains("Плохой"));
}

#[test]
fn foreign_and_future_files_are_refused() {
    assert!(parse("not json").is_err());
    assert!(parse("{\"a\": 1}").is_err());
    assert!(parse(&json!({"format": "other", "presets": []}).to_string()).is_err());
    assert!(parse(&json!({"format": "voicechain-presets", "version": 99, "presets": []}).to_string()).unwrap_err().contains("новой версией"));
    assert!(parse(&json!({"format": "voicechain-presets", "version": 1, "presets": []}).to_string()).is_err());
}

#[test]
fn a_byte_order_mark_does_not_break_the_file() {
    let text = format!("\u{feff}{}", to_json(vec![chain_entry("С BOM")]));
    assert_eq!(parse(&text).unwrap().ok.len(), 1);
}

#[test]
fn a_chain_is_stored_as_loading_would_see_it() {
    let mut v: Value = serde_json::to_value(ChainState::default()).unwrap();
    v["lim"]["ceil"] = json!(40.0);
    let p = parse(&json!({"name": "Слишком громко", "values": v.clone()}).to_string()).unwrap();
    assert!(p.ok[0].values["lim"]["ceil"].as_f64().unwrap() <= 0.0, "clamped the way loading clamps it");
    v["lim"]["ceil"] = json!("громко");
    let p = parse(&json!({"name": "Не число", "values": v}).to_string()).unwrap();
    assert!(p.ok.is_empty());
    assert_eq!(p.rejected.len(), 1);
}

#[test]
fn imported_names_never_shadow_others() {
    let builtin = vec!["Стрим".to_string()];
    let taken = vec!["Мой".to_string(), "Мой 2".to_string()];
    assert_eq!(free_name("Новый", &builtin, &taken), "Новый");
    assert_eq!(free_name("стрим", &builtin, &taken), "стрим 2");
    assert_eq!(free_name("Мой", &builtin, &taken), "Мой 3");
    let long = "я".repeat(64);
    let renamed = free_name(&long, &[], &[long.clone()]);
    assert_eq!(renamed.chars().count(), 64);
    assert!(renamed.ends_with(" 2"));
}

#[test]
fn names_are_trimmed_and_cut() {
    assert_eq!(clean_name("  Мой\u{7}голос  ").unwrap(), "Мойголос");
    assert!(clean_name(" \t ").is_err());
    assert_eq!(clean_name(&"a".repeat(100)).unwrap().len(), 64);
}
