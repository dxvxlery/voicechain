// Подбор цепочки под голос: профиль голоса + ответы опроса → параметры всех модулей,
// пояснения по-русски и кривые «голос / цель / после EQ» для отчёта.

use crate::profile::{VoiceProfile, VoiceType};
use voicechain_dsp::util::{db_to_amp40, high_shelf_amp, low_shelf_amp, peaking_amp, Angle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    Stream,
    Podcast,
    Voiceover,
    Radio,
    Vocal,
    Call,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Accents {
    pub deep: bool,
    pub warm: bool,
    pub bright: bool,
    pub air: bool,
    pub dense: bool,
    pub natural: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Fixes {
    pub noise: bool,
    pub boom: bool,
    pub sibilance: bool,
    pub resonance: bool,
    pub level: bool,
    pub breath: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Goals {
    pub usage: Usage,
    pub accents: Accents,
    pub fixes: Fixes,
    /// 0 — едва заметно, 1 — максимально выраженно.
    pub strength: f32,
}

impl Default for Goals {
    fn default() -> Self {
        Self { usage: Usage::Radio, accents: Accents::default(), fixes: Fixes::default(), strength: 0.7 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqPoint {
    pub f: f32,
    pub g: f32,
    pub q: f32,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MbBand {
    pub thr: f32,
    pub ratio: f32,
    pub att: f32,
    pub rel: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MbPlan {
    pub xo: [f32; 3],
    pub bands: [MbBand; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResBand {
    pub f: f32,
    pub q: f32,
    pub on: bool,
}

#[derive(Clone, Debug)]
pub struct VoicePlan {
    /// Какие модули включить (id модуля как в состоянии приложения).
    pub enabled: Vec<(&'static str, bool)>,
    /// Числовые параметры: (модуль, ключ, значение).
    pub params: Vec<(&'static str, &'static str, f32)>,
    pub eq: [EqPoint; 4],
    pub mb: MbPlan,
    pub res: [ResBand; 6],
    pub sat_mode: &'static str,
    pub exc_mode: &'static str,
    /// EQ и де-эссер после компрессии: тембр не выравнивается мультибендом.
    pub post_tone: bool,
    pub notes: Vec<String>,
    /// Кривые на сетке профиля, дБ относительно 1–2 кГц.
    pub target_db: Vec<f32>,
    pub predicted_db: Vec<f32>,
}

/// Усреднённый спектр мужской речи (дБ относительно 1–2 кГц) — опора для «нормального» баланса.
const REFERENCE: [(f32, f32); 23] = [
    (100.0, 4.0),
    (125.0, 7.0),
    (160.0, 8.0),
    (200.0, 9.0),
    (250.0, 9.5),
    (315.0, 9.0),
    (400.0, 8.0),
    (500.0, 7.0),
    (630.0, 5.5),
    (800.0, 3.5),
    (1000.0, 1.5),
    (1250.0, 0.0),
    (1600.0, -1.0),
    (2000.0, -2.5),
    (2500.0, -4.0),
    (3150.0, -5.5),
    (4000.0, -7.0),
    (5000.0, -8.5),
    (6300.0, -10.0),
    (8000.0, -12.0),
    (10000.0, -14.0),
    (12500.0, -17.0),
    (16000.0, -21.0),
];

fn reference_at(f: f32) -> f32 {
    let lf = f.log2();
    let first = REFERENCE[0];
    if f <= first.0 {
        // Ниже 100 Гц речь быстро спадает.
        return first.1 - 12.0 * (first.0 / f).log2();
    }
    for w in REFERENCE.windows(2) {
        let ((f0, d0), (f1, d1)) = (w[0], w[1]);
        if f <= f1 {
            let t = (lf - f0.log2()) / (f1.log2() - f0.log2());
            return d0 + (d1 - d0) * t;
        }
    }
    REFERENCE[REFERENCE.len() - 1].1 - 6.0 * (f / 16_000.0).log2()
}

fn bump(f: f32, center: f32, width_oct: f32, gain: f32) -> f32 {
    let x = (f / center).log2() / width_oct;
    gain * (-x * x).exp()
}

/// Цель с учётом стиля: под радио — грудь, меньше «каши», присутствие и воздух.
fn target_curve(grid: &[f32], g: &Goals, f0: f32) -> Vec<f32> {
    let a = g.accents;
    let radio = matches!(g.usage, Usage::Radio | Usage::Voiceover);
    let chest = (f0 * 1.4).clamp(110.0, 220.0);
    grid.iter()
        .map(|&f| {
            let mut d = reference_at(f);
            let mut add = 0.0;
            if radio || a.deep {
                add += bump(f, chest, 0.6, if a.deep { 4.0 } else { 3.0 });
            }
            if a.warm {
                add += bump(f, 250.0, 0.7, 1.5);
            }
            if radio || a.dense {
                add += bump(f, 380.0, 0.5, -2.0) + bump(f, 650.0, 0.4, -1.0);
            }
            if radio || a.bright {
                add += bump(f, 3_500.0, 0.6, if a.bright { 4.0 } else { 3.0 });
            }
            if radio || a.air {
                add += if f > 7_000.0 { (if a.air { 4.0 } else { 3.0 }) * ((f / 7_000.0).log2().min(1.0)) } else { 0.0 };
            }
            if a.natural {
                add *= 0.5;
            }
            d += add;
            d
        })
        .collect()
}

fn mean_in(grid: &[f32], curve: &[f32], lo: f32, hi: f32) -> f32 {
    let (s, n) = grid.iter().zip(curve).filter(|(f, _)| (lo..=hi).contains(*f)).fold((0.0, 0), |(s, n), (_, v)| (s + v, n + 1));
    if n == 0 {
        0.0
    } else {
        s / n as f32
    }
}

fn argmax_in(grid: &[f32], curve: &[f32], lo: f32, hi: f32) -> (f32, f32) {
    grid.iter()
        .zip(curve)
        .filter(|(f, _)| (lo..=hi).contains(*f))
        .fold((lo, f32::MIN), |best, (&f, &v)| if v > best.1 { (f, v) } else { best })
}

#[derive(Clone, Copy)]
enum Kind {
    LowShelf,
    Bell,
    HighShelf,
}

/// АЧХ биквада RBJ (как в эквалайзере) в дБ на частоте f при 48 кГц.
/// Response of one EQ band, designed by the same code the equalizer runs (48 kHz).
fn biquad_db(kind: Kind, p: &EqPoint, f: f32) -> f32 {
    if !p.on || p.g.abs() < 1e-3 {
        return 0.0;
    }
    const FS: f32 = 48_000.0;
    let a = Angle::new(FS, p.f.min(FS * 0.45));
    let alpha = a.alpha(p.q);
    let amp = db_to_amp40(p.g);
    let c = match kind {
        Kind::Bell => peaking_amp(a.cos, alpha, amp),
        Kind::LowShelf => low_shelf_amp(a.cos, alpha, amp),
        Kind::HighShelf => high_shelf_amp(a.cos, alpha, amp),
    };
    let w = 2.0 * std::f64::consts::PI * f as f64 / FS as f64;
    let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
    let (b0, b1, b2, a1, a2) = (c.b0 as f64, c.b1 as f64, c.b2 as f64, c.a1 as f64, c.a2 as f64);
    let num = (b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2);
    let den = (1.0 + a1 * c1 + a2 * c2).powi(2) + (a1 * s1 + a2 * s2).powi(2);
    (10.0 * (num / den).log10()) as f32
}

pub fn eq_response_db(eq: &[EqPoint; 4], f: f32) -> f32 {
    const KINDS: [Kind; 4] = [Kind::LowShelf, Kind::Bell, Kind::Bell, Kind::HighShelf];
    eq.iter().zip(KINDS).map(|(p, k)| biquad_db(k, p, f)).sum()
}

fn fmt_hz(f: f32) -> String {
    if f >= 1_000.0 {
        format!("{:.1} кГц", f / 1_000.0).replace(".0 ", " ")
    } else {
        format!("{:.0} Гц", f)
    }
}

pub fn plan(p: &VoiceProfile, g: &Goals) -> VoicePlan {
    let s = g.strength.clamp(0.0, 1.0);
    let k = 0.4 + 0.6 * s; // общий множитель выраженности
    let a = g.accents;
    let u = g.usage;
    let radio = matches!(u, Usage::Radio | Usage::Voiceover);
    let snr = p.speech_db - p.noise_db;
    let mut notes = Vec::new();
    let mut enabled = Vec::new();
    let mut params: Vec<(&'static str, &'static str, f32)> = Vec::new();

    notes.push(format!(
        "Голос: {}, основной тон ~{:.0} Гц (диапазон {:.0}–{:.0} Гц).",
        p.voice_type.name_ru(),
        p.f0_hz,
        p.f0_low_hz,
        p.f0_high_hz
    ));
    if p.clipped {
        notes.push("Во время записи был перегруз — убавь усиление входа, иначе искажения останутся.".into());
    }

    // --- обрезной фильтр ---
    let boom = g.fixes.boom || p.rumble_db > -22.0;
    let hpf = ((0.75 * p.f0_low_hz).clamp(50.0, 110.0) + if boom { 10.0 } else { 0.0 }).round();
    enabled.push(("hpf", true));
    params.push(("hpf", "freq", hpf));
    params.push(("hpf", "slope", if boom { 24.0 } else { 18.0 }));
    notes.push(format!("Срез низа на {hpf:.0} Гц — ниже основного тона, голос не теряет низ, уходит гул и стук."));

    // --- шумодав и гейт ---
    let nr_on = g.fixes.noise || snr < 45.0;
    let nr_amt = match snr {
        x if x < 30.0 => 70.0,
        x if x < 40.0 => 50.0,
        x if x < 50.0 => 30.0,
        _ => 15.0,
    };
    enabled.push(("nr", nr_on));
    params.push(("nr", "amt", nr_amt));
    params.push(("nr", "sens", 50.0));
    let gate_on = u != Usage::Vocal && (g.fixes.noise || snr > 25.0);
    let gate_thr = (p.noise_db + (0.3 * snr).max(6.0)).clamp(-80.0, -20.0).round();
    enabled.push(("gate", gate_on));
    params.push(("gate", "thr", gate_thr));
    params.push(("gate", "range", if nr_on { -15.0 } else { -25.0 }));
    params.push(("gate", "att", 1.0));
    params.push(("gate", "hold", 80.0));
    params.push(("gate", "rel", 150.0));
    notes.push(format!(
        "Шум в паузах {:.0} дБ, речь на {:.0} дБ громче{}.",
        p.noise_db,
        snr,
        if nr_on { format!(" — шумодав {nr_amt:.0}%") } else { " — тихо, шумодав почти не нужен".into() }
    ));

    // --- вдохи ---
    let breath_on = g.fixes.breath || p.breaths_per_min > 4.0;
    enabled.push(("breath", breath_on));
    params.push(("breath", "amt", if radio { 60.0 } else { 45.0 }));
    params.push(("breath", "sens", 50.0));
    if p.breaths_per_min > 0.5 {
        notes.push(format!("Вдохов ~{:.0} в минуту{}.", p.breaths_per_min, if breath_on { " — приглушаю" } else { "" }));
    }

    // --- выравниватель громкости ---
    let lev_on = radio || u == Usage::Podcast || p.spread_db > 12.0 || g.fixes.level;
    let lev_target = -20.0;
    enabled.push(("lev", lev_on));
    params.push(("lev", "target", lev_target));
    params.push(("lev", "range", if p.spread_db > 14.0 { 12.0 } else { 9.0 }));
    params.push(("lev", "speed", if radio { 50.0 } else { 40.0 }));
    params.push(("lev", "floor", (p.noise_db + 10.0).clamp(-70.0, -30.0).round()));

    // --- резонансы ---
    let mut res = [ResBand { f: 0.0, q: 6.0, on: false }; 6];
    for (slot, def) in res.iter_mut().zip([250.0, 450.0, 800.0, 1_500.0, 2_800.0, 4_500.0]) {
        slot.f = def;
    }
    let max_prom = p.resonances.iter().fold(0.0f32, |m, r| m.max(r.prominence_db));
    let res_on = !p.resonances.is_empty() && (g.fixes.resonance || radio || max_prom > 4.0);
    for (slot, r) in res.iter_mut().zip(&p.resonances) {
        *slot = ResBand { f: r.freq_hz.round(), q: r.q.clamp(1.0, 20.0), on: true };
    }
    enabled.push(("res", res_on));
    params.push(("res", "depth", ((max_prom + 2.0) * k).clamp(4.0, 12.0).round()));
    params.push(("res", "sens", 50.0));
    params.push(("res", "speed", 50.0));
    if p.resonances.is_empty() {
        notes.push("Устойчивых резонансов не нашёл — спектр ровный.".into());
    } else {
        let list: Vec<String> = p.resonances.iter().map(|r| format!("{} (+{:.0} дБ)", fmt_hz(r.freq_hz), r.prominence_db)).collect();
        notes.push(format!("Резонансы (звенят во всей записи): {}{}.", list.join(", "), if res_on { " — гашу динамически, только когда звенят" } else { "" }));
    }

    // --- эквалайзер по разнице с целью ---
    let target = target_curve(&p.grid_hz, g, p.f0_hz);
    let voice = &p.ltas_smooth_db;
    let diff: Vec<f32> = target.iter().zip(voice).map(|(t, v)| t - v).collect(); // >0 — не хватает
    let exc_on = !a.natural && (radio || a.bright || a.air);

    let chest_f = (p.f0_hz * 1.4).clamp(120.0, 220.0).round();
    // Под «глубокий/радио» грудь не режем полкой: лишний низ снимает точечная вырезка «каши» выше.
    let low_floor = if a.deep { 1.0 } else if radio || a.warm { -1.0 } else { -4.0 };
    let low_g = (mean_in(&p.grid_hz, &diff, 80.0, chest_f * 1.3).clamp(-4.0, 5.0) * k).max(low_floor);
    let mud_lo = (chest_f * 1.6).max(200.0);
    let (mud_f, excess) = argmax_in(&p.grid_hz, &diff.iter().map(|d| -d).collect::<Vec<_>>(), mud_lo, 1_000.0);
    let mud_on = excess > 1.5;
    let (pres_f, lack) = argmax_in(&p.grid_hz, &diff, 2_500.0, 5_000.0);
    let air_lack = mean_in(&p.grid_hz, &diff, 8_000.0, 14_000.0);
    let air_g = (air_lack.clamp(0.0, 7.0) * k - if exc_on { 1.5 } else { 0.0 }).clamp(0.0, 6.0);
    let eq = [
        EqPoint { f: chest_f, g: (low_g * 2.0).round() / 2.0, q: 0.7, on: low_g.abs() >= 0.5 },
        EqPoint { f: mud_f.round(), g: -((excess * 0.7).clamp(1.5, 6.0) * k * 2.0).round() / 2.0, q: 1.4, on: mud_on },
        EqPoint { f: pres_f.round(), g: ((lack * 0.6).clamp(0.0, 5.0) * k * 2.0).round() / 2.0, q: 1.0, on: lack > 1.0 },
        EqPoint { f: if p.sibilance_hz > 8_000.0 { 12_000.0 } else { 10_000.0 }, g: (air_g * 2.0).round() / 2.0, q: 0.7, on: air_g >= 0.5 },
    ];
    enabled.push(("eq", eq.iter().any(|b| b.on)));
    let mut eq_text = Vec::new();
    for (b, name) in eq.iter().zip(["грудь", "«каша»", "присутствие", "воздух"]) {
        if b.on {
            eq_text.push(format!("{} {} {:+.1} дБ", name, fmt_hz(b.f), b.g));
        }
    }
    if !eq_text.is_empty() {
        notes.push(format!("Эквалайзер: {}.", eq_text.join(", ")));
    }

    // --- де-эссер ---
    let air_boost = eq[2].g.max(0.0) * 0.5 + eq[3].g.max(0.0) * 0.5 + if exc_on { 2.0 } else { 0.0 };
    let deess_on = g.fixes.sibilance || p.sibilance_excess_db > 3.0 || air_boost > 2.0;
    enabled.push(("deess", deess_on));
    params.push(("deess", "freq", p.sibilance_hz.clamp(3_000.0, 10_000.0).round()));
    params.push(("deess", "thr", (p.sibilance_band_db - 6.0 - p.sibilance_excess_db.clamp(0.0, 10.0) * 0.3).clamp(-50.0, -5.0).round()));
    params.push(("deess", "range", if p.sibilance_excess_db > 6.0 || g.fixes.sibilance { -9.0 } else { -6.0 }));
    notes.push(format!(
        "Свист «с/ш» около {}{}.",
        fmt_hz(p.sibilance_hz),
        if deess_on { " — де-эссер настроен точно на эту частоту" } else { "" }
    ));

    // --- компрессор ---
    let (ratio, mut depth, att, rel) = match u {
        Usage::Radio => (4.0, 10.0, 3.0, 80.0),
        Usage::Voiceover => (3.0, 7.0, 5.0, 100.0),
        Usage::Podcast => (3.0, 6.0, 8.0, 120.0),
        Usage::Stream => (3.5, 8.0, 5.0, 100.0),
        Usage::Vocal => (2.5, 6.0, 10.0, 150.0),
        Usage::Call => (4.0, 8.0, 5.0, 100.0),
    };
    if a.natural {
        depth *= 0.6;
    }
    if a.dense {
        depth *= 1.25;
    }
    depth *= k;
    let slope = 1.0 - 1.0 / ratio;
    let (median_in, loud_in) = if lev_on { (lev_target, lev_target + p.spread_db.min(8.0) * 0.6) } else { (p.median_db, p.median_db + p.spread_db) };
    // Детектор компрессора смешивает пик с RMS, на речи он читает на ~3 дБ ниже пика.
    let thr = (loud_in - depth / slope - 3.0).clamp(-50.0, -6.0).round();
    let target_rms = match u {
        Usage::Radio => -16.0,
        Usage::Call => -20.0,
        Usage::Vocal => -20.0,
        _ => -18.0,
    };
    let gr_median = ((median_in - thr) * slope).max(0.0);
    let makeup = (target_rms - (median_in - gr_median)).clamp(0.0, 24.0).round();
    enabled.push(("comp", true));
    params.push(("comp", "thr", thr));
    params.push(("comp", "ratio", ratio));
    params.push(("comp", "att", att));
    params.push(("comp", "rel", rel));
    params.push(("comp", "knee", 6.0));
    params.push(("comp", "makeup", makeup));
    params.push(("comp", "mix", if a.natural { 70.0 } else { 100.0 }));

    // --- мультибенд ---
    let mb_on = radio || a.dense;
    let xo = [160.0, 800.0, 4_000.0];
    let base = [(2.0, 20.0, 150.0), (2.5, 10.0, 100.0), (2.0, 5.0, 80.0), (3.0, 2.0, 60.0)];
    let mb = MbPlan {
        xo,
        bands: std::array::from_fn(|i| {
            let share_db = 10.0 * p.band_share[i].max(1e-4).log10();
            let level = median_in + share_db;
            MbBand {
                thr: (level + 3.0 - if a.dense { 3.0 } else { 0.0 }).clamp(-60.0, 0.0).round(),
                ratio: base[i].0,
                att: base[i].1,
                rel: base[i].2,
            }
        }),
    };
    enabled.push(("mb", mb_on));

    // --- параллельная компрессия: плотность без «задавленности» ---
    let ny_on = !a.natural && (radio || a.dense || u == Usage::Podcast);
    enabled.push(("ny", ny_on));
    params.push(("ny", "drive", if radio { 55.0 } else { 45.0 }));
    params.push(("ny", "blend", ((if a.dense { 40.0 } else { 30.0 }) * k / 0.82).clamp(10.0, 50.0).round()));
    params.push(("ny", "tone", if radio || a.deep || a.air { 45.0 } else { 30.0 }));
    params.push(("ny", "speed", 55.0));
    if ny_on {
        notes.push("Параллельная компрессия: подмешиваю сильно сжатую копию — тихие слоги подтянуты, атака живая.".into());
    }

    // --- порядок: для плотного эфирного звука тембр ставим после компрессии ---
    let post_tone = mb_on;
    if post_tone {
        // Де-эссер теперь слышит сигнал после компрессии и подъёма до целевой громкости.
        let lift = (target_rms - median_in).clamp(-6.0, 20.0);
        if let Some(t) = params.iter_mut().find(|p| p.0 == "deess" && p.1 == "thr") {
            t.2 = (t.2 + lift).clamp(-50.0, -5.0).round();
        }
        notes.push("Эквалайзер и де-эссер стоят после компрессии — как в эфирной стойке: грудь и воздух не выравниваются мультибендом.".into());
    }

    // --- эксайтер и сатурация ---
    enabled.push(("exc", exc_on));
    params.push(("exc", "freq", if a.bright { 4_000.0 } else { 5_000.0 }));
    params.push(("exc", "drive", if radio { 40.0 } else { 30.0 }));
    params.push(("exc", "mix", (if a.natural { 15.0 } else { 25.0 } * k / 0.82).clamp(5.0, 35.0).round()));
    let sat_on = !a.natural && u != Usage::Call && (radio || a.warm || a.dense);
    let sat_mode = if a.warm { "tube" } else { "tape" };
    enabled.push(("sat", sat_on));
    params.push(("sat", "drive", if radio { 25.0 } else { 20.0 }));
    params.push(("sat", "tone", 0.0));
    params.push(("sat", "mix", (40.0 * k / 0.82).clamp(10.0, 50.0).round()));

    // --- лимитер ---
    enabled.push(("lim", true));
    params.push(("lim", "ceil", -1.0));
    params.push(("lim", "rel", 50.0));
    params.push(("lim", "look", 0.5));

    if matches!(p.voice_type, VoiceType::Baritone | VoiceType::Bass) && radio {
        notes.push("Низкий голос — грудь подчёркиваю мягкой полкой, а не узким пиком, чтобы не бубнило.".into());
    }

    let predicted_db = voice.iter().zip(&p.grid_hz).map(|(v, &f)| v + eq_response_db(&eq, f)).collect();
    VoicePlan {
        enabled,
        params,
        eq,
        mb,
        res,
        sat_mode,
        exc_mode: "tube",
        post_tone,
        notes,
        target_db: target,
        predicted_db,
    }
}
