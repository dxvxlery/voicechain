//! «Подобрать под мой голос»: goals, a short recording, a report, then apply or compare.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{canvas, div, prelude::*, px, Context, Div, FontWeight, SharedString};
use serde_json::{json, Value};
use voicechain_chainstate::wizard::GoalsDto;
use voicechain_chainstate::ChainState;

use super::live::fin;
use super::model::*;
use super::paint::{fx, Al, Painter, Pt};
use super::theme::*;
use super::widgets::*;
use super::{Modal, Slot, Ui};
use crate::core::voice::{self, CaptureStatus};

const USAGE: [(&str, &str, &str); 6] = [
    ("stream", "Стрим", "Игры и трансляции: чисто, бодро, без лишнего шума"),
    ("podcast", "Подкаст", "Долгий разговор: ровно, тепло, не утомляет"),
    ("voiceover", "Озвучка", "Ролики и закадр: чисто, плотно, разборчиво"),
    ("radio", "Радио-диктор", "Глубокий плотный голос, как в эфире"),
    ("vocal", "Вокал", "Пение: бережно, без пережатия"),
    ("call", "Созвоны", "Discord, Zoom, Telegram: понятно и без шума"),
];
const ACC: [(&str, &str, &str); 6] = [
    ("deep", "Глубина и грудь", "Больше низа и «груди» в голосе"),
    ("warm", "Тепло", "Мягче и бархатнее"),
    ("bright", "Яркость и разборчивость", "Слова чётче, голос ближе"),
    ("air", "Воздух", "Лёгкий блеск сверху"),
    ("dense", "Плотность", "Ровный, «собранный» голос"),
    ("natural", "Естественность", "Как в жизни, минимум окраски"),
];
const FIX: [(&str, &str, &str); 6] = [
    ("noise", "Шум фона", "Вентилятор, улица, гул компьютера"),
    ("boom", "Гул и бубнение", "Голос «в бочке», слишком много низа"),
    ("sibilance", "Свист „с/ш“", "Резкие шипящие режут уши"),
    ("resonance", "Звон/резонансы", "Комната или микрофон звенят на одной ноте"),
    ("level", "Скачет громкость", "То тихо, то громко"),
    ("breath", "Слышно вдохи", "Вдохи между фразами слишком заметны"),
];
const TEXT: &str = "Шесть чашек горячего чая стоят на широком столе у раскрытого окна. Щедрый сосед принёс свежие сливы, черешню и сочные груши. Ранним утром рыбаки вышли в море, и сильный ветер шумел в парусах. Чистая речь звучит спокойно, ровно и разборчиво. Саша считает шаги, а старые часы на стене тихо тикают.";
const STEPS: [&str; 6] = ["Для чего", "Акцент", "Что мешает", "Микрофон", "Запись", "Отчёт"];
const SPEECH: f64 = 20.0;
const MIN: f64 = 12.0;
const MAX: f64 = 60.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Rec {
    #[default]
    Idle,
    Rec,
    Busy,
    Err,
}

type Job = Arc<Mutex<Option<Result<(Value, ChainState), String>>>>;

pub struct Wz {
    pub step: usize,
    pub rec: Rec,
    st: CaptureStatus,
    clip_until: Option<Instant>,
    last: Option<Instant>,
    report: Option<(Value, ChainState)>,
    err: String,
    job: Option<Job>,
    usage: &'static str,
    accents: BTreeSet<&'static str>,
    fixes: BTreeSet<&'static str>,
    pub strength: f64,
    mic: &'static str,
    room: &'static str,
}

impl Default for Wz {
    fn default() -> Self {
        Self {
            step: 0,
            rec: Rec::Idle,
            st: CaptureStatus::default(),
            clip_until: None,
            last: None,
            report: None,
            err: String::new(),
            job: None,
            usage: "radio",
            accents: BTreeSet::new(),
            fixes: BTreeSet::new(),
            strength: 70.0,
            mic: "none",
            room: "neutral",
        }
    }
}

impl Wz {
    pub fn busy(&self) -> bool {
        self.rec == Rec::Busy
    }

