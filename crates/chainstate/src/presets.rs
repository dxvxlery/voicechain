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
const FULL_CHAIN: [(&str, &str, fn() -> Result<ChainState, String>); 1] = [(
    "Радио-диктор (как в Audition)",
    "Плотный эфирный баритон: мультибенд, затем EQ и де-эссер — как в стойке «голос диктора»",
    audition_announcer,
)];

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
/// bands past `count` keep neutral defaults.
fn mb_preset(count: u8, xo: [f32; 5], bands: &[(f32, f32, f32, f32, f32)]) -> Value {
    let all: Vec<Value> = (0..6)
        .map(|i| {
            let (thr, ratio, att, rel, makeup) = bands.get(i).copied().unwrap_or((-20.0, 2.5, 10.0, 150.0, 0.0));
            json!({ "on": true, "thr": thr, "ratio": ratio, "att": att, "rel": rel, "makeup": makeup })
        })
        .collect();
    json!({ "count": count, "xo": xo, "bands": all, "mix": 100, "out": 0 })
}

/// Resonance preset: `bands` are (frequency, Q, on) for all six bands.
fn res_preset(depth: f32, sens: f32, speed: f32, bands: [(f32, f32, bool); 6]) -> Value {
    let all: Vec<Value> = bands.iter().map(|&(f, q, on)| json!({ "f": f, "q": q, "on": on })).collect();
    json!({ "depth": depth, "sens": sens, "speed": speed, "bands": all })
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
        ],
        "lev" => vec![
            ("Мягко", "Медленно подравнивает громкость", json!({"target": -20, "range": 6, "speed": 25, "floor": -50})),
            ("Озвучка", "Ровный уровень от фразы к фразе", json!({"target": -18, "range": 9, "speed": 40, "floor": -48})),
            ("Подкаст", "Тихий и громкий голос звучат одинаково", json!({"target": -20, "range": 12, "speed": 50, "floor": -50})),
            ("Стрим", "Быстро ловит, когда отходишь от микрофона", json!({"target": -18, "range": 12, "speed": 70, "floor": -45})),
            ("Вокал", "Чуть-чуть, динамика пения остаётся", json!({"target": -22, "range": 4, "speed": 15, "floor": -55})),
        ],
        "res" => vec![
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
            ("Всё понемногу", "Мягко по всем шести полосам", res_preset(4.0, 45.0, 50.0, [
                (250.0, 6.0, true), (450.0, 6.0, true), (800.0, 6.0, true), (1500.0, 6.0, true), (2800.0, 6.0, true), (4500.0, 6.0, true),
            ])),
        ],
        "exc" => vec![
            ("Чуть воздуха", "Лёгкий блеск сверху", json!({"freq": 8000, "drive": 20, "mix": 15, "mode": "tube"})),
            ("Разборчивость", "Согласные звучат чётче", json!({"freq": 3500, "drive": 30, "mix": 25, "mode": "tape"})),
            ("Радио-диктор", "Яркий плотный верх, как в эфире", json!({"freq": 5000, "drive": 45, "mix": 30, "mode": "tube"})),
            ("Тёплый блеск", "Мягкие чётные гармоники", json!({"freq": 6000, "drive": 35, "mix": 20, "mode": "tube"})),
            ("Глухой микрофон", "Оживляет тёмный дешёвый микрофон", json!({"freq": 2500, "drive": 40, "mix": 40, "mode": "tape"})),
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
        ],
        "gate" => vec![
            ("Мягкий", "Только слегка приглушает паузы", json!({"thr": -60, "range": -12, "att": 1, "hold": 80, "rel": 250})),
            ("Стандарт", "Тихая комната, обычный микрофон", json!({"thr": -50, "range": -24, "att": 0.5, "hold": 60, "rel": 150})),
            ("Шумная комната", "Клавиатура, улица за окном", json!({"thr": -40, "range": -40, "att": 0.3, "hold": 40, "rel": 100})),
            ("Вокал", "Не съедает тихие концы нот", json!({"thr": -65, "range": -10, "att": 2, "hold": 120, "rel": 400})),
        ],
        "nr" => vec![
            ("Лёгкий", "Почти не трогает голос", json!({"amt": 20, "sens": 40})),
            ("Средний", "Обычная комната", json!({"amt": 40, "sens": 50})),
            ("Сильный", "Заметный фон, улица", json!({"amt": 70, "sens": 60})),
            ("Вентилятор", "Кулер ПК, кондиционер", json!({"amt": 55, "sens": 75})),
        ],
        "hpf" => vec![
            ("Только гул", "Убрать 50 Гц и вибрации стойки", json!({"freq": 40, "slope": 24})),
            ("Мужской голос", "Сохраняет низ голоса", json!({"freq": 70, "slope": 18})),
            ("Женский голос", "Чище низ, меньше бубнения", json!({"freq": 110, "slope": 18})),
            ("Рация", "Эффект телефона и рации", json!({"freq": 250, "slope": 24})),
        ],
        "deess" => vec![
            ("Мягко", "Чуть сглаживает шипящие", json!({"thr": -20, "freq": 6500, "range": -4})),
            ("Мужской", "Шипящие ниже по частоте", json!({"thr": -26, "freq": 5500, "range": -7})),
            ("Женский", "Шипящие выше по частоте", json!({"thr": -26, "freq": 7500, "range": -7})),
            ("Сильно", "Очень резкий микрофон", json!({"thr": -34, "freq": 6500, "range": -12})),
        ],
        "eq" => vec![
            ("Ровно", "Без изменений тембра", json!({"bands": [band(120.0, 0.0, 0.7), band(300.0, 0.0, 1.2), band(3500.0, 0.0, 1.0), band(10000.0, 0.0, 0.7)]})),
            ("Разборчивость", "Меньше каши, больше слов", json!({"bands": [band(120.0, -2.0, 0.7), band(300.0, -3.0, 1.2), band(3500.0, 3.0, 1.0), band(10000.0, 1.5, 0.7)]})),
            ("Тёплый", "Мягкий бархатный голос", json!({"bands": [band(120.0, 2.0, 0.7), band(300.0, 0.0, 1.2), band(3000.0, -1.0, 1.0), band(10000.0, -2.0, 0.7)]})),
            ("Убрать бубнение", "Если голос как из коробки", json!({"bands": [band(120.0, 0.0, 0.7), band(350.0, -5.0, 1.5), band(3500.0, 1.0, 1.0), band(10000.0, 0.0, 0.7)]})),
            ("Радио", "Узкая полоса, как в эфире", json!({"bands": [band(200.0, -8.0, 0.7), band(1000.0, 4.0, 0.8), band(3000.0, 3.0, 1.0), band(6000.0, -10.0, 0.7)]})),
        ],
        "comp" => vec![
            ("Мягкий", "Едва заметное выравнивание", json!({"thr": -18, "ratio": 2, "att": 10, "rel": 200, "knee": 10, "makeup": 3, "mix": 100})),
            ("Озвучка", "Ровный голос для видео", json!({"thr": -24, "ratio": 3.5, "att": 5, "rel": 120, "knee": 6, "makeup": 6, "mix": 100})),
            ("Радио", "Плотный громкий эфирный звук", json!({"thr": -30, "ratio": 6, "att": 2, "rel": 80, "knee": 4, "makeup": 10, "mix": 100})),
            ("Параллельный", "Плотность без потери живости", json!({"thr": -36, "ratio": 10, "att": 1, "rel": 100, "knee": 2, "makeup": 12, "mix": 40})),
        ],
        "mb" => vec![
            ("Мягко", "Чуть ровнее во всех полосах", mb_preset(4, [200.0, 1000.0, 5000.0, 10000.0, 14000.0], &[
                (-24.0, 1.8, 15.0, 200.0, 1.0), (-24.0, 1.8, 15.0, 200.0, 1.0), (-24.0, 1.8, 15.0, 200.0, 1.0), (-24.0, 1.8, 15.0, 200.0, 1.0),
            ])),
            ("Плотный голос", "Голос ровный и «впереди»", mb_preset(4, [180.0, 900.0, 4500.0, 10000.0, 14000.0], &[
                (-26.0, 3.0, 10.0, 150.0, 2.0), (-28.0, 3.0, 8.0, 120.0, 3.0), (-26.0, 2.5, 5.0, 100.0, 3.0), (-30.0, 2.0, 5.0, 100.0, 2.0),
            ])),
            ("Убрать бубнение", "Прижимает гул и «коробку» только когда они есть", mb_preset(5, [150.0, 500.0, 2000.0, 6000.0, 12000.0], &[
                (-30.0, 2.5, 10.0, 150.0, 0.0), (-34.0, 4.0, 5.0, 120.0, 0.0), (-12.0, 1.5, 10.0, 150.0, 0.0), (-12.0, 1.5, 10.0, 150.0, 0.0), (-12.0, 1.5, 10.0, 150.0, 0.0),
            ])),
            ("Радио", "Плотный громкий эфирный звук", mb_preset(5, [150.0, 500.0, 2000.0, 6000.0, 12000.0], &[
                (-32.0, 4.0, 5.0, 100.0, 3.0), (-32.0, 5.0, 3.0, 80.0, 6.0), (-32.0, 5.0, 3.0, 80.0, 6.0), (-30.0, 4.0, 2.0, 60.0, 4.0), (-30.0, 3.0, 2.0, 60.0, 3.0),
            ])),
            ("Вокал — сгладить", "Мягко и прижимает резкие верха", mb_preset(6, [120.0, 350.0, 1000.0, 3000.0, 8000.0], &[
                (-22.0, 2.0, 20.0, 250.0, 1.0), (-22.0, 2.0, 20.0, 250.0, 1.0), (-22.0, 2.0, 15.0, 200.0, 1.0), (-24.0, 2.0, 10.0, 150.0, 1.0), (-28.0, 3.0, 3.0, 100.0, 0.0), (-24.0, 2.0, 5.0, 120.0, 1.0),
            ])),
        ],
        "sat" => vec![
            ("Лёгкая лента", "Чуть плотнее и теплее", json!({"mode": "tape", "drive": 15, "tone": 0, "mix": 40})),
            ("Тёплая лампа", "Мягкие чётные гармоники", json!({"mode": "tube", "drive": 35, "tone": -20, "mix": 50})),
            ("Плотно", "Голос «впереди» микса", json!({"mode": "tape", "drive": 55, "tone": 10, "mix": 60})),
            ("Грязно", "Заметный перегруз, эффект", json!({"mode": "hard", "drive": 70, "tone": 20, "mix": 70})),
        ],
        "lim" => vec![
            ("Страховка", "Только от случайных пиков", json!({"ceil": -1, "rel": 50, "look": 0})),
            ("Стрим", "Запас для платформ", json!({"ceil": -2, "rel": 80, "look": 0})),
            ("Громко", "Максимум громкости", json!({"ceil": -0.3, "rel": 20, "look": 0.5})),
            ("Без перегрузов", "Точнее ловит пики, +1 мс", json!({"ceil": -1, "rel": 50, "look": 1})),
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
        CHAIN
            .iter()
            .map(|(n, d, _)| (n.to_string(), d.to_string()))
            .chain(FULL_CHAIN.iter().map(|(n, d, _)| (n.to_string(), d.to_string())))
            .collect()
    } else {
        builtin_module(scope).into_iter().map(|(n, d, _)| (n.to_string(), d.to_string())).collect()
    }
}
