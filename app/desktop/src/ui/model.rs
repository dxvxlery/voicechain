//! What the window knows about the chain: module names, colours and knobs, how values read,
//! the chain itself as the backend keeps it, and the filter math the graphs draw with.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{json, Value};
use voicechain_chainstate::macros::Macro as CMacro;
use voicechain_chainstate::{nr_latency_ms, NrKind, BREATH_MAX_DB};
use voicechain_chainstate::{
    module_ranges, ChainState, DEQ_BAND_RANGES, EQ_BAND_RANGES, MB_BAND_RANGES, RES_BAND_RANGES,
};
use voicechain_dsp::micfix::{MicModel, Room};
use voicechain_dsp::util::{peaking_matched_64, shelf_matched_64};

// ---------- parameter descriptions ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Hz,
    Ms,
    Db,
    Pct,
    Ratio,
    None,
}

#[derive(Clone, Copy, Debug)]
pub enum ChV {
    B(bool),
    N(f64),
    S(&'static str),
}

impl ChV {
    pub fn json(self) -> Value {
        match self {
            ChV::B(b) => json!(b),
            ChV::N(n) => json!(n),
            ChV::S(s) => json!(s),
        }
    }

    pub fn matches(self, v: &Value) -> bool {
        match self {
            ChV::B(b) => v.as_bool() == Some(b),
            ChV::N(n) => v.as_f64().is_some_and(|x| (x - n).abs() < 1e-6),
            ChV::S(s) => v.as_str() == Some(s),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ch {
    pub v: ChV,
    pub label: &'static str,
}

const fn ch(v: ChV, label: &'static str) -> Ch {
    Ch { v, label }
}

#[derive(Clone, Copy)]
pub struct PSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: Unit,
    pub log: bool,
    pub signed: bool,
    pub bipolar: bool,
    pub choices: Option<&'static [Ch]>,
    pub fmt: Option<fn(f64) -> String>,
}

const fn k(key: &'static str, label: &'static str, unit: Unit) -> PSpec {
    PSpec { key, label, unit, log: false, signed: false, bipolar: false, choices: None, fmt: None }
}
const fn kl(key: &'static str, label: &'static str, unit: Unit) -> PSpec {
    PSpec { log: true, ..k(key, label, unit) }
}
const fn kc(key: &'static str, label: &'static str, choices: &'static [Ch]) -> PSpec {
    PSpec { choices: Some(choices), ..k(key, label, Unit::None) }
}
const fn kf(key: &'static str, label: &'static str, unit: Unit, f: fn(f64) -> String) -> PSpec {
    PSpec { fmt: Some(f), ..k(key, label, unit) }
}

const ONOFF: &[Ch] = &[ch(ChV::B(false), "Выкл"), ch(ChV::B(true), "Вкл")];
const SAT_MODES: &[Ch] = &[ch(ChV::S("tape"), "Лента"), ch(ChV::S("tube"), "Лампа"), ch(ChV::S("hard"), "Жёсткая")];
const EXC_MODES: &[Ch] = &[ch(ChV::S("tube"), "Лампа"), ch(ChV::S("tape"), "Лента")];
const NR_MODES: &[Ch] =
    &[ch(ChV::S("instant"), "0 мс"), ch(ChV::S("fast"), "5 мс"), ch(ChV::S("clean"), "11 мс"), ch(ChV::S("studio"), "21 мс"), ch(ChV::S("neural"), "ИИ 55 мс")];
const NR_POS: &[Ch] = &[ch(ChV::B(false), "В начале"), ch(ChV::B(true), "После сжатия")];
const DEESS_DET: &[Ch] = &[ch(ChV::S("level"), "По громкости"), ch(ChV::S("ratio"), "По доле шипящих")];
const MB_DET: &[Ch] = &[ch(ChV::S("peak"), "По пикам"), ch(ChV::S("rms"), "По среднему")];
const HPF_SLOPES: &[Ch] = &[ch(ChV::N(12.0), "12 дБ/окт"), ch(ChV::N(18.0), "18 дБ/окт"), ch(ChV::N(24.0), "24 дБ/окт")];
const LIM_LOOK: &[Ch] = &[
    ch(ChV::N(0.0), "0 мс"),
    ch(ChV::N(0.5), "0.5 мс"),
    ch(ChV::N(1.0), "1 мс"),
    ch(ChV::N(3.0), "3 мс"),
    ch(ChV::N(5.0), "5 мс"),
    ch(ChV::N(7.0), "7 мс"),
];
const MB_COUNT: &[Ch] = &[ch(ChV::N(4.0), "4"), ch(ChV::N(5.0), "5"), ch(ChV::N(6.0), "6")];

pub const CLAR_MAX_DB: f64 = voicechain_dsp::CLARITY_MAX_BOOST_DB as f64;

pub struct ModSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub color: u32,
    /// The parameter a rack tile shows.
    pub key: Option<&'static str>,
    pub desc: &'static str,
    pub params: &'static [PSpec],
}

pub static MODS: [ModSpec; 20] = [
    ModSpec { id: "hpf", name: "Срез низа", color: 0x3b82f6, key: Some("freq"), desc: "Убирает гул, удары по столу и «бубнение» ниже голоса.", params: &[
        kl("freq", "Частота", Unit::Hz),
        PSpec { choices: Some(HPF_SLOPES), ..k("slope", "Крутизна", Unit::None) },
    ] },
    ModSpec { id: "mic", name: "Микрофон и комната", color: 0x818cf8, key: None, desc: "Выравнивает типичную окраску микрофона, «бубнение» вблизи и гулкость маленькой комнаты.", params: &[
        k("model", "Микрофон", Unit::None),
        k("room", "Комната", Unit::None),
        k("strength", "Сила", Unit::Pct),
        k("proximity", "Близость", Unit::Pct),
    ] },
    ModSpec { id: "nr", name: "Шумодав", color: 0x06b6d4, key: Some("amt"), desc: "Одна ручка, как у NS1: сам находит гул, шипение и вентилятор и убирает их. Режим выбирает, сколько задержки можно отдать за чистоту.", params: &[
        k("amt", "Сила", Unit::Pct),
        k("sens", "Чувствительность", Unit::Pct),
        k("ai", "ИИ-подавление", Unit::Pct),
        kc("mode", "Задержка", NR_MODES),
        kc("post", "Где стоит", NR_POS),
    ] },
    ModSpec { id: "gate", name: "Гейт", color: 0x22c55e, key: Some("thr"), desc: "Глушит фон в паузах: клавиатуру, дыхание, шум комнаты. Стоит после шумодава, поэтому порог можно держать ниже.", params: &[
        k("thr", "Порог", Unit::Db),
        k("range", "Глубина", Unit::Db),
        kl("att", "Атака", Unit::Ms),
        k("hold", "Удержание", Unit::Ms),
        kl("rel", "Релиз", Unit::Ms),
        kc("auto", "Порог сам по шуму", ONOFF),
        k("margin", "Запас над шумом", Unit::Db),
    ] },
    ModSpec { id: "breath", name: "Дыхание", color: 0x14b8a6, key: Some("amt"), desc: "Делает тише вдохи и шорохи между словами. Сами слова и их тихие концы не трогает.", params: &[
        kf("amt", "Насколько тише", Unit::Pct, |v| if v < 0.5 { "0 дБ".into() } else { format!("−{:.1} дБ", v / 100.0 * BREATH_MAX_DB as f64) }),
        k("sens", "Чувствительность", Unit::Pct),
    ] },
    ModSpec { id: "lev", name: "Автогромкость", color: 0x84cc16, key: Some("target"), desc: "Плавно подтягивает громкость к цели: отошёл от микрофона или заговорил тише — подровняет. В паузах замирает.", params: &[
        k("target", "Цель", Unit::Db),
        kf("range", "Запас", Unit::Db, |v| format!("±{v:.1} дБ")),
        k("speed", "Скорость", Unit::Pct),
        k("floor", "Порог паузы", Unit::Db),
    ] },
    ModSpec { id: "res", name: "Антирезонанс", color: 0xeab308, key: None, desc: "Находит гулкие и «звенящие» частоты и прижимает их только в те моменты, когда они выпирают.", params: &[
        kf("depth", "Глубина", Unit::Db, |v| format!("{} дБ", if v < 0.05 { "0.0".to_string() } else { format!("−{v:.1}") })),
        k("sens", "Чувствительность", Unit::Pct),
        k("speed", "Скорость", Unit::Pct),
        kc("auto", "Частоты сам", ONOFF),
    ] },
    ModSpec { id: "deess", name: "Де-эссер", color: 0xa855f7, key: Some("range"), desc: "Смягчает резкие «с», «ш», «щ».", params: &[
        k("thr", "Порог", Unit::Db),
        kl("freq", "Частота", Unit::Hz),
        k("range", "Глубина", Unit::Db),
        kf("width", "Ширина", Unit::None, |v| format!("{v:.1} окт")),
        kl("att", "Атака", Unit::Ms),
        kl("rel", "Релиз", Unit::Ms),
        k("share", "Доля шипящих", Unit::Db),
        kc("det", "Слушает", DEESS_DET),
        kc("auto", "Частота сама", ONOFF),
    ] },
    ModSpec { id: "refeq", name: "EQ как у образца", color: 0xc084fc, key: Some("amt"), desc: "Подгоняет тембр под голос из WAV-файла: сравнивает спектр образца со спектром твоего голоса и ставит поправку по 25 полосам.", params: &[
        k("amt", "Сила подстройки", Unit::Pct),
    ] },
    ModSpec { id: "eq", name: "Эквалайзер", color: 0xe5e5e5, key: None, desc: "Тембр голоса. Тяни точки на графике или крути ручки выбранной полосы.", params: &[] },
    ModSpec { id: "deq", name: "Динамический EQ", color: 0x2dd4bf, key: None, desc: "Полосы эквалайзера, которые срабатывают только когда частота выпирает или проседает: убирают «коробку» и резкость лишь в те моменты, когда они есть.", params: &[] },
    ModSpec { id: "comp", name: "Компрессор", color: 0xf59e0b, key: Some("thr"), desc: "Выравнивает громкость: тихие слова громче, громкие тише.", params: &[
        k("thr", "Порог", Unit::Db),
        kl("ratio", "Степень", Unit::Ratio),
        kl("att", "Атака", Unit::Ms),
        kl("rel", "Релиз", Unit::Ms),
        k("knee", "Мягкость", Unit::Db),
        PSpec { signed: true, ..k("makeup", "Добавить", Unit::Db) },
        k("mix", "Микс", Unit::Pct),
        k("autorel", "Авторелиз", Unit::Pct),
        kf("schpf", "Не слушать низ", Unit::Hz, |v| if v < 20.0 { "выкл".into() } else { format!("{} Гц", v.round()) }),
    ] },
    ModSpec { id: "mb", name: "Мультибенд", color: 0xec4899, key: Some("count"), desc: "Компрессор по полосам: прижимает гул, «бубнение» или резкие верха только тогда, когда они громче порога.", params: &[
        kc("count", "Полос", MB_COUNT),
        kc("det", "Слушает", MB_DET),
        k("mix", "Микс", Unit::Pct),
        PSpec { signed: true, bipolar: true, ..k("out", "Выход", Unit::Db) },
        k("link", "Связь полос", Unit::Pct),
        PSpec { signed: true, ..k("up", "Подтянуть тихое", Unit::Db) },
        k("upthr", "Порог подтяжки", Unit::Db),
        k("upgate", "Шум не тянуть", Unit::Db),
    ] },
    ModSpec { id: "ny", name: "Параллельная компрессия", color: 0xfb7185, key: Some("blend"), desc: "Сильно сжатая копия голоса с подъёмом низа и верха подмешивается под чистый голос: плотнее и «дороже», но без расплющивания.", params: &[
        k("drive", "Сила сжатия", Unit::Pct),
        k("blend", "Подмес", Unit::Pct),
        k("tone", "Улыбка", Unit::Pct),
        k("speed", "Скорость", Unit::Pct),
    ] },
    ModSpec { id: "chest", name: "Грудь", color: 0xd97706, key: Some("amt"), desc: "Голос звучит глубже даже в телефоне и ноутбуке: вместо подъёма баса добавляет обертона низких нот.", params: &[
        k("amt", "Плотность", Unit::Pct),
        kl("freq", "Частота", Unit::Hz),
        kf("tight", "Подтянуть низ", Unit::Pct, |v| if v < 0.5 { "выкл".into() } else { format!("−{:.1} дБ", v / 100.0 * voicechain_dsp::CHEST_MAX_TIGHTEN_DB as f64) }),
    ] },
    ModSpec { id: "clar", name: "Чёткость согласных", color: 0xfde047, key: Some("amt"), desc: "Подчёркивает начала согласных — «т», «к», «п», «с» — и речь становится разборчивее без лишней яркости гласных.", params: &[
        kf("amt", "Сила", Unit::Pct, |v| format!("{} % · до +{:.1} дБ", v.round(), v * CLAR_MAX_DB / 100.0)),
        kl("focus", "Частота", Unit::Hz),
    ] },
    ModSpec { id: "exc", name: "Воздух", color: 0x38bdf8, key: Some("freq"), desc: "Добавляет «воздух» и блеск: рождает обертона выше выбранной частоты и подмешивает их к голосу.", params: &[
        kc("mode", "Характер", EXC_MODES),
        kl("freq", "Частота", Unit::Hz),
        k("drive", "Драйв", Unit::Pct),
        k("mix", "Количество", Unit::Pct),
    ] },
    ModSpec { id: "msat", name: "Многополосная сатурация", color: 0xfdba74, key: Some("mode"), desc: "Сатурация отдельно для низа, середины и верха: тёплый низ, плотная середина и блеск согласных без «песка».", params: &[
        kc("mode", "Характер", SAT_MODES),
        kl("lo", "Раздел низ/сер.", Unit::Hz),
        kl("hi", "Раздел сер./верх", Unit::Hz),
        k("dlo", "Низ", Unit::Pct),
        k("dmid", "Середина", Unit::Pct),
        k("dhi", "Верх", Unit::Pct),
        k("mix", "Смесь", Unit::Pct),
    ] },
    ModSpec { id: "sat", name: "Сатурация", color: 0xf97316, key: Some("drive"), desc: "Тепло и плотность, как у ленты или лампы.", params: &[
        kc("mode", "Характер", SAT_MODES),
        k("drive", "Драйв", Unit::Pct),
        PSpec { bipolar: true, ..k("tone", "Тон", Unit::None) },
        k("mix", "Микс", Unit::Pct),
    ] },
    ModSpec { id: "lim", name: "Лимитер", color: 0xef4444, key: Some("ceil"), desc: "Не даёт звуку перегрузиться — страховка на выходе.", params: &[
        k("ceil", "Потолок", Unit::Db),
        kl("rel", "Релиз", Unit::Ms),
        kc("look", "Просмотр вперёд", LIM_LOOK),
        k("hold", "Удержание", Unit::Ms),
        kc("tp", "Межсэмпловые пики", ONOFF),
        kc("clip", "Мягкий клип", ONOFF),
    ] },
];

pub fn spec(id: &str) -> &'static ModSpec {
    let found = MODS.iter().find(|m| m.id == id);
    debug_assert!(found.is_some(), "no module spec «{id}»");
    found.unwrap_or(&MODS[0])
}

/// The window's tables against the chain: every module has a spec and every key a spec
/// names exists in the chain, so a typo cannot read back as a silent 0. Runs at start; what
/// does not match goes to the log (and stops a debug build).
pub fn spec_mismatches() -> Vec<String> {
    let mut bad = Vec::new();
    let chain = serde_json::to_value(ChainState::default()).unwrap_or(Value::Null);
    for id in voicechain_chainstate::module_ids() {
        if !MODS.iter().any(|m| m.id == id) {
            bad.push(format!("{id}: нет описания модуля"));
        }
    }
    for m in MODS.iter() {
        let Some(obj) = chain.get(m.id) else {
            bad.push(format!("{}: нет такого модуля", m.id));
            continue;
        };
        for p in m.params {
            if obj.get(p.key).is_none() {
                bad.push(format!("{}.{}: нет такого параметра", m.id, p.key));
            }
        }
        let band = obj.get("bands").and_then(|b| b.get(0));
        for p in band_spec(m.id) {
            if band.and_then(|b| b.get(p.key)).is_none() {
                bad.push(format!("{}.bands.{}: нет такого параметра", m.id, p.key));
            }
        }
    }
    bad
}

pub fn pspec(id: &str, key: &str) -> Option<&'static PSpec> {
    spec(id).params.iter().find(|p| p.key == key).or_else(|| band_spec(id).iter().find(|p| p.key == key))
}

