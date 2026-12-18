//! Built-in presets: whole chains (from macros or written out) and per-module presets.

use serde_json::{json, Value};

use crate::chain::{is_module, ChainState};

/// The six «quick setup» sliders behind the macro chain presets (the UI's sliders use the same formulas).
#[derive(Clone, Copy, Debug, Default)]
struct Macros {
    nr: f32,
    gate: f32,
    tone: f32,
    comp: f32,
    deess: f32,
    sat: f32,
}

const CHAIN: [(&str, &str, Macros); 5] = [
    ("Озвучка", "Чистый ровный голос для видео и курсов", Macros { nr: 45.0, gate: 40.0, tone: 15.0, comp: 55.0, deess: 45.0, sat: 15.0 }),
    ("Стрим", "Сильный шумодав, ничего лишнего в эфире", Macros { nr: 60.0, gate: 55.0, tone: 20.0, comp: 65.0, deess: 40.0, sat: 10.0 }),
    ("Подкаст", "Тёплый плотный «радийный» голос", Macros { nr: 40.0, gate: 30.0, tone: 5.0, comp: 60.0, deess: 35.0, sat: 35.0 }),
    ("Вокал", "Мягкий гейт, больше воздуха для пения", Macros { nr: 25.0, gate: 15.0, tone: 25.0, comp: 45.0, deess: 50.0, sat: 20.0 }),
    ("Созвон", "Максимум разборчивости, минимум фона", Macros { nr: 70.0, gate: 60.0, tone: 30.0, comp: 50.0, deess: 30.0, sat: 0.0 }),
];

fn apply_macros(chain: &mut ChainState, m: &Macros) {
    let v = |x: f32, lo: f32, hi: f32| if x.is_finite() { x.clamp(lo, hi) } else { 0.0 };
    let (nr, gate, tone, comp, deess, sat) = (
        v(m.nr, 0.0, 100.0),
        v(m.gate, 0.0, 100.0),
        v(m.tone, -100.0, 100.0),
        v(m.comp, 0.0, 100.0),
        v(m.deess, 0.0, 100.0),
        v(m.sat, 0.0, 100.0),
    );
    chain.nr.enabled = nr > 0.0;
    chain.nr.amt = nr;
    chain.gate.enabled = gate > 0.0;
    chain.gate.thr = -80.0 + gate * 0.5;
    chain.gate.range = -(10.0 + gate * 0.4);
    chain.eq.enabled = true;
    chain.eq.bands[0].g = -tone * 0.03;
    chain.eq.bands[2].g = tone * 0.06;
    chain.eq.bands[3].g = tone * 0.05;
    chain.comp.enabled = comp > 0.0;
    chain.comp.thr = -6.0 - comp * 0.3;
    chain.comp.ratio = 1.2 + comp * 0.06;
    chain.comp.makeup = ((-chain.comp.thr * (1.0 - 1.0 / chain.comp.ratio) * 0.5) * 10.0).round() / 10.0;
    chain.deess.enabled = deess > 0.0;
    chain.deess.range = -deess * 0.15;
    chain.deess.thr = -12.0 - deess * 0.25;
    chain.sat.enabled = sat > 0.0;
    chain.sat.drive = sat;
    chain.sat.mix = 30.0 + sat * 0.5;
}

/// Full chains that macros cannot express: (name, description, builder).
const FULL_CHAIN: [(&str, &str, fn() -> Result<ChainState, String>); 10] = [
    (
        "Радио-диктор (как в Audition)",
        "Плотный эфирный баритон: мультибенд, затем EQ и де-эссер — как в стойке «голос диктора»",
        audition_announcer,
    ),
    ("Discord: чисто и разборчиво", "Сильный шумодав, гейт по шуму, чёткие согласные — слышно на любом телефоне", discord_clear),
    ("Глубокий баритон", "Грудь и тёплый низ: голос глубже, но не бубнит", deep_baritone),
    ("Аудиокнига", "Ровно, мягко и разборчиво на часах чтения", audiobook),
    ("Стрим плотно", "Голос впереди игры и музыки: плотный, яркий, громкий", stream_dense),
    ("Шёпот / ASMR", "Тишина в фоне, тихие детали слышны, шипящие мягкие", whisper_asmr),
    ("Подкаст · баритон тёплый", "Тёплый ровный низ без бочки: коробку режет только когда она выпирает", podcast_baritone_warm),
    ("Подкаст · баритон бархатный", "Глубже и мягче: бархатный низ, спокойный верх, без гула", podcast_baritone_velvet),
    ("Подкаст · баритон у микрофона", "Говоришь вплотную: убирает гул близости, тепло остаётся", podcast_baritone_close),
    ("Подкаст · баритон ночной эфир", "Плотный и тёплый, как ночное радио, но без бубнения", podcast_baritone_night),
];

/// Groups of the built-in chain presets, in the order the UI shows them; every built-in chain
/// preset is in exactly one group.
const CHAIN_GROUPS: [(&str, &[&str]); 4] = [
    ("Стрим и созвоны", &["Стрим", "Стрим плотно", "Созвон", "Discord: чисто и разборчиво"]),
    ("Подкаст и озвучка", &["Подкаст", "Озвучка", "Аудиокнига", "Радио-диктор (как в Audition)"]),
    (
        "Баритон",
        &[
            "Подкаст · баритон тёплый",
            "Подкаст · баритон бархатный",
            "Подкаст · баритон у микрофона",
            "Подкаст · баритон ночной эфир",
            "Глубокий баритон",
        ],
    ),
    ("Вокал и шёпот", &["Вокал", "Шёпот / ASMR"]),
];

/// The group of a built-in chain preset; `None` for anything else (user presets).
pub fn builtin_group(name: &str) -> Option<&'static str> {
    CHAIN_GROUPS.iter().find(|(_, names)| names.contains(&name)).map(|(g, _)| *g)
}

/// A chain from the defaults: modules given values are switched on, `false` switches one off.
fn full_chain(post_tone: bool, v: Value) -> Result<ChainState, String> {
    let mut c = ChainState { post_tone, ..ChainState::default() };
    for (id, values) in v.as_object().into_iter().flatten() {
        match values {
            Value::Bool(on) => c.set_enabled(id, *on)?,
            _ => c.apply_values(id, values)?,
        }
    }
    Ok(c)
}

fn discord_clear() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 100, "slope": 24 },
        "nr": { "amt": 65, "sens": 55, "ai": 50 },
        "gate": { "auto": true, "margin": 8, "range": -30 },
        "deess": { "thr": -26, "range": -6 },
        "deq": deq_preset([
            (true, 300.0, 1.2, -30.0, -4.0, 10.0, 150.0), (true, 3000.0, 1.0, -40.0, 3.0, 10.0, 200.0),
            (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -24, "ratio": 3.5, "makeup": 5 },
        "clar": { "amt": 60, "focus": 3000 },
        "sat": false,
        "lim": { "ceil": -1 },
    }))
}