    fn goals(&self) -> Result<GoalsDto, String> {
        let flags = |list: &[(&str, &str, &str)], set: &BTreeSet<&str>| -> Value { list.iter().map(|(id, _, _)| (id.to_string(), json!(set.contains(id)))).collect::<serde_json::Map<_, _>>().into() };
        let v = json!({
            "usage": self.usage,
            "accents": flags(&ACC, &self.accents),
            "fixes": flags(&FIX, &self.fixes),
            "strength": self.strength / 100.0,
            "mic": self.mic,
            "room": self.room,
        });
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
}

pub fn open(ui: &mut Ui) {
    if ui.modal == Some(Modal::Wizard) {
        return;
    }
    let w = &mut ui.wz;
    w.step = 0;
    w.rec = Rec::Idle;
    w.report = None;
    w.err.clear();
    ui.modal = Some(Modal::Wizard);
}

pub fn cancel(ui: &mut Ui) {
    if ui.wz.rec == Rec::Rec {
        voice::capture_cancel(&ui.core);
    }
    ui.wz.rec = Rec::Idle;
    ui.wz.job = None;
}

pub fn close(ui: &mut Ui) {
    cancel(ui);
    ui.modal = None;
}

fn start(ui: &mut Ui) {
    ui.wz.err.clear();
    ui.wz.clip_until = None;
    match voice::capture_start(&ui.core) {
        Ok(()) => {
            ui.wz.rec = Rec::Rec;
            ui.wz.st = CaptureStatus { level_db: -120.0, noise_db: -120.0, ..Default::default() };
            ui.wz.last = None;
        }
        Err(e) => {
            ui.wz.rec = Rec::Err;
            ui.wz.err = e;
        }
    }
}

fn finish(ui: &mut Ui) {
    if ui.wz.rec != Rec::Rec {
        return;
    }
    let goals = match ui.wz.goals() {
        Ok(g) => g,
        Err(e) => {
            ui.wz.rec = Rec::Err;
            ui.wz.err = e;
            return;
        }
    };
    ui.wz.rec = Rec::Busy;
    let job: Job = Arc::default();
    let (j, core) = (job.clone(), ui.core.clone());
    std::thread::spawn(move || {
        let r = voice::capture_finish(&core, &goals).and_then(|rep| {
            let chain = rep.chain.clone();
            serde_json::to_value(&rep).map(|v| (v, chain)).map_err(|e| e.to_string())
        });
        *j.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    });
    ui.wz.job = Some(job);
}

pub fn poll(ui: &mut Ui) {
    let now = Instant::now();
    if ui.wz.rec == Rec::Rec && ui.wz.last.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(200)) {
        ui.wz.last = Some(now);
        match voice::capture_status(&ui.core) {
            Ok(st) => {
                if st.clipped {
                    ui.wz.clip_until = Some(now + Duration::from_millis(1500));
                }
                ui.wz.st = st;
                if st.seconds as f64 >= MAX {
                    finish(ui);
                }
            }
            Err(e) => {
                ui.wz.rec = Rec::Err;
                ui.wz.err = e;
            }
        }
    }
    let done = ui.wz.job.as_ref().and_then(|j| j.lock().ok().and_then(|mut g| g.take()));
    if let Some(r) = done {
        ui.wz.job = None;
        if ui.wz.rec != Rec::Busy {
            return;
        }
        match r {
            Ok(rep) => {
                ui.wz.report = Some(rep);
                ui.wz.rec = Rec::Idle;
                ui.wz.step = 5;
            }
            Err(e) => {
                ui.wz.rec = Rec::Err;
                ui.wz.err = e;
            }
        }
    }
}

fn apply(ui: &mut Ui) {
    let Some((_, ch)) = ui.wz.report.clone() else { return };
    ui.clear_solo();
    if ui.apply_chain(ch, Some("Под мой голос".into()), false) {
        close(ui);
        ui.toast("Готово: настройки подобраны под твой голос");
    }
}