pub const EQ_BAND_SPEC: &[PSpec] = &[kl("f", "Частота", Unit::Hz), PSpec { signed: true, bipolar: true, ..k("g", "Усиление", Unit::Db) }, PSpec { log: true, fmt: Some(|v| format!("{v:.2}")), ..k("q", "Ширина Q", Unit::None) }];
pub const MB_BAND_SPEC: &[PSpec] = &[
    k("thr", "Порог", Unit::Db),
    kl("ratio", "Степень", Unit::Ratio),
    kl("att", "Атака", Unit::Ms),
    kl("rel", "Релиз", Unit::Ms),
    PSpec { signed: true, bipolar: true, ..k("makeup", "Добавить", Unit::Db) },
];
pub const RES_BAND_SPEC: &[PSpec] = &[kl("f", "Частота", Unit::Hz), PSpec { log: true, fmt: Some(|v| format!("{v:.1}")), ..k("q", "Ширина Q", Unit::None) }];
pub const DEQ_BAND_SPEC: &[PSpec] = &[
    kl("f", "Частота", Unit::Hz),
    PSpec { log: true, fmt: Some(|v| format!("{v:.2}")), ..k("q", "Ширина Q", Unit::None) },
    k("thr", "Порог", Unit::Db),
    PSpec { signed: true, bipolar: true, ..k("range", "Глубина", Unit::Db) },
    kl("att", "Атака", Unit::Ms),
    kl("rel", "Релиз", Unit::Ms),
];