fn deep_baritone() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 60, "slope": 18 },
        "nr": { "amt": 40 },
        "eq": { "bands": [
            { "f": 110, "g": 2.0, "q": 0.7, "on": true }, { "f": 350, "g": -2.0, "q": 1.2, "on": true },
            { "f": 3000, "g": 1.5, "q": 1.0, "on": true }, { "f": 10000, "g": 1.0, "q": 0.7, "on": true },
        ] },
        "deq": deq_preset([
            (true, 250.0, 1.2, -30.0, -5.0, 10.0, 150.0), (false, 3500.0, 1.0, -40.0, 3.0, 10.0, 200.0),
            (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -22, "ratio": 3, "makeup": 4 },
        "chest": { "amt": 55, "freq": 100, "tight": 20 },
        "msat": { "mode": "tape", "lo": 250, "hi": 4500, "dlo": 55, "dmid": 15, "dhi": 5, "mix": 100 },
        "sat": false,
        "lim": { "ceil": -1 },
    }))
}

fn audiobook() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 80, "slope": 18 },
        "nr": { "amt": 50, "ai": 30 },
        "gate": { "thr": -60, "range": -15 },
        "breath": { "amt": 40, "sens": 50 },
        "lev": { "target": -20, "range": 6, "speed": 30 },
        "deess": { "thr": -28, "range": -7 },
        "deq": deq_preset([
            (true, 300.0, 1.2, -30.0, -3.0, 10.0, 150.0), (true, 3000.0, 1.5, -34.0, -3.0, 3.0, 80.0),
            (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -20, "ratio": 2.5, "att": 10, "rel": 150, "makeup": 3 },
        "clar": { "amt": 30, "focus": 3500 },
        "sat": { "mode": "tape", "drive": 15, "tone": 0, "mix": 40 },
        "lim": { "ceil": -1.5, "look": 3 },
    }))
}

fn stream_dense() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 90, "slope": 24 },
        "nr": { "amt": 60, "ai": 40 },
        "gate": { "auto": true, "margin": 10 },
        "deess": { "thr": -26, "range": -7 },
        "comp": { "thr": -26, "ratio": 4, "makeup": 6 },
        "ny": { "drive": 60, "blend": 30, "tone": 50, "speed": 50 },
        "chest": { "amt": 40, "freq": 120, "tight": 30 },
        "clar": { "amt": 50, "focus": 3500 },
        "msat": { "mode": "tape", "lo": 350, "hi": 3500, "dlo": 35, "dmid": 45, "dhi": 25, "mix": 100 },
        "sat": false,
        "lim": { "ceil": -1, "clip": true, "tp": false },
    }))
}

fn whisper_asmr() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 60, "slope": 12 },
        "nr": { "amt": 70, "sens": 60, "ai": 60 },
        "gate": false,
        "lev": { "target": -22, "range": 12, "speed": 30 },
        "deess": { "thr": -34, "range": -8 },
        "comp": { "thr": -30, "ratio": 2, "att": 15, "rel": 200, "makeup": 6 },
        "exc": { "mode": "tube", "freq": 6000, "drive": 25, "mix": 20 },
        "sat": false,
        "lim": { "ceil": -3, "look": 3 },
    }))
}

// Podcast presets for a baritone (F0 roughly 85–155 Hz). Warmth comes from a low shelf and a
// little tape saturation of the low band, not from «Грудь»: a baritone's fundamental is already
// there, and the harmonics it would add land at 200–350 Hz, which is exactly the box. The boxy
// 250–400 Hz region and the proximity boom around 150–180 Hz are cut by the dynamic EQ only when
// they build up, so quiet speech keeps its body. The compressor's sidechain ignores the lows so
// the low end does not pump. Noise reduction runs in a spectral mode: it cuts between the
// harmonics, so a baritone's steady lows stay as they are (tests/baritone_presets.rs). «Чистый»
// (~11 ms) keeps headphone monitoring comfortable; the night preset, meant for a quiet room and
// a recorded show, takes «Студийный» (~21 ms).

fn podcast_baritone_warm() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 70, "slope": 18 },
        "nr": { "enabled": true, "amt": 35, "mode": "clean" },
        "gate": { "auto": true, "margin": 10, "range": -12, "hold": 100, "rel": 250 },
        "breath": { "amt": 40, "sens": 50 },
        "lev": { "target": -20, "range": 6, "speed": 35 },
        "deess": { "thr": -28, "range": -6, "freq": 6000 },
        "eq": { "bands": [
            { "f": 150, "g": 3.0, "q": 0.7, "on": true }, { "f": 320, "g": -2.5, "q": 1.3, "on": true },
            { "f": 3200, "g": 1.5, "q": 1.0, "on": true }, { "f": 11000, "g": 1.0, "q": 0.7, "on": true },
        ] },
        "deq": deq_preset([
            (true, 300.0, 1.2, -32.0, -4.0, 10.0, 150.0), (true, 160.0, 1.0, -16.0, -3.0, 15.0, 200.0),
            (false, 3500.0, 1.0, -40.0, 2.0, 10.0, 200.0), (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -24, "ratio": 2.5, "att": 10, "rel": 150, "knee": 8, "makeup": 4, "autorel": 60, "schpf": 120 },
        "msat": { "mode": "tape", "lo": 250, "hi": 4500, "dlo": 20, "dmid": 10, "dhi": 0, "mix": 100 },
        "sat": false,
        "lim": { "ceil": -1.5, "look": 3 },
    }))
}

fn podcast_baritone_velvet() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 65, "slope": 18 },
        "nr": { "enabled": true, "amt": 35, "mode": "clean" },
        "gate": { "auto": true, "margin": 10, "range": -12, "hold": 100, "rel": 250 },
        "breath": { "amt": 45, "sens": 50 },
        "lev": { "target": -20, "range": 6, "speed": 30 },
        "deess": { "thr": -30, "range": -7, "freq": 6000 },
        "eq": { "bands": [
            { "f": 130, "g": 3.5, "q": 0.7, "on": true }, { "f": 360, "g": -3.0, "q": 1.2, "on": true },
            { "f": 2800, "g": 1.0, "q": 1.0, "on": true }, { "f": 9000, "g": -1.0, "q": 0.7, "on": true },
        ] },
        "deq": deq_preset([
            (true, 280.0, 1.2, -32.0, -5.0, 10.0, 150.0), (true, 150.0, 1.0, -16.0, -3.0, 15.0, 200.0),
            (true, 4500.0, 1.5, -34.0, -3.0, 5.0, 100.0), (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -22, "ratio": 3, "att": 12, "rel": 180, "knee": 10, "makeup": 4, "autorel": 60, "schpf": 130 },
        "msat": { "mode": "tape", "lo": 300, "hi": 4000, "dlo": 25, "dmid": 15, "dhi": 0, "mix": 100 },
        "sat": false,
        "lim": { "ceil": -1.5, "look": 3 },
    }))
}