fn compare(ui: &mut Ui) {
    let Some((_, ch)) = ui.wz.report.clone() else { return };
    if ui.ab_b {
        ui.slots[1] = Some(Slot { chain: ui.m.chain.clone(), name: ui.preset.clone(), dirty: ui.dirty });
        ui.ab_b = false;
    }
    ui.slots[1] = Some(Slot { chain: ch, name: Some("Под мой голос".into()), dirty: true });
    ui.switch_ab(true);
    if ui.ab_b {
        close(ui);
        ui.toast("A — как было, B — подобранное. Переключай A/B вверху и слушай");
    }
}

// ---------- view ----------

fn opts(list: &'static [(&'static str, &'static str, &'static str)], is_on: impl Fn(&str) -> bool, step: usize, cx: &mut Context<Ui>) -> Div {
    let mut g = div().grid().grid_cols(2).gap(px(8.0));
    for (i, (oid, name, d)) in list.iter().enumerate() {
        let on = is_on(oid);
        let oid: &'static str = oid;
        g = g.child(
            div()
                .id(gpui::ElementId::NamedInteger(SharedString::from(format!("wzo{step}")), i as u64))
                .flex()
                .items_start()
                .gap(px(10.0))
                .p(px(12.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(c(if on { T0 } else { LN2 }))
                .bg(c(if on { BG3 } else { BG }))
                .cursor_pointer()
                .hover(|s| s.border_color(c(LN3)))
                .child(
                    div()
                        .mt(px(2.0))
                        .size(px(14.0))
                        .flex_none()
                        .rounded(px(if step == 0 { 7.0 } else { 4.0 }))
                        .border_1()
                        .border_color(c(if on { T0 } else { LN3 }))
                        .bg(c(if on { T0 } else { BG }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().when(on, |d| d.size(px(6.0)).rounded_full().bg(c(0)))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(c(T0)).child(*name))
                        .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(c(T2)).child(*d)),
                )
                .on_click(cx.listener(move |ui, _, _, cx| {
                    let w = &mut ui.wz;
                    match step {
                        0 => w.usage = oid,
                        1 => {
                            if !w.accents.remove(oid) {
                                w.accents.insert(oid);
                            }
                        }
                        _ => {
                            if !w.fixes.remove(oid) {
                                w.fixes.insert(oid);
                            }
                        }
                    }
                    cx.notify();
                })),
        );
    }
    g
}

fn q(t: &str, sub: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(t.to_string()))
        .child(div().text_size(px(12.5)).text_color(c(T2)).child(sub.to_string()))
}

fn stat(label: &str, value: String, sub: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .p(px(12.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(c(LN))
        .bg(c(BG))
        .child(div().text_size(px(11.5)).text_color(c(T2)).child(label.to_string()))
        .child(div().text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).font_family(MONO_FONT).text_color(c(T0)).child(value))
        .when(!sub.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(c(T2)).child(sub)))
}

fn num(r: &Value, k: &str) -> f64 {
    r.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

fn arr(r: &Value, k: &str) -> Vec<f64> {
    r.get(k).and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default()
}

fn chart(r: &Value) -> impl IntoElement {
    let hz = arr(r, "gridHz");
    let sets: Vec<(Vec<f64>, u32, f64, Option<[f64; 2]>)> = [(arr(r, "voiceDb"), 0x707070, 1.5, None), (arr(r, "targetDb"), 0x818cf8, 1.5, Some([5.0, 4.0])), (arr(r, "predictedDb"), 0xededed, 2.0, None)]
        .into_iter()
        .filter(|(a, ..)| a.len() == hz.len() && hz.len() > 1)
        .collect();
    canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let mut p = Painter::new(b, win, app);
            let (w, h) = (p.w, p.h);
            p.grid_f(w, h);
            if sets.is_empty() {
                p.text(w / 2.0, h / 2.0, "нет данных для графика", c(T2), Al::C);
                return;
            }
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for (a, ..) in &sets {
                for v in a.iter().filter(|v| v.is_finite()) {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
            }
            lo = ((lo - 2.0) / 6.0).floor() * 6.0;
            hi = ((hi + 2.0) / 6.0).ceil() * 6.0;
            if hi - lo < 12.0 {
                hi = lo + 12.0;
            }
            let y = |v: f64| 10.0 + (hi - v) / (hi - lo) * (h - 30.0);
            let step = if hi - lo > 36.0 { 12.0 } else { 6.0 };
            let mut ticks = Vec::new();
            let mut v = hi;
            while v >= lo {
                ticks.push(v);
                v -= step;
            }
            p.grid_db(w, &ticks, y, " дБ");
            for (a, col, lw, dash) in &sets {
                let pts: Vec<Pt> = hz.iter().zip(a).map(|(f, v)| (fx(*f, w), y(fin(*v, lo)))).collect();
                p.line(&pts, c(*col), *lw, dash.as_ref().map(|d| &d[..]));
            }
        },
    )
    .w_full()
    .h(px(200.0))
}

pub fn render(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    let s = ui.wz.step;
    let head = Ui::dialog_head("Подобрать под мой голос", Some(format!("Шаг {} из {} · {}", s + 1, STEPS.len(), STEPS[s])), Some(Icon::Sparkle))
        .child(Ui::steps_bar(STEPS.len(), s))
        .child(div().w(px(8.0)))
        .child(close_x("wzX", "Закрыть", cx, |ui, _, cx| {
            if !ui.wz.busy() {
                close(ui);
            }
            cx.notify();
        }));
    let body_content = body(ui, cx);
    let foot = footer(ui, cx);
    let content = div()
        .flex()
        .flex_col()
        .min_h_0()
        .flex_1()
        .child(head)
        .child(div().id("wzBody").flex_1().min_h_0().overflow_y_scroll().p(px(20.0)).child(body_content))
        .child(foot);
    ui.dialog("wz", 780.0, None, content, cx, |ui, _, _| {
        if !ui.wz.busy() && ui.wz.rec != Rec::Rec {
            close(ui);
        }
    })
}

fn body(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let s = ui.wz.step;
    let d = div().flex().flex_col().gap(px(14.0));
    match s {
        0 => {
            let u = ui.wz.usage;
            d.child(q("Для чего тебе голос?", "От этого зависит, насколько плотным и громким будет звук.")).child(opts(&USAGE, |id| id == u, 0, cx))
        }
        1 => {
            let a = ui.wz.accents.clone();
            d.child(q("На что сделать акцент?", "Можно выбрать несколько или ни одного.")).child(opts(&ACC, |id| a.contains(id), 1, cx))
        }
        2 => {
            let f = ui.wz.fixes.clone();
            d.child(q("Что мешает сейчас?", "Отметь то, что слышишь сам. Остальное подбор найдёт по записи.")).child(opts(&FIX, |id| f.contains(id), 2, cx))
        }
        3 => {
            let cur = ui.wz.mic;
            let open = ui.open_dd.as_deref() == Some("wzMic");
            let items = mic_models()
                .iter()
                .map(|m| {
                    let id = m.id;
                    dd_item(m.name, id == cur, act(move |ui, _, cx| {
                        ui.wz.mic = id;
                        cx.notify();
                    }))
                })
                .collect();
            let room = ui.wz.room;
            let rooms = mic_rooms()
                .iter()
                .map(|r| {
                    let id = r.id;
                    seg_item(r.name, id == room, act(move |ui, _, cx| {
                        ui.wz.room = id;
                        cx.notify();
                    }))
                })
                .collect();
            let t = Target::Wz;
            let info = ui.tinfo(t);
            d.child(q("Микрофон и комната", "Необязательно. Если микрофона нет в списке — оставь «Без коррекции»."))
                .child(div().flex().flex_col().gap(px(6.0)).child(h6("Микрофон")).child(dropdown("wzMic", mic_model(cur).name, open, false, items, cx)))
                .child(div().flex().flex_col().gap(px(6.0)).child(h6("Комната")).child(seg("wzRoom", rooms, true, false, cx)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(h6("Насколько заметно менять звук"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().w(px(70.0)).text_size(px(12.0)).text_color(c(T2)).child("Бережно"))
                                .child(slider("wzStr", t, info, ui, cx))
                                .child(div().w(px(60.0)).text_size(px(11.5)).font_family(MONO_FONT).text_color(c(T1)).text_right().child(format!("{} %", info.v.round()))),
                        )
                        .child(note("Влево — лёгкая чистка, вправо — смелая обработка.", true)),
                )
        }
        4 => match ui.wz.rec {
            Rec::Rec => rec_view(ui),
            Rec::Busy => d.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(40.0))
                    .child(div().text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child("Слушаю запись и подбираю настройки…"))
                    .child(note("Это займёт несколько секунд. Пока ничего не меняется.", true)),
            ),
            Rec::Err => d
                .child(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .border_1()
                        .border_color(ca(ERR, 0.5))
                        .bg(ca(ERR, 0.08))
                        .child(icon(Icon::Err, 16.0, ERR))
                        .child(div().flex().flex_col().gap(px(3.0)).child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).child("Не получилось разобрать запись")).child(note(if ui.wz.err.is_empty() { "Неизвестная ошибка".to_string() } else { ui.wz.err.clone() }, false))),
                )
                .child(note("Проверь, что выбран нужный микрофон и уровень на входе шевелится, и запиши ещё раз.", true)),
            Rec::Idle => {
                let li = |n: &str, parts: &[(&str, bool)]| div().flex().gap(px(8.0)).child(div().w(px(16.0)).flex_none().text_size(px(13.0)).text_color(c(T2)).child(n.to_string())).child(rich(parts, 13.0, T1));
                let sp = format!("около {} секунд речи.", SPEECH as i32);
                let mut d = d
                    .child(q("Запись голоса", ""))
                    .child(li("1.", &[("Сначала", false), ("помолчи 3 секунды", true), ("— так слышно фон комнаты.", false)]))
                    .child(li("2.", &[("Потом", false), ("прочитай вслух текст,", true), ("который появится, обычным голосом — как будешь говорить в эфире. Нужно", false), (&sp, false)]))
                    .child(li("3.", &[("Нажми «Готово». Ничего не поменяется, пока не нажмёшь «Применить» в отчёте.", false)]));
                if !ui.running {
                    d = d.child(div().text_size(px(12.5)).text_color(c(WARN)).child("Звук сейчас не запущен — запись будет пустой. Проверь микрофон слева."));
                }
                d
            }
        },
        _ => report_view(ui),
    }
}