pub fn band_spec(id: &str) -> &'static [PSpec] {
    match id {
        "eq" => EQ_BAND_SPEC,
        "mb" => MB_BAND_SPEC,
        "res" => RES_BAND_SPEC,
        "deq" => DEQ_BAND_SPEC,
        _ => &[],
    }
}

pub const EQC: [u32; 4] = [0x60a5fa, 0xf472b6, 0xfacc15, 0xa78bfa];
pub const MBC: [u32; 6] = [0x60a5fa, 0x34d399, 0xfacc15, 0xfb923c, 0xf472b6, 0xa78bfa];
pub const DEQC: [u32; 4] = [0x5eead4, 0xf472b6, 0xfacc15, 0xa78bfa];
pub const EQ_NAMES: [&str; 4] = ["Низ", "Середина", "Присутствие", "Воздух"];
/// Filter type of EQ band `i`, as `coef` takes it: the DSP's own band shapes.
pub fn eq_type(i: usize) -> &'static str {
    match voicechain_dsp::EQ_KINDS[i] {
        voicechain_dsp::EqKind::LowShelf => "ls",
        voicechain_dsp::EqKind::Bell => "pk",
        voicechain_dsp::EqKind::HighShelf => "hs",
    }
}

pub fn mb_name(i: usize, count: usize) -> String {
    let names: &[&str] = match count {
        4 => &["Низ", "Середина", "Присутствие", "Верх"],
        5 => &["Гул", "Низ", "Середина", "Присутствие", "Верх"],
        6 => &["Гул", "Низ", "Низ-сер.", "Середина", "Присутствие", "Воздух"],
        _ => &[],
    };
    names.get(i).map(|s| s.to_string()).unwrap_or_else(|| format!("Полоса {}", i + 1))
}