fn podcast_baritone_close() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 85, "slope": 24 },
        "nr": { "enabled": true, "amt": 30, "mode": "clean" },
        "gate": { "auto": true, "margin": 10, "range": -12, "hold": 100, "rel": 250 },
        "breath": { "amt": 40, "sens": 50 },
        "lev": { "target": -20, "range": 6, "speed": 35 },
        "deess": { "thr": -28, "range": -6, "freq": 6500 },
        "eq": { "bands": [
            { "f": 140, "g": 2.0, "q": 0.8, "on": true }, { "f": 260, "g": -3.0, "q": 1.0, "on": true },
            { "f": 3500, "g": 2.0, "q": 1.0, "on": true }, { "f": 10000, "g": 1.5, "q": 0.7, "on": true },
        ] },
        "deq": deq_preset([
            (true, 180.0, 0.9, -20.0, -5.0, 8.0, 150.0), (true, 320.0, 1.2, -26.0, -5.0, 10.0, 150.0),
            (true, 3500.0, 1.0, -40.0, 2.5, 10.0, 200.0), (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -24, "ratio": 3, "att": 8, "rel": 140, "knee": 8, "makeup": 5, "autorel": 60, "schpf": 150 },
        "clar": { "amt": 25, "focus": 3500 },
        "msat": { "mode": "tape", "lo": 250, "hi": 4500, "dlo": 15, "dmid": 10, "dhi": 5, "mix": 100 },
        "sat": false,
        "lim": { "ceil": -1.5, "look": 3 },
    }))
}

fn podcast_baritone_night() -> Result<ChainState, String> {
    full_chain(false, json!({
        "hpf": { "freq": 70, "slope": 18 },
        "nr": { "enabled": true, "amt": 40, "mode": "studio" },
        "gate": { "auto": true, "margin": 10, "range": -12, "hold": 120, "rel": 300 },
        "breath": { "amt": 45, "sens": 50 },
        "lev": { "target": -19, "range": 8, "speed": 30 },
        "deess": { "thr": -30, "range": -8, "freq": 6000 },
        "eq": { "bands": [
            { "f": 150, "g": 3.0, "q": 0.8, "on": true }, { "f": 340, "g": -2.5, "q": 1.2, "on": true },
            { "f": 2500, "g": 1.0, "q": 0.9, "on": true }, { "f": 8000, "g": -1.5, "q": 0.7, "on": true },
        ] },
        "deq": deq_preset([
            (true, 300.0, 1.2, -30.0, -4.0, 10.0, 150.0), (true, 160.0, 1.0, -16.0, -3.0, 15.0, 200.0),
            (false, 3500.0, 1.0, -40.0, 2.0, 10.0, 200.0), (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0),
        ]),
        "comp": { "thr": -26, "ratio": 3.5, "att": 15, "rel": 200, "knee": 10, "makeup": 6, "autorel": 70, "schpf": 120 },
        "ny": { "drive": 45, "blend": 20, "tone": 25, "speed": 40 },
        "msat": { "mode": "tape", "lo": 300, "hi": 4000, "dlo": 25, "dmid": 20, "dhi": 0, "mix": 100 },
        "sat": false,
        "lim": { "ceil": -1.5, "look": 3 },
    }))
}

/// Rack from the user's Audition session (multiband → EQ → exciter → noise reduction → limiter
/// → de-esser), fitted to Audition's own output on tools/measure's test signal (12.2026), see
/// docs/research/audition-vox-preset.md, section 8. Multiband thresholds assume ~+9 dB input
/// gain; `mb.out` and the de-esser threshold carry the +12.9 dB that follows the Audition limiter.
fn audition_announcer() -> Result<ChainState, String> {
    let band = |f: f32, g: f32, q: f32, on: bool| json!({ "f": f, "g": g, "q": q, "on": on });
    let v = json!({
        "hpf": { "enabled": true, "freq": 84, "slope": 24 },
        "nr": { "enabled": true, "amt": 86, "sens": 50, "post": true },
        "eq": { "enabled": true, "bands": [
            band(137.0, 7.7, 0.78, true), band(260.0, -3.7, 2.0, true), band(20000.0, 4.7, 1.47, true), band(5270.0, 5.2, 0.65, true),
        ] },
        "mb": mb_preset(4, [71.0, 2000.0, 10000.0, 12500.0, 15625.0], &[
            (-39.5, 2.3, 2.0, 30.0, 0.0), (-38.0, 2.6, 2.5, 30.0, 0.0), (-44.0, 2.6, 1.5, 30.0, 0.0), (-43.5, 3.2, 1.5, 30.0, 0.0),
        ]),
        "deess": { "enabled": true, "thr": -37, "freq": 5070, "range": -24, "width": 1.5, "att": 100, "rel": 10 },
        "exc": { "enabled": true, "mode": "tube", "freq": 3500, "drive": 30, "mix": 8 },
        "lim": { "enabled": true, "ceil": -0.5, "rel": 65, "look": 7 },
        "comp": { "enabled": false },
    });
    let mut c = ChainState { post_tone: true, ..ChainState::default() };
    for id in ["hpf", "nr", "eq", "mb", "deess", "exc", "lim"] {
        c.apply_values(id, &v[id])?;
    }
    c.set_param("mb", "out", &json!(14.7))?;
    c.set_param("mb", "det", &json!("rms"))?;
    // The Audition rack has no gate, broadband compressor or saturation.
    c.gate.enabled = false;
    c.comp.enabled = false;
    c.sat.enabled = false;
    Ok(c)
}

/// A built-in chain preset by name. `Err` for an unknown name, or a built-in that does not validate.
pub fn builtin_chain(name: &str) -> Result<ChainState, String> {
    if let Some((_, _, build)) = FULL_CHAIN.iter().find(|(n, _, _)| *n == name) {
        return build().map_err(|e| format!("Встроенный пресет «{name}» не прошёл проверку: {e}"));
    }
    CHAIN
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, _, m)| {
            let mut c = ChainState::default();
            apply_macros(&mut c, m);
            c
        })
        .ok_or_else(|| format!("Нет пресета «{name}»"))
}

/// Values of a built-in module preset.
pub fn builtin_module_values(id: &str, name: &str) -> Option<Value> {
    builtin_module(id).into_iter().find(|(n, _, _)| *n == name).map(|(_, _, v)| v)
}