fn rec_view(ui: &mut Ui) -> Div {
    let st = ui.wz.st;
    let sec = fin(st.seconds as f64, 0.0);
    let sp = fin(st.speech_seconds as f64, 0.0);
    let quiet = sec < 3.0;
    let lv = fin(st.level_db as f64, -120.0);
    let (ph, phs) = if quiet {
        ("Помолчи 3 секунды".to_string(), format!("Слушаю фон комнаты… ещё {} с", (3.0 - sec).ceil().max(1.0)))
    } else if sp >= SPEECH {
        ("Хватит — жми «Готово»".to_string(), "Речи достаточно. Можно дочитать до конца".to_string())
    } else {
        ("Читай текст вслух".to_string(), "Обычным голосом, как в эфире. Дочитал — начни сначала".to_string())
    };
    let n = ((lv + 60.0) / 60.0).clamp(0.0, 1.0);
    let clip = ui.wz.clip_until.is_some_and(|t| Instant::now() < t);
    let noise = fin(st.noise_db as f64, -120.0);
    let row = |label: &str, bar: Div, v: String| {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(div().w(px(70.0)).text_size(px(12.0)).text_color(c(T2)).child(label.to_string()))
            .child(div().flex_1().child(bar))
            .child(div().w(px(70.0)).text_size(px(11.5)).font_family(MONO_FONT).text_color(c(T1)).text_right().child(v))
    };
    let prog = (sp / SPEECH).clamp(0.0, 1.0) as f32;
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(div().size(px(10.0)).rounded_full().bg(c(ERR)))
                .child(div().flex().flex_col().child(div().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(ph)).child(div().text_size(px(12.0)).text_color(c(T2)).child(phs))),
        )
        .child(div().p(px(16.0)).rounded(px(10.0)).bg(c(BG)).border_1().border_color(c(LN)).text_size(px(16.0)).line_height(px(26.0)).text_color(c(if quiet { T3 } else { T0 })).child(TEXT))
        .child(row("Уровень", div().child(meter(n, n, 6.0)), if lv <= -119.0 { "—".into() } else { db_txt(lv) }))
        .child(row(
            "Речь",
            div().h(px(6.0)).rounded(px(3.0)).bg(c(BG3)).overflow_hidden().child(div().h_full().w(gpui::relative(prog)).bg(c(if sp >= MIN { OK } else { T1 }))),
            format!("{} / {} с", sp.floor(), SPEECH),
        ))
        .when(clip, |d| d.child(div().text_size(px(12.5)).text_color(c(WARN)).child("Перегруз — говори чуть тише или убавь «Усиление» слева")))
        .child(note(
            format!(
                "Идёт запись: {} с. «Готово» станет доступно после {} с речи, на {}-й секунде запись закончится сама.{}",
                sec.floor(),
                MIN,
                MAX,
                if noise > -119.0 && !quiet { format!(" Фон: {}.", db_txt(noise)) } else { String::new() }
            ),
            true,
        ))
}