// ---------- microphones and rooms ----------

pub struct Curve {
    pub id: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub f: Vec<(&'static str, f64, f64, f64)>,
}

fn mic_name(id: &str) -> (&'static str, &'static str) {
    match id {
        "none" => ("Без коррекции", "без коррекции"),
        "sm7b" => ("Shure SM7B", "SM7B"),
        "sm58" => ("Shure SM58", "SM58"),
        "at2020" => ("Audio-Technica AT2020", "AT2020"),
        "nt1" => ("Rode NT1 / NT1-A", "NT1"),
        "podmic" => ("Rode PodMic", "PodMic"),
        "yeti" => ("Blue Yeti", "Yeti"),
        "quadcast" => ("HyperX QuadCast", "QuadCast"),
        "budget" => ("Бюджетный USB (Fifine и т.п.)", "USB-микрофон"),
        "headset" => ("Гарнитура", "гарнитура"),
        "laptop" => ("Встроенный в ноутбук", "ноутбук"),
        _ => ("Микрофон", "микрофон"),
    }
}

fn room_name(id: &str) -> (&'static str, &'static str) {
    match id {
        "neutral" => ("Обработанная / нейтральная", "Нейтральная"),
        "small" => ("Маленькая гулкая комната", "Маленькая"),
        "large" => ("Большая комната с эхом", "Большая"),
        _ => ("Комната", "Комната"),
    }
}

fn spec_vec(it: impl Iterator<Item = (&'static str, f32, f32, f32)>) -> Vec<(&'static str, f64, f64, f64)> {
    it.map(|(t, f, g, q)| (t, f as f64, g as f64, q as f64)).collect()
}

pub fn mic_models() -> &'static [Curve] {
    static C: OnceLock<Vec<Curve>> = OnceLock::new();
    C.get_or_init(|| {
        MicModel::ALL
            .into_iter()
            .map(|m| {
                let (name, short) = mic_name(m.id());
                Curve { id: m.id(), name, short, f: spec_vec(m.curve_spec()) }
            })
            .collect()
    })
}

pub fn mic_rooms() -> &'static [Curve] {
    static C: OnceLock<Vec<Curve>> = OnceLock::new();
    C.get_or_init(|| {
        Room::ALL
            .into_iter()
            .map(|r| {
                let (name, short) = room_name(r.id());
                Curve { id: r.id(), name, short, f: spec_vec(r.curve_spec()) }
            })
            .collect()
    })
}

