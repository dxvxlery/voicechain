//! Preset files for sharing: one JSON file holds any number of chain and module presets.
//! Every preset in a file is checked the same way loading it would check it, so an imported
//! preset never fails later when the user picks it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chain::{is_module, ChainState};
use crate::presets::check_scope;

pub const FORMAT: &str = "voicechain-presets";
pub const VERSION: u32 = 1;
pub const NAME_MAX: usize = 64;

/// One preset: `scope` is "chain" or a module id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub scope: String,
    pub name: String,
    pub values: Value,
}

#[derive(Serialize, Deserialize)]
struct Bundle {
    format: String,
    version: u32,
    presets: Vec<Entry>,
}

/// What a file held: the presets that passed, with their values normalized, and a line for each
/// one that did not.
#[derive(Debug, Default)]
pub struct Parsed {
    pub ok: Vec<Entry>,
    pub rejected: Vec<String>,
}

/// A preset name as it is stored: trimmed, no control characters, at most [`NAME_MAX`] characters.
pub fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Дай пресету имя".into());
    }
    Ok(name)
}

pub fn to_json(presets: Vec<Entry>) -> String {
    let bundle = Bundle { format: FORMAT.into(), version: VERSION, presets };
    serde_json::to_string_pretty(&bundle).unwrap_or_default()
}

/// Reads a preset file: a bundle written by [`to_json`], a single `{scope, name, values}`, or a
/// user preset copied out of the presets folder (`{name, values}`, which only a whole chain can be).
pub fn parse(text: &str) -> Result<Parsed, String> {
    let raw: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "Это не файл пресетов VoiceChain: внутри не JSON".to_string())?;
    let entries: Vec<Value> = match raw.get("presets") {
        Some(Value::Array(list)) => {
            if raw.get("format").and_then(Value::as_str).is_some_and(|f| f != FORMAT) {
                return Err("Это не файл пресетов VoiceChain".into());
            }
            if raw.get("version").and_then(Value::as_u64).is_some_and(|v| v > VERSION as u64) {
                return Err("Файл сохранён более новой версией VoiceChain — обнови приложение".into());
            }
            list.clone()
        }
        _ if raw.get("values").is_some() => vec![raw],
        _ => return Err("Это не файл пресетов VoiceChain".into()),
    };
    let mut out = Parsed::default();
    for (i, e) in entries.iter().enumerate() {
        let label = e.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("пресет №{}", i + 1));
        match entry(e) {
            Ok(ok) => out.ok.push(ok),
            Err(why) => out.rejected.push(format!("«{label}»: {why}")),
        }
    }
    if out.ok.is_empty() && out.rejected.is_empty() {
        return Err("В файле нет пресетов".into());
    }
    Ok(out)
}

fn entry(e: &Value) -> Result<Entry, String> {
    let name = clean_name(e.get("name").and_then(Value::as_str).unwrap_or(""))?;
    let values = e.get("values").ok_or("нет значений")?;
    let scope = match e.get("scope").and_then(Value::as_str) {
        Some(s) => s.to_string(),
        None if looks_like_chain(values) => "chain".to_string(),
        None => return Err("непонятно, к какому модулю он относится".into()),
    };
    check_scope(&scope)?;
    let values = if scope == "chain" { chain_values(values)? } else { module_values(&scope, values)? };
    Ok(Entry { scope, name, values })
}

fn looks_like_chain(v: &Value) -> bool {
    v.as_object().is_some_and(|o| o.keys().any(|k| is_module(k)))
}

fn chain_values(v: &Value) -> Result<Value, String> {
    let raw: ChainState = serde_json::from_value(v.clone()).map_err(|e| format!("повреждён ({e})"))?;
    let (clean, rejected) = raw.sanitize();
    if !rejected.is_empty() {
        return Err(format!("повреждён ({})", rejected.join("; ")));
    }
    serde_json::to_value(clean).map_err(|e| e.to_string())
}

fn module_values(scope: &str, v: &Value) -> Result<Value, String> {
    let mut chain = ChainState::default();
    chain.apply_values(scope, v)?;
    chain.module_values(scope)
}

/// The name an imported preset gets: its own, unless a built-in preset already has it or a user
/// preset with other values does; then the first free «name 2», «name 3»…
pub fn free_name(wanted: &str, builtin: &[String], taken: &[String]) -> String {
    free_name_by(wanted, |n| name_in(n, builtin) || name_in(n, taken))
}

/// `name` is in `names`, case-blind: preset files live on a case-insensitive file system.
pub fn name_in(name: &str, names: &[String]) -> bool {
    let name = name.to_lowercase();
    names.iter().any(|b| b.to_lowercase() == name)
}

/// `wanted`, or the first «wanted 2», «wanted 3»… for which `busy` says no.
pub fn free_name_by(wanted: &str, busy: impl Fn(&str) -> bool) -> String {
    if !busy(wanted) {
        return wanted.to_string();
    }
    (2..)
        .map(|i| {
            let tail = format!(" {i}");
            let head: String = wanted.chars().take(NAME_MAX - tail.chars().count()).collect();
            format!("{}{tail}", head.trim_end())
        })
        .find(|n| !busy(n))
        .unwrap_or_else(|| wanted.to_string())
}