fn report_view(ui: &mut Ui) -> Div {
    let Some((r, _)) = ui.wz.report.clone() else { return div() };
    let vt = r.get("voiceType").and_then(Value::as_str).unwrap_or("голос").to_string();
    let mut ch = vt.chars();
    let vt = ch.next().map(|f| f.to_uppercase().collect::<String>() + ch.as_str()).unwrap_or_default();
    let snr = num(&r, "snr");
    let sib = num(&r, "sibilanceHz");
    let bpm = num(&r, "breathsPerMin");
    let speech = num(&r, "speechDb");
    let res = r.get("resonances").and_then(Value::as_array).cloned().unwrap_or_default();
    let notes: Vec<String> = r.get("notes").and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let mut tags = div().flex().flex_wrap().gap(px(6.0));
    if res.is_empty() {
        tags = tags.child(note("не нашлось", true));
    }
    for x in &res {
        let f = x.get("f").and_then(Value::as_f64).unwrap_or(0.0);
        let pr = x.get("prom").and_then(Value::as_f64).unwrap_or(0.0);
        tags = tags.child(div().h(px(24.0)).px(px(10.0)).flex().items_center().rounded(px(12.0)).border_1().border_color(c(LN2)).text_size(px(12.0)).font_family(MONO_FONT).text_color(c(T1)).child(format!("{} · +{pr:.1} дБ", fmt_hz(f))));
    }
    let lg = |col: u32| div().w(px(14.0)).h(px(3.0)).rounded(px(2.0)).bg(c(col)).ml(px(6.0));
    let mut d = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap(px(12.0))
                .child(div().flex().flex_col().child(h6("Тип голоса")).child(div().text_size(px(24.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(vt)))
                .child(div().text_size(px(12.5)).text_color(c(T2)).child(format!(
                    "основной тон {} Гц · диапазон {}–{} Гц",
                    fin(num(&r, "f0"), 0.0).round(),
                    fin(num(&r, "f0Low"), 0.0).round(),
                    fin(num(&r, "f0High"), 0.0).round()
                ))),
        )
        .child(
            div()
                .grid()
                .grid_cols(4)
                .gap(px(8.0))
                .child(stat("Шум фона", if num(&r, "noiseDb").is_finite() { db_txt(num(&r, "noiseDb")) } else { "—".into() }, if speech.is_finite() { format!("голос {}", db_txt(speech)) } else { String::new() }))
                .child(stat(
                    "Голос громче шума",
                    if snr.is_finite() { format!("{} дБ", snr.round()) } else { "—".into() },
                    if snr >= 30.0 { "хорошо" } else if snr >= 18.0 { "терпимо" } else { "шумно" }.into(),
                ))
                .child(stat("Шипящие", if sib > 0.0 { format!("около {}", fmt_hz(sib)) } else { "—".into() }, "«с», «ш», «щ»".into()))
                .child(stat("Вдохов в минуту", if bpm.is_finite() { format!("{}", bpm.round()) } else { "—".into() }, String::new())),
        )
        .child(div().flex().flex_col().gap(px(6.0)).child(h6("Звенящие частоты")).child(tags))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().flex().items_center().gap(px(6.0)).text_size(px(12.0)).text_color(c(T2)).child(lg(0x707070)).child("Ваш голос").child(lg(0x818cf8)).child("Цель").child(lg(T0)).child("После"))
                .child(chart(&r)),
        );
    if !notes.is_empty() {
        let mut ul = div().flex().flex_col().gap(px(4.0));
        for n in notes {
            ul = ul.child(div().flex().gap(px(8.0)).child(div().text_color(c(T2)).child("•")).child(note(n, false)));
        }
        d = d.child(ul);
    }
    d
}