pub fn mic_model(id: &str) -> &'static Curve {
    let all = mic_models();
    all.iter().find(|c| c.id == id).unwrap_or(&all[0])
}

pub fn mic_room(id: &str) -> &'static Curve {
    let all = mic_rooms();
    all.iter().find(|c| c.id == id).unwrap_or(&all[0])
}

// ---------- ranges and defaults (from the backend's own validation) ----------

pub struct Tables {
    ranges: HashMap<(String, String), (f64, f64)>,
    pub defaults: Value,
    pub builtin_module: HashMap<String, Vec<(String, Value)>>,
}

pub fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut ranges = HashMap::new();
        for (id, rs) in module_ranges() {
            for (key, lo, hi) in rs {
                ranges.insert((id.to_string(), key.to_string()), (lo as f64, hi as f64));
            }
        }
        for (id, rs) in [("eq#", &EQ_BAND_RANGES[..]), ("mb#", &MB_BAND_RANGES[..]), ("res#", &RES_BAND_RANGES[..]), ("deq#", &DEQ_BAND_RANGES[..])] {
            for (key, lo, hi) in rs {
                ranges.insert((id.to_string(), key.to_string()), (*lo as f64, *hi as f64));
            }
        }
        let builtin_module = voicechain_chainstate::module_ids()
            .map(|id| {
                let list = voicechain_chainstate::presets::builtin_module(id)
                    .into_iter()
                    .map(|(n, _, v)| (n.to_string(), v))
                    .collect();
                (id.to_string(), list)
            })
            .collect();
        Tables { ranges, defaults: serde_json::to_value(ChainState::default()).unwrap_or(Value::Null), builtin_module }
    })
}

pub fn range(id: &str, key: &str) -> (f64, f64) {
    tables().ranges.get(&(id.to_string(), key.to_string())).copied().unwrap_or((0.0, 100.0))
}

pub fn band_range(id: &str, key: &str) -> (f64, f64) {
    range(&format!("{id}#"), key)
}

pub fn default_of(id: &str, key: &str) -> Value {
    tables().defaults.get(id).and_then(|m| m.get(key)).cloned().unwrap_or(Value::Null)
}

// ---------- formatting ----------

pub fn minus(s: String) -> String {
    s.replace('-', "−")
}

pub fn fmt_hz(v: f64) -> String {
    if v >= 1000.0 {
        let d = if v >= 10000.0 { 1 } else { 2 };
        format!("{} кГц", trim_num(v / 1000.0, d))
    } else {
        format!("{} Гц", v.round())
    }
}

