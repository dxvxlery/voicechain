//! User presets on disk. Built-in presets and validation live in `voicechain_chainstate`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use voicechain_chainstate::bundle::{self, clean_name, Entry};
use voicechain_chainstate::presets::{builtin_chain, builtin_group, builtin_module_values, builtin_names, check_scope};
use voicechain_chainstate::{module_ids, ChainState};

use super::settings::data_dir;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetInfo {
    pub name: String,
    pub description: String,
    pub builtin: bool,
    /// Group of a built-in chain preset (the preset menu shows them under it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<&'static str>,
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

fn file_for(scope: &str, name: &str) -> PathBuf {
    file_in(&scope_dir(scope), name)
}

/// Several names share one file: `<>:"/\|?*.` all become `_`, and Windows ignores case.
fn file_in(dir: &Path, name: &str) -> PathBuf {
    let stem: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '.') { '_' } else { c })
        .collect();
    dir.join(format!("{stem}.json"))
}

/// Refuses to write `name` over the file of another preset that maps to the same file name.
/// The same name overwrites; an unreadable file is replaced (it is listed under its file name).
fn check_free(path: &Path, name: &str) -> Result<(), String> {
    match read_preset(path) {
        Ok(p) if p.name != name => Err(format!("Имя конфликтует с пресетом «{}» — выбери другое", p.name)),
        _ => Ok(()),
    }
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
    ok.sort_by_cached_key(|p| p.name.to_lowercase());
    (ok, broken)
}

pub fn list(scope: &str) -> Result<Vec<PresetInfo>, String> {
    check_scope(scope)?;
    let builtin = builtin_names(scope);
    let mut out: Vec<PresetInfo> = builtin
        .iter()
        .map(|(n, d)| PresetInfo { name: n.clone(), description: d.clone(), builtin: true, group: builtin_group(n) })
        .collect();
    let (user, broken) = user_presets(scope);
    for p in user {
        if !builtin.iter().any(|(n, _)| *n == p.name) {
            out.push(PresetInfo { name: p.name, description: "Свой пресет".into(), builtin: false, group: None });
        }
    }
    for b in broken {
        out.push(PresetInfo { name: b.name, description: "Файл пресета повреждён — не загрузится".into(), builtin: false, group: None });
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
    if path.exists() {
        check_free(&path, &name)?;
    }
    write(scope, name, values)?;
    list(scope)
}

fn write(scope: &str, name: String, values: Value) -> Result<(), String> {
    let path = file_for(scope, &name);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Не удалось создать папку пресетов: {e}"))?;
    }
    let body = serde_json::to_vec_pretty(&PresetFile { name, values }).map_err(|e| e.to_string())?;
    fs::write(&path, body).map_err(|e| format!("Не удалось сохранить пресет: {e}"))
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

fn scopes() -> impl Iterator<Item = &'static str> {
    std::iter::once("chain").chain(module_ids())
}

/// Every user preset of every scope, for a preset file. Broken files are left out.
pub fn export_all() -> Vec<Entry> {
    scopes()
        .flat_map(|scope| user_presets(scope).0.into_iter().map(move |p| Entry { scope: scope.into(), name: p.name, values: p.values }))
        .collect()
}

/// The chain as it is now, under `name`, for a preset file.
pub fn export_chain(name: &str, chain: &ChainState) -> Result<Vec<Entry>, String> {
    let values = serde_json::to_value(chain).map_err(|e| e.to_string())?;
    Ok(vec![Entry { scope: "chain".into(), name: clean_name(name)?, values }])
}

/// Writes a preset file to the Downloads folder (never over an existing file) and returns its path.
pub fn write_file(stem: &str, entries: Vec<Entry>) -> Result<PathBuf, String> {
    if entries.is_empty() {
        return Err("Своих пресетов пока нет — сначала сохрани хотя бы один".into());
    }
    let dir = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads")).filter(|d| d.is_dir()).unwrap_or_else(data_dir);
    let stem: String = stem.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c }).collect();
    let path = (1..)
        .map(|i| dir.join(if i == 1 { format!("{stem}.vcpreset.json") } else { format!("{stem} ({i}).vcpreset.json") }))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{stem}.vcpreset.json")));
    fs::write(&path, bundle::to_json(entries)).map_err(|e| format!("Не удалось записать файл: {e}"))?;
    Ok(path)
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// Names as they were saved (a clash gets « 2»).
    pub added: Vec<String>,
    /// Already here with the same values.
    pub same: usize,
    pub rejected: Vec<String>,
    /// Scopes that got new presets: the UI refreshes their lists.
    pub scopes: Vec<String>,
}

/// Saves the presets of a preset file next to the user's own. A preset already here with the
/// same values is skipped; a name taken by a built-in preset or by other values gets « 2».
pub fn import(text: &str) -> Result<ImportReport, String> {
    let parsed = bundle::parse(text)?;
    let mut rep = ImportReport { rejected: parsed.rejected, ..Default::default() };
    for e in parsed.ok {
        let builtin: Vec<String> = builtin_names(&e.scope).into_iter().map(|(n, _)| n).collect();
        let (user, broken) = user_presets(&e.scope);
        if user.iter().any(|p| p.name.to_lowercase() == e.name.to_lowercase() && p.values == e.values) {
            rep.same += 1;
            continue;
        }
        let taken: Vec<String> = user.into_iter().map(|p| p.name).chain(broken.into_iter().map(|b| b.name)).collect();
        // A name whose file is already there would overwrite another preset (see `file_in`).
        let dir = scope_dir(&e.scope);
        let name = bundle::free_name_by(&e.name, |n| bundle::name_in(n, &builtin) || bundle::name_in(n, &taken) || file_in(&dir, n).exists());
        write(&e.scope, name.clone(), e.values)?;
        rep.added.push(name);
        if !rep.scopes.contains(&e.scope) {
            rep.scopes.push(e.scope);
        }
    }
    Ok(rep)
}

/// Opens Explorer with the file selected.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vc-presets-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(dir: &Path, name: &str) -> PathBuf {
        let path = file_in(dir, name);
        fs::write(&path, serde_json::to_vec(&PresetFile { name: name.into(), values: Value::Null }).unwrap()).unwrap();
        path
    }

    #[test]
    fn different_names_can_share_a_file() {
        let dir = Path::new("x");
        assert_eq!(file_in(dir, "a.b"), file_in(dir, "a:b"));
        assert_eq!(file_in(dir, "a.b"), file_in(dir, "a_b"));
    }

    #[test]
    fn save_refuses_a_name_that_maps_to_another_presets_file() {
        let dir = temp_dir("clash");
        let path = put(&dir, "Голос.v2");
        let err = check_free(&file_in(&dir, "Голос:v2"), "Голос:v2").unwrap_err();
        assert!(err.contains("Голос.v2"), "{err}");
        // The same name overwrites its own file.
        assert!(check_free(&path, "Голос.v2").is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_skips_names_whose_file_exists() {
        let dir = temp_dir("import");
        put(&dir, "a.b");
        let name = bundle::free_name_by("a:b", |n| file_in(&dir, n).exists());
        assert_eq!(name, "a:b 2");
        let _ = fs::remove_dir_all(&dir);
    }
}