/// Multiband preset: `bands` are (threshold, ratio, attack, release, makeup) from low to high;
/// bands past `count` keep neutral defaults. Link and upward compression are off.
fn mb_preset(count: u8, xo: [f32; 5], bands: &[(f32, f32, f32, f32, f32)]) -> Value {
    mb_preset_with(count, xo, bands, 0.0, 0.0)
}

/// Multiband preset with band link (%) and upward compression (dB of lift for quiet passages).
fn mb_preset_with(count: u8, xo: [f32; 5], bands: &[(f32, f32, f32, f32, f32)], link: f32, up: f32) -> Value {
    let all: Vec<Value> = (0..6)
        .map(|i| {
            let (thr, ratio, att, rel, makeup) = bands.get(i).copied().unwrap_or((-20.0, 2.5, 10.0, 150.0, 0.0));
            json!({ "on": true, "thr": thr, "ratio": ratio, "att": att, "rel": rel, "makeup": makeup })
        })
        .collect();
    json!({ "count": count, "xo": xo, "bands": all, "mix": 100, "out": 0, "link": link, "up": up, "upthr": -40, "upgate": -60 })
}

/// Resonance preset: `bands` are (frequency, Q, on) for all six bands; manual band placement.
fn res_preset(depth: f32, sens: f32, speed: f32, bands: [(f32, f32, bool); 6]) -> Value {
    res_preset_with(depth, sens, speed, bands, false)
}

/// Resonance preset; with `auto` the bands follow the ringing frequencies and `bands` only seed them.
fn res_preset_with(depth: f32, sens: f32, speed: f32, bands: [(f32, f32, bool); 6], auto: bool) -> Value {
    let all: Vec<Value> = bands.iter().map(|&(f, q, on)| json!({ "f": f, "q": q, "on": on })).collect();
    json!({ "depth": depth, "sens": sens, "speed": speed, "bands": all, "auto": auto })
}

const RES_ALL_ON: [(f32, f32, bool); 6] =
    [(250.0, 6.0, true), (450.0, 6.0, true), (800.0, 6.0, true), (1500.0, 6.0, true), (2800.0, 6.0, true), (4500.0, 6.0, true)];

/// Dynamic EQ preset: (on, Hz, Q, threshold, range, attack, release) per band.
fn deq_preset(bands: [(bool, f32, f32, f32, f32, f32, f32); 4]) -> Value {
    let bands: Vec<Value> =
        bands.iter().map(|&(on, f, q, thr, range, att, rel)| json!({"on": on, "f": f, "q": q, "thr": thr, "range": range, "att": att, "rel": rel})).collect();
    json!({ "bands": bands })
}

