//! What the browser mock of the UI needs to behave like the real backend: defaults, module ids
//! and every built-in preset, taken from this crate instead of being copied into JavaScript.

use serde_json::{json, Value};
use voicechain_dsp::{default_crossovers, MicModel, Room, MB_MAX_BANDS, MB_MIN_BANDS, RES_BANDS, STAGES};

use crate::chain::{module_ids, module_ranges, ChainState, MODULES};
use crate::modules::{Range, EQ_BAND_RANGES, MB_BAND_RANGES, MB_XO_RANGE, RES_BAND_RANGES};
use crate::presets::{builtin_chain, builtin_module, builtin_names};

/// The meters' spectrum: this many log-spaced bins from `SPECTRUM_F_MIN` to `SPECTRUM_F_MAX` Hz.
pub const SPECTRUM_BINS: usize = 140;
pub const SPECTRUM_F_MIN: f32 = 25.0;
pub const SPECTRUM_F_MAX: f32 = 19_000.0;

/// (type "ls"/"pk"/"hs", Hz, dB at full strength, Q) of each filter, as the DSP runs it.
fn curve(spec: impl Iterator<Item = (&'static str, f32, f32, f32)>) -> Value {
    spec.map(|(t, f, g, q)| json!([t, f, g, q])).collect()
}

pub fn ui_schema() -> Value {
    let module_presets: serde_json::Map<String, Value> = module_ids()
        .map(|id| {
            let list: Vec<Value> = builtin_module(id)
                .into_iter()
                .map(|(name, description, values)| json!({ "name": name, "description": description, "values": values }))
                .collect();
            (id.to_string(), Value::Array(list))
        })
        .collect();
    let chain_presets: Vec<Value> = builtin_names("chain")
        .into_iter()
        .map(|(name, description)| {
            let chain = builtin_chain(&name).unwrap_or_default();
            json!({ "name": name, "description": description, "chain": chain })
        })
        .collect();
    // Crossovers a band count starts from (the backend resets `xo` to these when `count` changes).
    let crossovers: serde_json::Map<String, Value> =
        (MB_MIN_BANDS..=MB_MAX_BANDS).map(|n| (n.to_string(), json!(default_crossovers(n)))).collect();
    let table = |rs: &[Range]| -> Value { rs.iter().map(|(k, lo, hi)| (k.to_string(), json!([lo, hi]))).collect::<serde_json::Map<_, _>>().into() };
    let ranges: serde_json::Map<String, Value> = module_ranges().into_iter().map(|(id, rs)| (id.to_string(), table(&rs))).collect();
    // Index of each module in the meters' gainReduction[] (the DSP Stage enum order).
    let stages: serde_json::Map<String, Value> = MODULES.iter().map(|(id, st)| (id.to_string(), json!(*st as usize))).collect();
    // Lists of [id, curve], not maps: the order is the one the UI offers them in.
    let mic_models: Vec<Value> = MicModel::ALL.into_iter().map(|m| json!([m.id(), curve(m.curve_spec())])).collect();
    let mic_rooms: Vec<Value> = Room::ALL.into_iter().map(|r| json!([r.id(), curve(r.curve_spec())])).collect();
    json!({
        "modules": module_ids().collect::<Vec<_>>(),
        "ranges": ranges,
        "bandRanges": { "eq": table(&EQ_BAND_RANGES), "mb": table(&MB_BAND_RANGES), "res": table(&RES_BAND_RANGES) },
        "mbXoRange": [MB_XO_RANGE.0, MB_XO_RANGE.1],
        "mbCrossovers": crossovers,
        "stages": stages,
        "stageCount": STAGES,
        "mbMaxBands": MB_MAX_BANDS,
        "resBands": RES_BANDS,
        "micModels": mic_models,
        "micRooms": mic_rooms,
        "spectrum": { "bins": SPECTRUM_BINS, "fMin": SPECTRUM_F_MIN, "fMax": SPECTRUM_F_MAX },
        "defaults": ChainState::default(),
        "modulePresets": module_presets,
        "chainPresets": chain_presets,
    })
}

/// The file the UI loads before `backend.js`.
pub fn ui_schema_js() -> String {
    let body = serde_json::to_string_pretty(&ui_schema()).unwrap_or_else(|_| "{}".into());
    format!(
        "// Generated from crates/chainstate (schema.rs): run its tests with UPDATE_SCHEMA=1 to refresh. Do not edit.\nwindow.VC_SCHEMA = {body};\n"
    )
}