/// Like JS `String(+x.toFixed(d))`: no trailing zeros.
pub fn trim_num(v: f64, d: usize) -> String {
    let s = format!("{v:.d$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

pub fn fmt_db(v: f64) -> String {
    let sign = if v > 0.0 { "+" } else if v < 0.0 { "−" } else { "" };
    format!("{sign}{:.1} дБ", v.abs())
}

pub fn fmt_val(p: &PSpec, v: &Value) -> String {
    if let Some(chs) = p.choices {
        return chs.iter().find(|c| c.v.matches(v)).map(|c| c.label.to_string()).unwrap_or_else(|| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
    }
    let x = v.as_f64().unwrap_or(0.0);
    fmt_num(p, x)
}

pub fn fmt_num(p: &PSpec, v: f64) -> String {
    if let Some(f) = p.fmt {
        return f(v);
    }
    match p.unit {
        Unit::Hz => fmt_hz(v),
        Unit::Ms => {
            if v < 10.0 { format!("{v:.1} мс") } else { format!("{} мс", v.round()) }
        }
        Unit::Db => {
            if v.abs() < 0.05 {
                return "0.0 дБ".into();
            }
            let s = if v.abs() < 10.0 { format!("{:.1}", v.abs()) } else { format!("{:.0}", v.abs()) };
            let sign = if v < 0.0 { "−" } else if p.signed { "+" } else { "" };
            format!("{sign}{s} дБ")
        }
        Unit::Pct => format!("{} %", v.round()),
        Unit::Ratio => {
            if v < 10.0 { format!("{v:.1}:1") } else { format!("{}:1", v.round()) }
        }
        Unit::None => {
            let plus = if p.bipolar && v > 0.5 { "+" } else { "" };
            minus(format!("{plus}{}", v.round()))
        }
    }
}

pub fn db_txt(v: f64) -> String {
    if v.is_finite() {
        format!("{}{} дБ", if v < 0.0 { "−" } else { "" }, v.round().abs())
    } else {
        "—".into()
    }
}

// ---------- the chain ----------

/// The chain as the backend has it, plus its JSON for reading by key.
#[derive(Clone)]
pub struct Model {
    pub chain: ChainState,
    pub cj: Value,
}

impl Model {
    pub fn new(chain: ChainState) -> Self {
        let cj = serde_json::to_value(&chain).unwrap_or(Value::Null);
        Self { chain, cj }
    }

    pub fn m(&self, id: &str) -> &Value {
        let v = self.cj.get(id);
        debug_assert!(v.is_some(), "no module «{id}» in the chain");
        v.unwrap_or(&Value::Null)
    }

    pub fn on(&self, id: &str) -> bool {
        self.m(id).get("enabled").and_then(Value::as_bool).unwrap_or(false)
    }

    /// One value by key. A key the chain does not have is a bug: debug builds stop on it.
    pub fn val(&self, id: &str, key: &str) -> &Value {
        let v = self.m(id).get(key);
        debug_assert!(v.is_some(), "no parameter «{id}.{key}» in the chain");
        v.unwrap_or(&Value::Null)
    }

    pub fn v(&self, id: &str, key: &str) -> f64 {
        let v = self.val(id, key);
        v.as_f64().unwrap_or_else(|| if v.as_bool() == Some(true) { 1.0 } else { 0.0 })
    }

    pub fn s(&self, id: &str, key: &str) -> &str {
        self.val(id, key).as_str().unwrap_or("")
    }

    pub fn bands(&self, id: &str) -> &[Value] {
        self.val(id, "bands").as_array().map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn bv(&self, id: &str, i: usize, key: &str) -> f64 {
        self.bands(id).get(i).and_then(|b| b.get(key)).and_then(Value::as_f64).unwrap_or(0.0)
    }

    pub fn bon(&self, id: &str, i: usize) -> bool {
        self.bands(id).get(i).and_then(|b| b.get("on")).and_then(Value::as_bool).unwrap_or(true)
    }

    pub fn mb_count(&self) -> usize {
        (self.v("mb", "count") as usize).clamp(1, 6)
    }

    pub fn xo(&self) -> Vec<f64> {
        self.val("mb", "xo").as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default()
    }

    pub fn gains(&self) -> Vec<f64> {
        self.val("refeq", "gains").as_array().map(|a| a.iter().map(|g| g.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default()
    }

    pub fn ref_has_curve(&self) -> bool {
        self.gains().iter().any(|g| g.abs() > 0.05)
    }

    pub fn post_tone(&self) -> bool {
        self.cj.get("post_tone").and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn res_on_count(&self) -> usize {
        (0..self.bands("res").len()).filter(|&i| self.bon("res", i)).count()
    }

    pub fn deq_on_count(&self) -> usize {
        (0..self.bands("deq").len()).filter(|&i| self.bon("deq", i)).count()
    }

    pub fn mic_active(&self) -> bool {
        self.s("mic", "model") != "none" || self.s("mic", "room") != "neutral" || self.v("mic", "proximity") > 0.5
    }

    /// Edges of multiband band `i` in Hz.
    pub fn mb_edges(&self, i: usize) -> (f64, f64) {
        let n = self.mb_count();
        let xo = self.xo();
        let lo = if i == 0 { FMIN } else { xo.get(i - 1).copied().unwrap_or(FMIN) };
        let hi = if i + 1 >= n { FMAX } else { xo.get(i).copied().unwrap_or(FMAX) };
        (lo, hi)
    }

    /// The bands array of a module with one field of one band changed.
    pub fn bands_with(&self, id: &str, i: usize, key: &str, v: Value) -> Value {
        let mut arr = self.val(id, "bands").clone();
        if let Some(b) = arr.get_mut(i).and_then(Value::as_object_mut) {
            b.insert(key.to_string(), v);
        }
        arr
    }
}

// ---------- the rack: two groups in processing order ----------

pub struct Row {
    pub label: &'static str,
    pub ids: Vec<&'static str>,
}

/// The rack in processing order (the DSP's own order), cut where the tone and the dynamics start.
pub fn chain_rows(m: &Model) -> Vec<Row> {
    let order = m.chain.processing_order();
    let split = order.iter().position(|id| matches!(*id, "refeq" | "eq" | "deq" | "comp")).unwrap_or(order.len());
    let (clean, rest) = order.split_at(split);
    vec![
        Row { label: "Очистка", ids: clean.to_vec() },
        Row { label: if m.chain.post_tone { "Плотность и тембр" } else { "Тембр" }, ids: rest.to_vec() },
    ]
}

pub fn bands_word(n: usize) -> String {
    match n {
        0 => "нет полос".into(),
        1 => "1 полоса".into(),
        2..=4 => format!("{n} полосы"),
        _ => format!("{n} полос"),
    }
}

/// The value a rack tile shows.
pub fn tile_val(m: &Model, id: &str) -> String {
    match id {
        "eq" => {
            let n = (0..4).filter(|&i| m.bon("eq", i) && m.bv("eq", i, "g").abs() >= 0.1).count();
            format!("{n} из 4 полос")
        }
        "mb" => {
            let n = m.mb_count();
            format!("{n} {}", if n == 4 { "полосы" } else { "полос" })
        }
        "res" => bands_word(m.res_on_count()),
        "mic" => {
            if m.s("mic", "model") != "none" {
                mic_model(m.s("mic", "model")).short.to_string()
            } else if m.s("mic", "room") != "neutral" {
                "только комната".into()
            } else {
                "без коррекции".into()
            }
        }
        "ny" => format!("подмес {}", fmt_num(pspec("ny", "blend").unwrap(), m.v("ny", "blend"))),
        "deq" => bands_word(m.deq_on_count()),
        "refeq" => {
            if m.ref_has_curve() { fmt_num(pspec("refeq", "amt").unwrap(), m.v("refeq", "amt")) } else { "нет образца".into() }
        }
        "clar" | "chest" => format!("{} %", m.v(id, "amt").round()),
        _ => match spec(id).key.and_then(|k| pspec(id, k)) {
            Some(p) => fmt_val(p, m.val(id, p.key)),
            None => String::new(),
        },
    }
}

/// Latency a module adds at `sample_rate`, ms: the DSP's own numbers.
pub fn mod_latency(m: &Model, id: &str, sample_rate: f64) -> f64 {
    m.chain.latency_ms(id, sample_rate as f32) as f64
}

/// What a choice is called. The denoiser modes show their delay at the rate the engine runs at.
pub fn choice_label(id: &str, key: &str, ch: &Ch, sample_rate: f64) -> String {
    if let (("nr", "mode"), ChV::S(mode)) = ((id, key), ch.v)
        && let Ok(kind) = serde_json::from_value::<NrKind>(json!(mode))
    {
        let neural = kind == NrKind::Neural;
        if neural && (sample_rate - 48_000.0).abs() >= 1.0 {
            return "ИИ · нужно 48 кГц".into();
        }
        let ms = nr_latency_ms(kind, sample_rate as f32).round();
        return if neural { format!("ИИ {ms} мс") } else { format!("{ms} мс") };
    }
    ch.label.to_string()
}

// ---------- module presets: which chip matches the current knobs ----------

fn near(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() <= (y.abs() * 0.002).max(0.01),
        _ => a == b,
    }
}

fn bands_near(m: &Model, id: &str, want: &Value, keys: &[&str], n: usize) -> bool {
    let Some(wb) = want.as_array() else { return false };
    wb.iter().take(n).enumerate().all(|(i, b)| {
        let have = m.bands(id).get(i);
        let on_ok = b.get("on").and_then(Value::as_bool).unwrap_or(true) == m.bon(id, i);
        on_ok
            && keys.iter().all(|k| match (have.and_then(|h| h.get(*k)), b.get(*k)) {
                (Some(h), Some(w)) => near(h, w),
                _ => true,
            })
    })
}

pub fn mp_match(m: &Model, id: &str, name: &str) -> bool {
    let Some(v) = tables().builtin_module.get(id).and_then(|l| l.iter().find(|(n, _)| n == name)).map(|(_, v)| v) else {
        return false;
    };
    let get = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    match id {
        "mb" => {
            let count = get("count").as_f64().unwrap_or(0.0) as usize;
            let xo = m.xo();
            m.mb_count() == count
                && near(m.val("mb", "mix"), &get("mix"))
                && near(m.val("mb", "out"), &get("out"))
                && get("xo").as_array().is_some_and(|w| w.iter().take(count.saturating_sub(1)).enumerate().all(|(i, x)| xo.get(i).is_some_and(|h| near(&json!(h), x))))
                && bands_near(m, "mb", &get("bands"), &["thr", "ratio", "att", "rel", "makeup"], count)
        }
        "res" => {
            ["depth", "sens", "speed"].iter().all(|k| near(m.val("res", k), &get(k)))
                && (v.get("auto").is_none() || m.val("res", "auto") == &get("auto"))
                && bands_near(m, "res", &get("bands"), &["f", "q"], 99)
        }
        "deq" => bands_near(m, "deq", &get("bands"), &["f", "q", "thr", "range", "att", "rel"], 99),
        "eq" => bands_near(m, "eq", &get("bands"), &["f", "g", "q"], 99),
        _ => v.as_object().is_some_and(|o| o.iter().all(|(k, x)| m.m(id).get(k).is_some_and(|h| near(h, x)))),
    }
}

// ---------- filter math for drawing curves ----------

pub const FMIN: f64 = 20.0;
pub const FMAX: f64 = 20000.0;

pub type Bq = [f64; 5];

fn from64(c: voicechain_dsp::util::Coefs64) -> Bq {
    [c.b0, c.b1, c.b2, c.a1, c.a2]
}

/// RBJ biquad of type "pk" / "ls" / "hs", matched like the DSP above ~1 kHz.
pub fn coef(kind: &str, f: f64, g: f64, q: f64, sr: f64) -> Bq {
    let a = 10f64.powf(g / 40.0);
    let w = 2.0 * std::f64::consts::PI * f / sr;
    let (cs, sn) = (w.cos(), w.sin());
    let al = sn / (2.0 * q);
    let (b0, b1, b2, a0, a1, a2);
    if kind == "pk" {
        if w >= 0.15 {
            if let Some(c) = peaking_matched_64(w, q, a) {
                return from64(c);
            }
        }
        b0 = 1.0 + al * a;
        b1 = -2.0 * cs;
        b2 = 1.0 - al * a;
        a0 = 1.0 + al / a;
        a1 = -2.0 * cs;
        a2 = 1.0 - al / a;
    } else {
        if w >= 0.15 {
            if let Some(c) = shelf_matched_64(kind == "hs", w, q, a) {
                return from64(c);
            }
        }
        let sa = 2.0 * a.sqrt() * al;
        if kind == "ls" {
            b0 = a * ((a + 1.0) - (a - 1.0) * cs + sa);
            b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cs);
            b2 = a * ((a + 1.0) - (a - 1.0) * cs - sa);
            a0 = (a + 1.0) + (a - 1.0) * cs + sa;
            a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cs);
            a2 = (a + 1.0) + (a - 1.0) * cs - sa;
        } else {
            b0 = a * ((a + 1.0) + (a - 1.0) * cs + sa);
            b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cs);
            b2 = a * ((a + 1.0) + (a - 1.0) * cs - sa);
            a0 = (a + 1.0) - (a - 1.0) * cs + sa;
            a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cs);
            a2 = (a + 1.0) - (a - 1.0) * cs - sa;
        }
    }
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

pub fn mag_db(c: &Bq, f: f64, sr: f64) -> f64 {
    let [b0, b1, b2, a1, a2] = *c;
    let w = 2.0 * std::f64::consts::PI * f / sr;
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let nr = b0 + b1 * c1 + b2 * c2;
    let ni = b1 * s1 + b2 * s2;
    let dr = 1.0 + a1 * c1 + a2 * c2;
    let di = a1 * s1 + a2 * s2;
    10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()
}

/// Complex response of a biquad at f: (re, im).
pub fn bq_c(c: &Bq, f: f64, sr: f64) -> (f64, f64) {
    let [b0, b1, b2, a1, a2] = *c;
    let w = 2.0 * std::f64::consts::PI * f / sr;
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let nr = b0 + b1 * c1 + b2 * c2;
    let ni = -(b1 * s1 + b2 * s2);
    let dr = 1.0 + a1 * c1 + a2 * c2;
    let di = -(a1 * s1 + a2 * s2);
    let d = dr * dr + di * di;
    ((nr * dr + ni * di) / d, (ni * dr - nr * di) / d)
}

pub fn hp_coef(f: f64, q: f64, sr: f64) -> Bq {
    let w = 2.0 * std::f64::consts::PI * f / sr;
    let (cs, al) = (w.cos(), w.sin() / (2.0 * q));
    let a0 = 1.0 + al;
    [(1.0 + cs) / 2.0 / a0, -(1.0 + cs) / a0, (1.0 + cs) / 2.0 / a0, -2.0 * cs / a0, (1.0 - al) / a0]
}

pub fn ap_coef(f: f64, q: f64, sr: f64) -> Bq {
    let w = 2.0 * std::f64::consts::PI * f / sr;
    let (cs, al) = (w.cos(), w.sin() / (2.0 * q));
    let a0 = 1.0 + al;
    [(1.0 - al) / a0, -2.0 * cs / a0, 1.0, -2.0 * cs / a0, (1.0 - al) / a0]
}

pub fn eq_band_db(m: &Model, i: usize, f: f64, sr: f64) -> f64 {
    let g = m.bv("eq", i, "g");
    if !m.bon("eq", i) || g.abs() < 0.01 || f >= sr * 0.5 {
        return 0.0;
    }
    mag_db(&coef(eq_type(i), m.bv("eq", i, "f").min(sr * 0.45), g, m.bv("eq", i, "q"), sr), f, sr)
}

pub fn hpf_raw(m: &Model, f: f64) -> f64 {
    -10.0 * (1.0 + (m.v("hpf", "freq") / f).powf(2.0 * m.v("hpf", "slope") / 6.0)).log10()
}

pub fn comp_out(x: f64, thr: f64, ratio: f64, knee: f64) -> f64 {
    let d = x - thr;
    if 2.0 * d < -knee {
        return x;
    }
    if knee > 0.0 && 2.0 * d.abs() <= knee {
        return x + (1.0 / ratio - 1.0) * (d + knee / 2.0).powi(2) / (2.0 * knee);
    }
    thr + d / ratio
}

/// Log-spaced frequencies from FMIN to FMAX below Nyquist.
pub fn freqs(n: usize, sr: f64) -> Vec<f64> {
    (0..=n).map(|k| FMIN * (FMAX / FMIN).powf(k as f64 / n as f64)).filter(|f| *f < sr * 0.5).collect()
}

// ---------- the simple view's six knobs (same formulas as the backend's macros) ----------

/// A quick-setup slider: its formulas are `chainstate`'s [`CMacro`], the texts are the window's.
pub struct Macro {
    pub m: CMacro,
    pub module: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub min: f64,
    pub max: f64,
    pub def: f64,
    pub bipolar: bool,
}

const fn mac(m: CMacro, name: &'static str, desc: &'static str, def: f64) -> Macro {
    let (min, max) = m.range();
    Macro { m, module: m.module(), name, desc, min: min as f64, max: max as f64, def, bipolar: min < 0.0 }
}

pub const MACROS: [Macro; 6] = [
    mac(CMacro::Nr, "Шумодав", "Гул, шипение, вентилятор — находит и убирает сам", 40.0),
    mac(CMacro::Gate, "Тишина в паузах", "Глушит клавиатуру и дыхание между фразами", 40.0),
    mac(CMacro::Tone, "Тембр", "Влево — темнее и мягче, вправо — ярче и разборчивее", 0.0),
    mac(CMacro::Comp, "Ровная громкость", "Тихие слова громче, громкие — тише", 50.0),
    mac(CMacro::Deess, "Мягкие шипящие", "Смягчает резкие «с», «ш», «щ»", 40.0),
    mac(CMacro::Sat, "Теплота", "Плотный «дорогой» звук, как с ленты", 20.0),
];

pub fn macro_read(m: &Model, i: usize) -> f64 {
    MACROS[i].m.read(&m.chain) as f64
}

/// Moves macro `i` to `v` in the chain.
pub fn macro_apply(c: &mut ChainState, i: usize, v: f64) -> Result<(), String> {
    MACROS[i].m.apply(c, v as f32);
    Ok(())
}