pub fn builtin_module(id: &str) -> Vec<(&'static str, &'static str, Value)> {
    let band = |f: f32, g: f32, q: f32| json!({ "f": f, "g": g, "q": q, "on": true });
    match id {
        "breath" => vec![
            ("Мягко", "Вдохи чуть тише, ничего не теряется", json!({"amt": 30, "sens": 40})),
            ("Стандарт", "Вдохи заметно тише, но голос живой", json!({"amt": 50, "sens": 50})),
            ("Озвучка", "Почти убирает вдохи в дикторском тексте", json!({"amt": 75, "sens": 60})),
            ("Подкаст", "Тише вдохи и шорохи между фразами", json!({"amt": 60, "sens": 55})),
            ("Вокал", "Бережно, не трогает тихие концы нот", json!({"amt": 40, "sens": 30})),
            ("Аудиокнига", "Чистые паузы в долгом чтении", json!({"amt": 85, "sens": 65})),
            ("Шёпот и ASMR", "Едва касается: дыхание — часть звука", json!({"amt": 20, "sens": 25})),
        ],
        "lev" => vec![
            ("Мягко", "Медленно подравнивает громкость", json!({"target": -20, "range": 6, "speed": 25, "floor": -50})),
            ("Озвучка", "Ровный уровень от фразы к фразе", json!({"target": -18, "range": 9, "speed": 40, "floor": -48})),
            ("Подкаст", "Тихий и громкий голос звучат одинаково", json!({"target": -20, "range": 12, "speed": 50, "floor": -50})),
            ("Стрим", "Быстро ловит, когда отходишь от микрофона", json!({"target": -18, "range": 12, "speed": 70, "floor": -45})),
            ("Вокал", "Чуть-чуть, динамика пения остаётся", json!({"target": -22, "range": 4, "speed": 15, "floor": -55})),
            ("Созвон", "Тебя одинаково слышно и вблизи, и издалека", json!({"target": -20, "range": 15, "speed": 65, "floor": -45})),
            ("Аудиокнига", "Очень плавно, без «качелей»", json!({"target": -21, "range": 8, "speed": 20, "floor": -52})),
        ],
        "res" => vec![
            ("Авто", "Сам находит, где звенит, и прижимает только там", res_preset_with(6.0, 50.0, 50.0, RES_ALL_ON, true)),
            ("Авто мягко", "Сам ищет звон, но давит еле заметно", res_preset_with(3.0, 40.0, 40.0, RES_ALL_ON, true)),
            ("Коробка", "Гулкая комната, «бубнение» 250–500 Гц", res_preset(8.0, 55.0, 45.0, [
                (250.0, 5.0, true), (400.0, 6.0, true), (800.0, 6.0, false), (1500.0, 6.0, false), (2800.0, 6.0, false), (4500.0, 6.0, false),
            ])),
            ("Нос", "Гнусавость около 1 кГц", res_preset(6.0, 50.0, 50.0, [
                (250.0, 6.0, false), (450.0, 6.0, false), (900.0, 6.0, true), (1200.0, 6.0, true), (2800.0, 6.0, false), (4500.0, 6.0, false),
            ])),
            ("Резкость", "Режущие 2,5–5 кГц и «звон» микрофона", res_preset(6.0, 55.0, 65.0, [
                (250.0, 6.0, false), (450.0, 6.0, false), (800.0, 6.0, false), (2500.0, 8.0, true), (3500.0, 8.0, true), (5000.0, 8.0, true),
            ])),
            ("Дикторский", "Прибрать коробку и резкость у радиоголоса", res_preset(7.0, 55.0, 55.0, [
                (300.0, 5.0, true), (500.0, 6.0, true), (800.0, 6.0, false), (1500.0, 6.0, false), (3000.0, 8.0, true), (4500.0, 8.0, true),
            ])),
            ("Всё понемногу", "Мягко по всем шести полосам", res_preset(4.0, 45.0, 50.0, RES_ALL_ON)),
        ],
        "exc" => vec![
            ("Чуть воздуха", "Лёгкий блеск сверху", json!({"freq": 8000, "drive": 20, "mix": 15, "mode": "tube"})),
            ("Разборчивость", "Согласные звучат чётче", json!({"freq": 3500, "drive": 30, "mix": 25, "mode": "tape"})),
            ("Радио-диктор", "Яркий плотный верх, как в эфире", json!({"freq": 5000, "drive": 45, "mix": 30, "mode": "tube"})),
            ("Тёплый блеск", "Мягкие чётные гармоники", json!({"freq": 6000, "drive": 35, "mix": 20, "mode": "tube"})),
            ("Глухой микрофон", "Оживляет тёмный дешёвый микрофон", json!({"freq": 2500, "drive": 40, "mix": 40, "mode": "tape"})),
            ("Воздух 12 кГц", "Шёлк на самом верху, как у дорогого конденсатора", json!({"freq": 12000, "drive": 25, "mix": 12, "mode": "tube"})),
            ("Для Discord", "Блеск пониже: доживает до собеседника после сжатия", json!({"freq": 4000, "drive": 30, "mix": 18, "mode": "tube"})),
        ],
        "mic" => vec![
            ("Стрим-гарнитура", "Тонкий резкий звук гарнитуры — полнее и мягче", json!({"model": "headset", "room": "neutral", "strength": 80, "proximity": 0})),
            ("USB в комнате", "Бюджетный USB-микрофон в обычной комнате", json!({"model": "budget", "room": "small", "strength": 100, "proximity": 30})),
            ("SM7B вплотную", "Динамик у самых губ: меньше лишнего низа, больше воздуха", json!({"model": "sm7b", "room": "neutral", "strength": 100, "proximity": 70})),
            ("Конденсатор в комнате", "Яркий конденсатор, гулкая комната", json!({"model": "nt1", "room": "small", "strength": 80, "proximity": 20})),
            ("Ноутбук", "Встроенный микрофон: вернуть низ, убрать «пластик»", json!({"model": "laptop", "room": "small", "strength": 100, "proximity": 0})),
        ],
        "ny" => vec![
            ("Лёгкая плотность", "Чуть подтягивает тихие слоги", json!({"drive": 35, "blend": 20, "tone": 30, "speed": 40})),
            ("Радио-диктор", "Плотный эфирный голос с живой атакой", json!({"drive": 55, "blend": 30, "tone": 45, "speed": 55})),
            ("Подкаст", "Ровно и разборчиво на любой громкости", json!({"drive": 45, "blend": 25, "tone": 30, "speed": 45})),
            ("Плотный стрим", "Голос всегда «впереди» игры и музыки", json!({"drive": 65, "blend": 40, "tone": 40, "speed": 60})),
            ("Вокал", "Сохраняет динамику пения", json!({"drive": 40, "blend": 20, "tone": 35, "speed": 35})),
            ("Тёплая плотность", "Подмес без подъёма верха — мягко и густо", json!({"drive": 50, "blend": 30, "tone": 10, "speed": 40})),
            ("Максимум", "Очень плотно, для громких игр и шоу", json!({"drive": 80, "blend": 50, "tone": 50, "speed": 70})),
        ],
        "gate" => vec![
            ("Авто по шуму", "Порог сам держится на 10 дБ выше шума комнаты", json!({"auto": true, "margin": 10, "range": -24, "att": 0.5, "hold": 60, "rel": 150})),
            ("Авто, шумно", "Порог сам ловит шум; глубже глушит паузы", json!({"auto": true, "margin": 6, "range": -36, "att": 0.3, "hold": 40, "rel": 120})),
            ("Мягкий", "Только слегка приглушает паузы", json!({"auto": false, "thr": -60, "range": -12, "att": 1, "hold": 80, "rel": 250})),
            ("Стандарт", "Тихая комната, обычный микрофон", json!({"auto": false, "thr": -50, "range": -24, "att": 0.5, "hold": 60, "rel": 150})),
            ("Подкаст", "Мягко и с длинным хвостом — паузы чистые, фразы целые", json!({"auto": false, "thr": -55, "range": -18, "att": 1, "hold": 100, "rel": 250})),
            ("Стрим с клавиатурой", "Глушит щелчки клавиш между словами", json!({"auto": false, "thr": -42, "range": -30, "att": 0.3, "hold": 50, "rel": 120})),
            ("Шумная комната", "Клавиатура, улица за окном", json!({"auto": false, "thr": -40, "range": -40, "att": 0.3, "hold": 40, "rel": 100})),
            ("Вокал", "Не съедает тихие концы нот", json!({"auto": false, "thr": -65, "range": -10, "att": 2, "hold": 120, "rel": 400})),
        ],
        "nr" => vec![
            ("Лёгкий", "Почти не трогает голос", json!({"amt": 20, "sens": 40, "ai": 0})),
            ("Средний", "Обычная комната", json!({"amt": 40, "sens": 50, "ai": 0})),
            ("Сильный", "Заметный фон, улица", json!({"amt": 70, "sens": 60, "ai": 0})),
            ("Вентилятор", "Кулер ПК, кондиционер", json!({"amt": 55, "sens": 75, "ai": 0})),
            ("Подкаст", "Чисто, но голос остаётся живым", json!({"amt": 35, "sens": 45, "ai": 0})),
            ("ИИ: вентилятор", "Нейросеть глубже давит гул и кулер (48 кГц)", json!({"amt": 60, "sens": 60, "ai": 60})),
            ("ИИ: улица", "Машины, ветер, голоса за окном (48 кГц)", json!({"amt": 80, "sens": 70, "ai": 40})),
            ("ИИ: максимум", "Всё, что можно убрать, — убрать (48 кГц)", json!({"amt": 90, "sens": 70, "ai": 100})),
            ("Бережный", "Голос целиком, шум просто тише: в начале цепочки, 21 мс", json!({"amt": 35, "sens": 35, "ai": 0, "mode": "studio", "post": false})),
            (
                "Бережный ИИ",
                "DeepFilterNet3, глубина до 30 дБ: шум уходит, голос живой (48 кГц, 55 мс)",
                json!({"amt": 50, "sens": 50, "ai": 0, "mode": "neural", "post": false}),
            ),
        ],
        "hpf" => vec![
            ("Только гул", "Убрать 50 Гц и вибрации стойки", json!({"freq": 40, "slope": 24})),
            ("Мягкий срез", "Пологий срез, голос не худеет", json!({"freq": 60, "slope": 12})),
            ("Мужской голос", "Сохраняет низ голоса", json!({"freq": 70, "slope": 18})),
            ("Подкаст", "Чистый низ без потери груди", json!({"freq": 80, "slope": 24})),
            ("Стрим", "Убирает удары по столу и гул ПК", json!({"freq": 90, "slope": 24})),
            ("Женский голос", "Чище низ, меньше бубнения", json!({"freq": 110, "slope": 18})),
            ("Рация", "Эффект телефона и рации", json!({"freq": 250, "slope": 24})),
        ],
        "deess" => vec![
            ("Мягко", "Чуть сглаживает шипящие", json!({"thr": -20, "freq": 6500, "range": -4, "det": "level", "auto": false})),
            ("Мужской", "Шипящие ниже по частоте", json!({"thr": -26, "freq": 5500, "range": -7, "det": "level", "auto": false})),
            ("Женский", "Шипящие выше по частоте", json!({"thr": -26, "freq": 7500, "range": -7, "det": "level", "auto": false})),
            ("Сильно", "Очень резкий микрофон", json!({"thr": -34, "freq": 6500, "range": -12, "det": "level", "auto": false})),
            ("Сам найдёт", "Частоту шипящих ищет по твоему голосу", json!({"thr": -26, "range": -7, "det": "level", "auto": true})),
            ("По доле шипящих", "Срабатывает на «с», а не на громкость: тихие и громкие фразы одинаково", json!({"thr": -30, "freq": 6500, "range": -8, "det": "ratio", "share": -12, "auto": false})),
            ("Вокал", "Бережно к пению, широкая полоса", json!({"thr": -24, "freq": 7000, "range": -6, "width": 1.2, "det": "ratio", "share": -10, "auto": false})),
            ("Радио-диктор", "Медленная атака, как в эфирной стойке", json!({"thr": -37, "freq": 5070, "range": -12, "width": 1.5, "att": 100, "rel": 10, "det": "level", "auto": false})),
        ],
        "eq" => vec![
            ("Ровно", "Без изменений тембра", json!({"bands": [band(120.0, 0.0, 0.7), band(300.0, 0.0, 1.2), band(3500.0, 0.0, 1.0), band(10000.0, 0.0, 0.7)]})),
            ("Разборчивость", "Меньше каши, больше слов", json!({"bands": [band(120.0, -2.0, 0.7), band(300.0, -3.0, 1.2), band(3500.0, 3.0, 1.0), band(10000.0, 1.5, 0.7)]})),
            ("Тёплый", "Мягкий бархатный голос", json!({"bands": [band(120.0, 2.0, 0.7), band(300.0, 0.0, 1.2), band(3000.0, -1.0, 1.0), band(10000.0, -2.0, 0.7)]})),
            ("Грудь и присутствие", "Больше веса и «близости» без каши", json!({"bands": [band(130.0, 3.0, 0.8), band(400.0, -2.0, 1.2), band(4000.0, 3.0, 0.9), band(12000.0, 2.0, 0.7)]})),
            ("Подкаст", "Тёплый низ, чистая середина, лёгкий воздух", json!({"bands": [band(100.0, 1.5, 0.7), band(250.0, -2.0, 1.2), band(3000.0, 2.0, 1.0), band(12000.0, 1.5, 0.7)]})),
            ("Убрать бубнение", "Если голос как из коробки", json!({"bands": [band(120.0, 0.0, 0.7), band(350.0, -5.0, 1.5), band(3500.0, 1.0, 1.0), band(10000.0, 0.0, 0.7)]})),
            ("Убрать нос", "Гнусавость около 1 кГц", json!({"bands": [band(120.0, 0.0, 0.7), band(1000.0, -4.0, 1.8), band(3500.0, 1.0, 1.0), band(10000.0, 0.0, 0.7)]})),
            ("Гарнитура → полнее", "Тонкой гарнитуре вернуть низ и снять резкость", json!({"bands": [band(150.0, 4.0, 0.7), band(500.0, -1.0, 1.2), band(3000.0, -2.0, 1.0), band(8000.0, 2.0, 0.7)]})),
            ("Радио", "Узкая полоса, как в эфире", json!({"bands": [band(200.0, -8.0, 0.7), band(1000.0, 4.0, 0.8), band(3000.0, 3.0, 1.0), band(6000.0, -10.0, 0.7)]})),
            ("Телефон", "Как будто звонишь с кнопочного телефона", json!({"bands": [band(300.0, -12.0, 0.7), band(1200.0, 5.0, 0.9), band(2800.0, 4.0, 1.0), band(4000.0, -12.0, 0.7)]})),
        ],
        "comp" => vec![
            ("Мягкий", "Едва заметное выравнивание", json!({"thr": -18, "ratio": 2, "att": 10, "rel": 200, "knee": 10, "makeup": 3, "mix": 100, "autorel": 50, "schpf": 100})),
            ("Озвучка", "Ровный голос для видео", json!({"thr": -24, "ratio": 3.5, "att": 5, "rel": 120, "knee": 6, "makeup": 6, "mix": 100, "autorel": 50, "schpf": 100})),
            ("Подкаст", "Ровно и естественно на долгом разговоре", json!({"thr": -22, "ratio": 3, "att": 8, "rel": 150, "knee": 8, "makeup": 5, "mix": 100, "autorel": 70, "schpf": 100})),
            ("Стрим", "Голос не тонет в игре, без «качелей»", json!({"thr": -26, "ratio": 4, "att": 3, "rel": 100, "knee": 6, "makeup": 7, "mix": 100, "autorel": 60, "schpf": 120})),
            ("Вокал", "Держит пение, не душит атаку", json!({"thr": -20, "ratio": 2.5, "att": 15, "rel": 180, "knee": 10, "makeup": 4, "mix": 100, "autorel": 40, "schpf": 80})),
            ("Радио", "Плотный громкий эфирный звук", json!({"thr": -30, "ratio": 6, "att": 2, "rel": 80, "knee": 4, "makeup": 10, "mix": 100, "autorel": 50, "schpf": 100})),
            ("Пиковый", "Быстро ловит только выкрики и смех", json!({"thr": -14, "ratio": 8, "att": 0.5, "rel": 50, "knee": 2, "makeup": 3, "mix": 100, "autorel": 0, "schpf": 0})),
            ("Параллельный", "Плотность без потери живости", json!({"thr": -36, "ratio": 10, "att": 1, "rel": 100, "knee": 2, "makeup": 12, "mix": 40, "autorel": 50, "schpf": 100})),
        ],
        "mb" => vec![
            ("Мягко", "Чуть ровнее во всех полосах", mb_preset(4, [200.0, 1000.0, 5000.0, 10000.0, 14000.0], &[
                (-24.0, 1.8, 15.0, 200.0, 1.0), (-24.0, 1.8, 15.0, 200.0, 1.0), (-24.0, 1.8, 15.0, 200.0, 1.0), (-24.0, 1.8, 15.0, 200.0, 1.0),
            ])),
            ("Плотный голос", "Голос ровный и «впереди»", mb_preset(4, [180.0, 900.0, 4500.0, 10000.0, 14000.0], &[
                (-26.0, 3.0, 10.0, 150.0, 2.0), (-28.0, 3.0, 8.0, 120.0, 3.0), (-26.0, 2.5, 5.0, 100.0, 3.0), (-30.0, 2.0, 5.0, 100.0, 2.0),
            ])),
            ("Связанные полосы", "Плотно, но тембр не «плавает» между полосами", mb_preset_with(4, [180.0, 900.0, 4500.0, 10000.0, 14000.0], &[
                (-26.0, 3.0, 10.0, 150.0, 2.0), (-28.0, 3.0, 8.0, 120.0, 3.0), (-26.0, 2.5, 5.0, 100.0, 3.0), (-30.0, 2.0, 5.0, 100.0, 2.0),
            ], 60.0, 0.0)),
            ("Подтянуть тихое", "Тихие концы слов громче, громкие чуть прижаты", mb_preset_with(4, [200.0, 1000.0, 5000.0, 10000.0, 14000.0], &[
                (-22.0, 2.0, 15.0, 200.0, 0.0), (-22.0, 2.0, 15.0, 200.0, 0.0), (-22.0, 2.0, 10.0, 150.0, 0.0), (-24.0, 2.0, 10.0, 150.0, 0.0),
            ], 30.0, 6.0)),
            ("Убрать бубнение", "Прижимает гул и «коробку» только когда они есть", mb_preset(5, [150.0, 500.0, 2000.0, 6000.0, 12000.0], &[
                (-30.0, 2.5, 10.0, 150.0, 0.0), (-34.0, 4.0, 5.0, 120.0, 0.0), (-12.0, 1.5, 10.0, 150.0, 0.0), (-12.0, 1.5, 10.0, 150.0, 0.0), (-12.0, 1.5, 10.0, 150.0, 0.0),
            ])),
            ("Стрим", "Голос всегда поверх игры, верх не режет", mb_preset_with(4, [160.0, 800.0, 4000.0, 10000.0, 14000.0], &[
                (-28.0, 3.0, 8.0, 120.0, 2.0), (-30.0, 3.5, 5.0, 100.0, 4.0), (-28.0, 3.0, 3.0, 80.0, 4.0), (-32.0, 3.0, 3.0, 80.0, 2.0),
            ], 40.0, 3.0)),
            ("Радио", "Плотный громкий эфирный звук", mb_preset(5, [150.0, 500.0, 2000.0, 6000.0, 12000.0], &[
                (-32.0, 4.0, 5.0, 100.0, 3.0), (-32.0, 5.0, 3.0, 80.0, 6.0), (-32.0, 5.0, 3.0, 80.0, 6.0), (-30.0, 4.0, 2.0, 60.0, 4.0), (-30.0, 3.0, 2.0, 60.0, 3.0),
            ])),
            ("Вокал — сгладить", "Мягко и прижимает резкие верха", mb_preset(6, [120.0, 350.0, 1000.0, 3000.0, 8000.0], &[
                (-22.0, 2.0, 20.0, 250.0, 1.0), (-22.0, 2.0, 20.0, 250.0, 1.0), (-22.0, 2.0, 15.0, 200.0, 1.0), (-24.0, 2.0, 10.0, 150.0, 1.0), (-28.0, 3.0, 3.0, 100.0, 0.0), (-24.0, 2.0, 5.0, 120.0, 1.0),
            ])),
        ],
        "sat" => vec![
            ("Лёгкая лента", "Чуть плотнее и теплее", json!({"mode": "tape", "drive": 15, "tone": 0, "mix": 40})),
            ("Лента для подкаста", "Тёплая лента, верх чуть мягче", json!({"mode": "tape", "drive": 30, "tone": -10, "mix": 45})),
            ("Тёплая лампа", "Мягкие чётные гармоники", json!({"mode": "tube", "drive": 35, "tone": -20, "mix": 50})),
            ("Яркая лампа", "Лампа с блеском — голос ближе", json!({"mode": "tube", "drive": 40, "tone": 25, "mix": 45})),
            ("Плотно", "Голос «впереди» микса", json!({"mode": "tape", "drive": 55, "tone": 10, "mix": 60})),
            ("Радио-драйв", "Лёгкая жёсткость, как у перегруженного эфира", json!({"mode": "hard", "drive": 35, "tone": 10, "mix": 30})),
            ("Грязно", "Заметный перегруз, эффект", json!({"mode": "hard", "drive": 70, "tone": 20, "mix": 70})),
        ],
        "lim" => vec![
            ("Страховка", "Только от случайных пиков", json!({"ceil": -1, "rel": 50, "look": 0, "hold": 10, "tp": true, "clip": false})),
            ("Стрим", "Запас для платформ", json!({"ceil": -2, "rel": 80, "look": 0, "hold": 10, "tp": true, "clip": false})),
            ("Эфир", "Точно держит потолок и межсэмпловые пики, +1 мс", json!({"ceil": -1, "rel": 60, "look": 1, "hold": 10, "tp": true, "clip": false})),
            ("Подкаст", "Мягко и с запасом, без «качания»", json!({"ceil": -1.5, "rel": 80, "look": 3, "hold": 15, "tp": true, "clip": false})),
            ("Громко", "Максимум громкости", json!({"ceil": -0.3, "rel": 20, "look": 0.5, "hold": 5, "tp": true, "clip": false})),
            ("Громко с клипом", "Ещё громче: самые острые пики мягко срезаются", json!({"ceil": -0.5, "rel": 40, "look": 0, "hold": 5, "tp": false, "clip": true})),
            ("Без перегрузов", "Точнее ловит пики, +1 мс", json!({"ceil": -1, "rel": 50, "look": 1, "hold": 10, "tp": true, "clip": false})),
        ],
        "clar" => vec![
            ("Стандарт", "Заметно разборчивее, без резкости", json!({"amt": 40, "focus": 3500})),
            ("Мягко", "Едва слышно, просто чуть чётче", json!({"amt": 25, "focus": 3500})),
            ("Разборчиво", "Согласные отчётливо слышны в любом миксе", json!({"amt": 60, "focus": 3000})),
            ("Созвон", "Для Discord и Zoom: слова читаются даже на телефоне", json!({"amt": 70, "focus": 2500})),
            ("Чёткие «с» и «т»", "Выше по частоте: щелчки и свисты согласных", json!({"amt": 50, "focus": 5000})),
            ("Глухой микрофон", "Возвращает дикцию гарнитуре и динамику", json!({"amt": 75, "focus": 4000})),
            ("Максимум", "Сильно, для шумного фона и музыки поверх", json!({"amt": 90, "focus": 3500})),
        ],
        "chest" => vec![
            ("Стандарт", "Голос глубже, бас не раздувается", json!({"amt": 40, "freq": 120, "tight": 0})),
            ("Лёгкая глубина", "Чуть «грудного» звучания", json!({"amt": 25, "freq": 110, "tight": 0})),
            ("Баритон", "Низкий, плотный голос диктора", json!({"amt": 55, "freq": 100, "tight": 20})),
            ("Маленькие колонки", "Глубина слышна даже в телефоне и ноутбуке", json!({"amt": 70, "freq": 140, "tight": 40})),
            ("Наушники", "Плотнее в наушниках, без гула", json!({"amt": 60, "freq": 150, "tight": 30})),
            ("Тонкий голос", "Добавляет веса высокому голосу", json!({"amt": 65, "freq": 180, "tight": 0})),
            ("Собранно", "Глубина есть, а реальный низ прибран", json!({"amt": 50, "freq": 120, "tight": 60})),
        ],
        "deq" => vec![
            ("Стандарт", "Прибирает «коробку» на 450 Гц, подтягивает разборчивость в тихом", deq_preset([
                (true, 450.0, 1.4, -30.0, -4.0, 10.0, 150.0), (true, 3500.0, 1.0, -40.0, 3.0, 10.0, 200.0),
                (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
            ])),
            ("Убрать бубнение", "Срезает низ-середину только когда она выпирает", deq_preset([
                (true, 250.0, 1.2, -30.0, -6.0, 10.0, 150.0), (false, 3500.0, 1.0, -40.0, 3.0, 10.0, 200.0),
                (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
            ])),
            ("Резкость 2–4 кГц", "Прижимает «режущие» громкие ноты", deq_preset([
                (false, 450.0, 1.4, -30.0, -4.0, 10.0, 150.0), (true, 3000.0, 1.5, -34.0, -5.0, 3.0, 80.0),
                (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
            ])),
            ("Мягкие шипящие", "Как де-эссер, но узкой полосой", deq_preset([
                (false, 450.0, 1.4, -30.0, -4.0, 10.0, 150.0), (false, 3500.0, 1.0, -40.0, 3.0, 10.0, 200.0),
                (true, 6500.0, 2.0, -40.0, -8.0, 1.0, 60.0), (false, 150.0, 1.0, -25.0, -3.0, 10.0, 150.0),
            ])),
            ("Близко к микрофону", "Гасит «бубнение», когда говоришь вплотную", deq_preset([
                (true, 900.0, 1.4, -30.0, -3.0, 10.0, 150.0), (false, 3500.0, 1.0, -40.0, 3.0, 10.0, 200.0),
                (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (true, 180.0, 0.8, -26.0, -7.0, 15.0, 200.0),
            ])),
            ("Полнее в тихом", "Тихим словам добавляет низа и разборчивости", deq_preset([
                (false, 450.0, 1.4, -30.0, -4.0, 10.0, 150.0), (true, 3500.0, 1.0, -42.0, 3.0, 10.0, 200.0),
                (false, 6500.0, 2.0, -30.0, -4.0, 10.0, 150.0), (true, 150.0, 0.9, -40.0, 4.0, 20.0, 250.0),
            ])),
            ("Подкаст", "Всё сразу: коробка, резкость, шипящие", deq_preset([
                (true, 300.0, 1.2, -30.0, -4.0, 10.0, 150.0), (true, 3000.0, 1.5, -34.0, -3.0, 3.0, 80.0),
                (true, 6500.0, 2.0, -38.0, -5.0, 1.0, 60.0), (true, 120.0, 0.9, -40.0, 3.0, 20.0, 250.0),
            ])),
        ],
        "refeq" => vec![
            ("Полностью", "Вся разница с образцом", json!({"amt": 100})),
            ("Наполовину", "Половина поправки: ближе к образцу, но свой голос", json!({"amt": 50})),
            ("Слегка", "Лишь намёк на тембр образца", json!({"amt": 30})),
        ],
        "msat" => vec![
            ("Стандарт", "Тёплый низ, лёгкая плотность и блеск", json!({"mode": "tape", "lo": 300, "hi": 4000, "dlo": 40, "dmid": 20, "dhi": 15, "mix": 100})),
            ("Тёплый низ", "Лента только на низах, верх чистый", json!({"mode": "tape", "lo": 250, "hi": 4500, "dlo": 60, "dmid": 10, "dhi": 5, "mix": 100})),
            ("Блеск согласных", "Лампа на верху: дикция сияет", json!({"mode": "tube", "lo": 300, "hi": 4000, "dlo": 10, "dmid": 15, "dhi": 50, "mix": 100})),
            ("Радио", "Середина вперёд, как в эфире", json!({"mode": "tape", "lo": 350, "hi": 3500, "dlo": 35, "dmid": 45, "dhi": 25, "mix": 100})),
            ("Ламповый голос", "Мягко во всех полосах", json!({"mode": "tube", "lo": 300, "hi": 5000, "dlo": 45, "dmid": 30, "dhi": 20, "mix": 80})),
            ("Плотный подкаст", "Плотно и тепло, верх не трогает", json!({"mode": "tape", "lo": 250, "hi": 4000, "dlo": 55, "dmid": 35, "dhi": 15, "mix": 90})),
            ("Агрессивно", "Жёсткий драйв для игр и эффекта", json!({"mode": "hard", "lo": 300, "hi": 3000, "dlo": 50, "dmid": 55, "dhi": 35, "mix": 70})),
        ],
        _ => Vec::new(),
    }
}

pub fn check_scope(scope: &str) -> Result<(), String> {
    if scope == "chain" || is_module(scope) {
        Ok(())
    } else {
        Err(format!("Неизвестный раздел пресетов «{scope}»"))
    }
}

/// (name, description) of the built-in presets of a scope: "chain" or a module id.
pub fn builtin_names(scope: &str) -> Vec<(String, String)> {
    if scope == "chain" {
        let all = CHAIN.iter().map(|(n, d, _)| (*n, *d)).chain(FULL_CHAIN.iter().map(|(n, d, _)| (*n, *d)));
        // Group by group, in each group the order of CHAIN_GROUPS; anything ungrouped goes last.
        let rank = |n: &str| {
            CHAIN_GROUPS
                .iter()
                .flat_map(|(_, names)| names.iter())
                .position(|m| *m == n)
                .unwrap_or(usize::MAX)
        };
        let mut list: Vec<(&str, &str)> = all.collect();
        list.sort_by_key(|(n, _)| rank(n));
        list.into_iter().map(|(n, d)| (n.to_string(), d.to_string())).collect()
    } else {
        builtin_module(scope).into_iter().map(|(n, d, _)| (n.to_string(), d.to_string())).collect()
    }
}
