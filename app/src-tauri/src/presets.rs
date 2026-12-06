//! User presets on disk. Built-in presets and validation live in `voicechain_chainstate`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use voicechain_chainstate::presets::{builtin_chain, builtin_module_values, builtin_names, check_scope};
use voicechain_chainstate::ChainState;

use crate::settings::data_dir;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetInfo {
    pub name: String,
    pub description: String,
    pub builtin: bool,
}

#[derive(Serialize, Deserialize)]
struct PresetFile {
    name: String,
    values: Value,
}

/// A preset file that could not be read: shown in the list so it does not vanish unnoticed.
struct Broken {
    name: String,
}

fn scope_dir(scope: &str) -> PathBuf {
    data_dir().join("presets").join(scope)
}

fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(64).collect();
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Дай пресету имя".into());
    }
    Ok(name)
}

fn file_for(scope: &str, name: &str) -> PathBuf {
    let stem: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '.') { '_' } else { c })
        .collect();
    scope_dir(scope).join(format!("{stem}.json"))
}

fn read_preset(path: &Path) -> Result<PresetFile, Broken> {
    let stem = || Broken { name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() };
    let text = fs::read_to_string(path).map_err(|_| stem())?;
    serde_json::from_str::<PresetFile>(&text).map_err(|_| stem())
}

fn user_presets(scope: &str) -> (Vec<PresetFile>, Vec<Broken>) {
    let Ok(dir) = fs::read_dir(scope_dir(scope)) else {
        return (Vec::new(), Vec::new());
    };
    let (mut ok, mut broken) = (Vec::new(), Vec::new());
    for e in dir.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "json") {
            match read_preset(&path) {
                Ok(p) => ok.push(p),
                Err(b) => broken.push(b),
            }
        }
    }
    ok.sort_by(|a: &PresetFile, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (ok, broken)
}

pub fn list(scope: &str) -> Result<Vec<PresetInfo>, String> {
    check_scope(scope)?;
    let builtin = builtin_names(scope);
    let mut out: Vec<PresetInfo> = builtin
        .iter()
        .map(|(n, d)| PresetInfo { name: n.clone(), description: d.clone(), builtin: true })
        .collect();
    let (user, broken) = user_presets(scope);
    for p in user {
        if !builtin.iter().any(|(n, _)| *n == p.name) {
            out.push(PresetInfo { name: p.name, description: "Свой пресет".into(), builtin: false });
        }
    }
    for b in broken {
        out.push(PresetInfo { name: b.name, description: "Файл пресета повреждён — не загрузится".into(), builtin: false });
    }
    Ok(out)
}

pub fn save(scope: &str, name: &str, chain: &ChainState) -> Result<Vec<PresetInfo>, String> {
    check_scope(scope)?;
    let name = clean_name(name)?;
    if builtin_names(scope).iter().any(|(n, _)| *n == name) {
        return Err(format!("«{name}» — имя встроенного пресета, выбери другое"));
    }
    let values = if scope == "chain" {
        serde_json::to_value(chain).map_err(|e| e.to_string())?
    } else {
        chain.module_values(scope)?
    };
    let path = file_for(scope, &name);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Не удалось создать папку пресетов: {e}"))?;
    }
    let body = serde_json::to_vec_pretty(&PresetFile { name, values }).map_err(|e| e.to_string())?;
    fs::write(&path, body).map_err(|e| format!("Не удалось сохранить пресет: {e}"))?;
    list(scope)
}

/// Loads a preset into `chain`. A chain preset whose values do not all pass validation is
/// refused with the list of what failed, instead of loading half of it.
pub fn load(scope: &str, name: &str, chain: &mut ChainState) -> Result<(), String> {
    check_scope(scope)?;
    let (user, broken) = user_presets(scope);
    if broken.iter().any(|b| b.name == name) && !user.iter().any(|p| p.name == name) {
        return Err(format!("Файл пресета «{name}» повреждён"));
    }
    let user = user.into_iter().find(|p| p.name == name);
    if scope == "chain" {
        let next = match user {
            Some(p) => {
                let raw = serde_json::from_value::<ChainState>(p.values).map_err(|e| format!("Пресет «{name}» повреждён: {e}"))?;
                let (clean, rejected) = raw.sanitize();
                if !rejected.is_empty() {
                    return Err(format!("Пресет «{name}» повреждён: {}", rejected.join("; ")));
                }
                clean
            }
            None => builtin_chain(name)?,
        };
        *chain = next;
        return Ok(());
    }
    let values = match user {
        Some(p) => p.values,
        None => builtin_module_values(scope, name).ok_or_else(|| format!("Нет пресета «{name}»"))?,
    };
    chain.apply_values(scope, &values)
}