fn footer(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let s = ui.wz.step;
    let f = div().flex().flex_none().items_center().gap(px(8.0)).px(px(16.0)).py(px(12.0)).border_t_1().border_color(c(LN));
    let nav = |f: Div, next: Option<gpui::Stateful<Div>>, back: bool, cx: &mut Context<Ui>| {
        let mut f = f.child(link("wzCancel", "Отмена", cx, |ui, _, cx| {
            close(ui);
            cx.notify();
        }))
        .child(div().flex_1());
        if back {
            f = f.child(btn("wzBack", Kind::Normal, cx, |ui, _, cx| {
                ui.wz.step = ui.wz.step.saturating_sub(1);
                if ui.wz.rec == Rec::Err {
                    ui.wz.rec = Rec::Idle;
                }
                cx.notify();
            }).child("Назад"));
        }
        if let Some(n) = next {
            f = f.child(n);
        }
        f
    };
    let next = |label: &'static str, cx: &mut Context<Ui>| {
        btn("wzNext", Kind::Primary, cx, |ui, _, cx| {
            ui.wz.step += 1;
            ui.open_dd = None;
            cx.notify();
        })
        .child(label)
    };
    match s {
        0..=2 => {
            let n = next("Дальше", cx);
            nav(f, Some(n), s > 0, cx)
        }
        3 => {
            let n = next("Дальше — запись", cx);
            nav(f, Some(n), true, cx)
        }
        4 => match ui.wz.rec {
            Rec::Rec => {
                let ok = fin(ui.wz.st.speech_seconds as f64, 0.0) >= MIN;
                f.child(btn("wzCancelRec", Kind::Normal, cx, |ui, _, cx| {
                    cancel(ui);
                    cx.notify();
                }).child("Отменить запись"))
                    .child(div().flex_1())
                    .child(if ok {
                        btn("wzDone", Kind::Primary, cx, |ui, _, cx| {
                            finish(ui);
                            cx.notify();
                        })
                        .child("Готово")
                    } else {
                        btn_off("wzDone", Kind::Primary).child("Готово")
                    })
            }
            Rec::Busy => f.child(div().flex_1()),
            Rec::Err => {
                let n = btn("wzStart", Kind::Primary, cx, |ui, _, cx| {
                    start(ui);
                    cx.notify();
                })
                .child("Записать заново");
                nav(f, Some(n), true, cx)
            }
            Rec::Idle => {
                let n = btn("wzStart", Kind::Primary, cx, |ui, _, cx| {
                    start(ui);
                    cx.notify();
                })
                .child(div().size(px(8.0)).rounded_full().bg(c(ERR)))
                .child("Начать запись");
                nav(f, Some(n), true, cx)
            }
        },
        _ => f
            .child(btn("wzAgain", Kind::Normal, cx, |ui, _, cx| {
                ui.wz.step = 4;
                ui.wz.rec = Rec::Idle;
                ui.wz.report = None;
                cx.notify();
            }).child("Повторить"))
            .child(div().flex_1())
            .child(with_tip(
                btn("wzCompare", Kind::Normal, cx, |ui, _, cx| {
                    compare(ui);
                    cx.notify();
                })
                .child("Сравнить"),
                "A — как сейчас, B — подобранное. Переключай A/B вверху",
            ))
            .child(btn("wzApply", Kind::Primary, cx, |ui, _, cx| {
                apply(ui);
                cx.notify();
            }).child("Применить")),
    }
}
