//! The graph of each module in the editor: drawing, and the drags, wheel and clicks on it.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{CursorStyle, Modifiers, Window};
use serde_json::json;
use voicechain_dsp::match_centres;

use super::live::{fb, fin, Live, HN};
use super::model::*;
use super::paint::{fx, spec_y, xf, Al, Painter, Pt};
use super::theme::*;
use super::{Drag, Ui};

const PILL_W: f64 = 54.0;
const PILL_H: f64 = 24.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PillPart {
    On,
    Solo,
}

#[derive(Clone, Copy, Debug)]
pub struct Pill {
    pub i: usize,
    pub on: [f64; 4],
    pub solo: Option<[f64; 4]>,
    pub above: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Mark {
    pub on: bool,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub f: f64,
    pub prom: f64,
}

/// What the last paint left for the mouse handlers.
#[derive(Default)]
pub struct VizGeo {
    pub pill: Option<Pill>,
    pub marks: [Mark; 6],
}

#[derive(Clone, Copy, Debug)]
pub struct VizState {
    pub eq_sel: usize,
    pub mb_sel: usize,
    pub res_sel: usize,
    pub deq_sel: usize,
    pub hov: i32,
    pub pill_hov: Option<PillPart>,
    pub xo_hov: i32,
    pub msat_hov: i32,
    pub wf_hov: i32,
    pub xo_drag: Option<usize>,
    pub lev_floor: bool,
    /// Alt + hold on a band: the solo to go back to.
    pub alt_solo: Option<Option<usize>>,
    pub cursor: CursorStyle,
}

impl Default for VizState {
    fn default() -> Self {
        Self {
            eq_sel: 2,
            mb_sel: 0,
            res_sel: 0,
            deq_sel: 0,
            hov: -1,
            pill_hov: None,
            xo_hov: -1,
            msat_hov: -1,
            wf_hov: -1,
            xo_drag: None,
            lev_floor: false,
            alt_solo: None,
            cursor: CursorStyle::Arrow,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum VKind {
    /// A plain drag: `move` maps the pointer to the module's parameter.
    Plain,
    Band(usize),
    Xo(usize),
    AltHold,
}

#[derive(Clone, Copy, Debug)]
pub struct VDrag {
    pub id: &'static str,
    pub ox: f64,
    pub oy: f64,
    pub w: f64,
    pub h: f64,
    pub dx: f64,
    pub dy: f64,
    pub kind: VKind,
}

/// Everything a module's drawing reads.
pub struct Ctx<'a> {
    pub m: &'a Model,
    pub l: &'a Live,
    pub v: VizState,
    pub solo: Option<(&'static str, usize)>,
    pub live: bool,
    pub sr: f64,
    pub geo: &'a RefCell<VizGeo>,
}

impl Ctx<'_> {
    fn solo_of(&self, id: &str) -> Option<usize> {
        self.solo.filter(|(s, _)| *s == id).map(|(_, i)| i)
    }
}

fn hexa(col: u32, a: f32) -> gpui::Hsla {
    ca(col, a)
}

fn on_col(on: bool, col: u32) -> u32 {
    if on { col } else { 0x555555 }
}

fn txt_col(on: bool, col: u32) -> u32 {
    if on { col } else { 0x707070 }
}

fn tag(p: &mut Painter, x: f64, y: f64, t: &str, col: u32, al: Al) {
    p.text(x, y, t, c(col), al);
}

fn big(p: &mut Painter, x: f64, y: f64, t: &str, col: u32) {
    p.text_with(x, y + 14.0, t, c(col), Al::L, 24.0, 600.0);
}

fn small(p: &mut Painter, x: f64, y: f64, t: &str, col: u32, al: Al) {
    p.text_with(x, y, t, c(col), al, 10.0, 400.0);
}

fn fmtp(m: &Model, id: &str, key: &str) -> String {
    match pspec(id, key) {
        Some(ps) => fmt_val(ps, m.val(id, key)),
        None => String::new(),
    }
}

fn fmt_unit_db(v: f64) -> String {
    fmt_num(&PSpec { key: "", label: "", unit: Unit::Db, log: false, signed: false, bipolar: false, choices: None, fmt: None }, v)
}

pub fn spec_pts(arr: &[f64], w: f64, map: &impl Fn(f64) -> f64) -> Vec<Pt> {
    arr.iter().enumerate().map(|(i, v)| (fx(fb(i), w), map(*v))).collect()
}

/// The voice spectrum behind a graph: before (grey) and after (white).
pub fn spectrum(p: &mut Painter, l: &Live, live: bool, w: f64, h: f64, faint: bool, no_after: bool) {
    let map = spec_y(h);
    let b = spec_pts(&l.bef, w, &map);
    p.fill_under(&b, h, ca(0xffffff, if faint { 0.03 } else { 0.06 }));
    p.line(&b, c(if faint { 0x2a2a2a } else { 0x3d3d3d }), 1.0, None);
    if live && !no_after {
        let a = spec_pts(&l.aft, w, &map);
        p.fill_under(&a, h, Painter::vgrad(ca(0xededed, if faint { 0.08 } else { 0.2 }), ca(0xededed, 0.0)));
        p.line(&a, if faint { ca(0xededed, 0.35) } else { c(0xededed) }, if faint { 1.0 } else { 1.6 }, None);
    }
}

fn hist_x(w: f64, n: usize) -> (f64, f64) {
    let st = w / (HN - 1) as f64;
    (st, w - (n.max(1) - 1) as f64 * st)
}

fn freqs_lin(n: usize, sr: f64) -> Vec<f64> {
    freqs(n, sr)
}

fn pill_icon(p: &mut Painter, kind: PillPart, x: f64, y: f64, col: u32) {
    let colh = c(col);
    let arc = |p: &mut Painter, a0: f64, a1: f64| {
        let pts: Vec<Pt> = (0..=20)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f64 / 20.0;
                (x + 5.5 * a.cos(), y + 1.0 + 5.5 * a.sin())
            })
            .collect();
        p.line(&pts, colh, 1.6, None);
    };
    use std::f64::consts::PI;
    match kind {
        PillPart::On => {
            arc(p, -PI / 2.0 + 0.75, PI * 1.5 - 0.75);
            p.seg(x, y - 6.0, x, y + 0.5, colh, 1.6, None);
        }
        PillPart::Solo => {
            arc(p, PI, 2.0 * PI);
            p.rrect(x - 7.0, y + 0.5, 3.4, 6.0, 1.2, Some(colh), None);
            p.rrect(x + 3.6, y + 0.5, 3.4, 6.0, 1.2, Some(colh), None);
        }
    }
}

fn draw_pill(p: &mut Painter, cx: &Ctx, x0: f64, cy: f64, w: f64, idx: usize, on: bool, solo: Option<bool>, col: u32) {
    let pw = if solo.is_some() { PILL_W } else { 28.0 };
    let x = (x0 - pw / 2.0).clamp(4.0, (w - pw - 4.0).max(4.0));
    let above = cy - 18.0 - PILL_H >= 4.0;
    let y = if above { cy - 18.0 - PILL_H } else { cy + 18.0 };
    p.rrect(x, y, pw, PILL_H, 7.0, Some(ca(0x0e0e0e, 0.94)), Some((c(0x353535), 1.0)));
    let r1 = [x + 2.0, y + 2.0, if solo.is_some() { 24.0 } else { pw - 4.0 }, PILL_H - 4.0];
    if cx.v.pill_hov == Some(PillPart::On) {
        p.rrect(r1[0], r1[1], r1[2], r1[3], 5.0, Some(c(0x262626)), None);
    }
    pill_icon(p, PillPart::On, r1[0] + r1[2] / 2.0, r1[1] + r1[3] / 2.0 - 1.0, if on { col } else { 0x6b6b6b });
    let mut r2o = None;
    if let Some(s) = solo {
        let r2 = [x + 28.0, y + 2.0, 24.0, PILL_H - 4.0];
        if s || cx.v.pill_hov == Some(PillPart::Solo) {
            p.rrect(r2[0], r2[1], r2[2], r2[3], 5.0, Some(c(if s { col } else { 0x262626 })), None);
        }
        pill_icon(p, PillPart::Solo, r2[0] + r2[2] / 2.0, r2[1] + r2[3] / 2.0 - 1.0, if s { 0 } else { T1 });
        r2o = Some(r2);
    }
    cx.geo.borrow_mut().pill = Some(Pill { i: idx, on: r1, solo: r2o, above });
}

fn pill_hit(geo: &VizGeo, x: f64, y: f64) -> Option<(usize, PillPart)> {
    let p = geo.pill?;
    let inr = |r: [f64; 4]| x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3];
    if inr(p.on) {
        Some((p.i, PillPart::On))
    } else if p.solo.is_some_and(inr) {
        Some((p.i, PillPart::Solo))
    } else {
        None
    }
}

fn solo_shade(p: &mut Painter, w: f64, h: f64, x1: f64, x2: f64, col: u32, text: &str) {
    let (x1, x2) = (x1.clamp(0.0, w), x2.clamp(0.0, w));
    p.rect(0.0, 0.0, x1, h, ca(0, 0.58));
    p.rect(x2, 0.0, w - x2, h, ca(0, 0.58));
    p.rect(x1, 0.0, x2 - x1, h, hexa(col, 0.06));
    if x1 > 0.5 {
        p.seg(x1, 0.0, x1, h, hexa(col, 0.7), 1.0, Some(&[3.0, 3.0]));
    }
    if x2 < w - 0.5 {
        p.seg(x2, 0.0, x2, h, hexa(col, 0.7), 1.0, Some(&[3.0, 3.0]));
    }
    if !text.is_empty() {
        tag(p, w - 10.0, 14.0, text, col, Al::R);
    }
}

fn eq_solo_range(m: &Model, i: usize) -> (f64, f64) {
    let f = m.bv("eq", i, "f");
    match EQ_TYPES[i] {
        "ls" => (FMIN, f),
        "hs" => (f, FMAX),
        _ => {
            let k = 1.0 / (2.0 * m.bv("eq", i, "q").max(0.3));
            let r = (1.0 + k * k).sqrt();
            (f * (r - k), f * (r + k))
        }
    }
}

fn eq_y(h: f64) -> impl Fn(f64) -> f64 {
    move |g| h / 2.0 - g / 18.0 * (h * 0.42)
}

fn eq_hit(m: &Model, x: f64, y: f64, w: f64, h: f64) -> i32 {
    let ey = eq_y(h);
    let mut best = -1;
    let mut bd = 24.0;
    for i in 0..4 {
        let d = (fx(m.bv("eq", i, "f"), w) - x).hypot(ey(m.bv("eq", i, "g")) - y);
        if d < bd {
            bd = d;
            best = i as i32;
        }
    }
    best
}

fn mb_y(h: f64) -> impl Fn(f64) -> f64 {
    move |db| 44.0 + (-db) / 60.0 * (h - 70.0)
}

fn mb_yi(y: f64, h: f64) -> f64 {
    -(y - 44.0) / (h - 70.0) * 60.0
}

fn mb_at(m: &Model, x: f64, w: f64) -> usize {
    let f = xf(x, w);
    let n = m.mb_count();
    let xo = m.xo();
    for i in 0..n - 1 {
        if xo.get(i).is_some_and(|x| f < *x) {
            return i;
        }
    }
    n - 1
}

fn mb_xo_hit(m: &Model, x: f64, w: f64) -> i32 {
    let n = m.mb_count();
    let xo = m.xo();
    let mut best = -1;
    let mut bd = 7.0;
    for k in 0..n.saturating_sub(1) {
        let d = (fx(xo.get(k).copied().unwrap_or(FMAX), w) - x).abs();
        if d < bd {
            bd = d;
            best = k as i32;
        }
    }
    best
}

fn mb_center(m: &Model, i: usize, w: f64) -> f64 {
    let (lo, hi) = m.mb_edges(i);
    (fx(lo, w) + fx(hi, w)) / 2.0
}

fn lev_side(w: f64) -> f64 {
    if w > 560.0 { 150.0 } else { 0.0 }
}

fn exc_side(w: f64) -> f64 {
    if w > 560.0 { 190.0 } else { 0.0 }
}

fn res_y(h: f64) -> impl Fn(f64) -> f64 {
    move |db| 64.0 + (-db) / 18.0 * (h * 0.42)
}

fn res_cut(m: &Model, l: &Live, live: bool, i: usize) -> f64 {
    if m.on("res") && live && m.bon("res", i) { (-l.rss.get(i).copied().unwrap_or(0.0)).min(18.0) } else { 0.0 }
}

fn res_hit(m: &Model, l: &Live, live: bool, x: f64, y: f64, w: f64, h: f64) -> i32 {
    let ry = res_y(h);
    let mut best = -1;
    let mut bd = 16.0;
    for i in 0..m.bands("res").len() {
        let d = (fx(m.bv("res", i, "f"), w) - x).hypot(ry(-res_cut(m, l, live, i)) - y);
        if d < bd {
            bd = d;
            best = i as i32;
        }
    }
    best
}

fn deq_y(h: f64) -> impl Fn(f64) -> f64 {
    move |db| h * 0.42 - db / 18.0 * (h * 0.36)
}

fn deq_yi(y: f64, h: f64) -> f64 {
    -(y - h * 0.42) / (h * 0.36) * 18.0
}

fn deq_hit(m: &Model, x: f64, y: f64, w: f64, h: f64) -> i32 {
    let ry = deq_y(h);
    let mut best = -1;
    let mut bd = 16.0;
    for i in 0..m.bands("deq").len() {
        let d = (fx(m.bv("deq", i, "f"), w) - x).hypot(ry(m.bv("deq", i, "range")) - y);
        if d < bd {
            bd = d;
            best = i as i32;
        }
    }
    best
}

fn msat_hit(m: &Model, x: f64, w: f64) -> i32 {
    let d0 = (fx(m.v("msat", "lo"), w) - x).abs();
    let d1 = (fx(m.v("msat", "hi"), w) - x).abs();
    if d0 < 8.0 && d0 <= d1 {
        0
    } else if d1 < 8.0 {
        1
    } else {
        -1
    }
}

fn breath_thr(m: &Model, l: &Live) -> f64 {
    l.breath_ref() - (24.0 - 14.0 * m.v("breath", "sens") / 100.0)
}

fn sat_shape(mode: &str, x: f64) -> f64 {
    match mode {
        "tube" => (x + 0.3).tanh() - 0.3f64.tanh(),
        "hard" => x.clamp(-1.0, 1.0),
        _ => x.tanh(),
    }
}

/// Text under the graph.
pub fn hint(id: &str) -> &'static str {
    match id {
        "gate" => "Тяни зелёную линию — порог. Зелёным отмечено время, когда гейт пропускает голос.",
        "nr" => "Пунктир — шум, который модуль нашёл сам. Закрашено — сколько убрано. Колесо мыши — сила.",
        "hpf" => "Тяни влево-вправо — частота среза. Всё, что левее кривой, убирается.",
        "deess" => "Фиолетовая полоса — где живут «с» и «ш». Тяни её по частоте.",
        "eq" => "Тяни цветные точки, колесо мыши — ширина. Над точкой: ⏻ — выключить полосу, наушники — слушать только её. Двойной клик — вкл/выкл, Alt + зажать — соло, пока держишь.",
        "mb" => "Вертикальные линии — границы полос, тяни их. Тяни полосу вверх-вниз — порог, колесо мыши — степень. Над полосой: ⏻ и соло. Двойной клик — вкл/выкл, Alt + зажать — соло, пока держишь.",
        "comp" => "Тяни по графику влево-вправо — порог, колесо мыши — степень. Справа видно, насколько сжимается голос.",
        "sat" => "Кривая показывает, как звук «скругляется». Справа — какие гармоники добавляются. Колесо мыши — драйв.",
        "lim" => "Белая линия — уровень на выходе, красное — где лимитер срезал пики. Тяни пунктир — потолок.",
        "breath" => "Цветом отмечены найденные вдохи. Пунктир — граница: всё тише неё и похожее на шум считается вдохом. Тяни пунктир вверх-вниз — чувствительность, колесо мыши — насколько тише.",
        "lev" => "Серая — уровень голоса, белая — после выравнивания. Тяни линию цели вверх-вниз; нижний пунктир — порог паузы, тише него громкость не трогается. Колесо мыши — запас.",
        "res" => "Точки — частоты, где голос может гудеть или «звенеть». Тяни точку по частоте, колесо мыши — ширина. Над точкой ⏻ — включить или выключить, двойной клик — то же. Заливка — сколько срезано прямо сейчас.",
        "clar" => "Подсвечена полоса, где модуль подчёркивает начала согласных. Тяни её по частоте, колесо мыши — сила.",
        "chest" => "Закрашено слева — ноты, которым добавляются обертона, справа — куда эти обертона ложатся. Белая линия — сколько настоящего низа убрано. Тяни по графику — частота, колесо мыши — плотность.",
        "msat" => "Три полосы, у каждой свой драйв — чем ярче, тем сильнее. Тяни вертикальные линии — границы, колесо мыши над полосой — её драйв.",
        "deq" => "Точки — полосы. Тяни точку: влево-вправо — частота, вверх-вниз — глубина (ниже нуля срезает, выше — подтягивает). Колесо мыши — ширина. Двойной клик — вкл/выкл. Пунктир — сколько полоса может изменить, когда сработает.",
        "refeq" => "Сплошная кривая — поправка, которая звучит сейчас, пунктир — полная разница с образцом. Колесо мыши — сила подстройки.",
        "exc" => "Белая кривая — каким станет верх, пунктир — добавленная часть: она начинается от частоты среза. Тяни по графику влево-вправо — частота, колесо мыши — драйв. Справа — какие обертона добавляются.",
        "mic" => "Белая кривая — какую поправку модуль вносит в звук. Пунктиры — из чего она сложена: микрофон, комната и близость. Кривые примерные. Колесо мыши — сила.",
        "ny" => "Слева — насколько сжата копия сейчас и за последние секунды. Справа — сколько копии подмешано под чистый голос и её «улыбка». Колесо мыши — подмес.",
        _ => "",
    }
}

// ---------- drawing ----------

pub fn draw(id: &str, p: &mut Painter, cx: &Ctx) {
    cx.geo.borrow_mut().pill = None;
    let (w, h) = (p.w, p.h);
    let m = cx.m;
    let l = cx.l;
    let col = spec(id).color;
    let on = m.on(id);
    match id {
        "gate" => {
            let map = |db: f64| 10.0 + (-db) / 80.0 * (h - 30.0);
            let hs = &l.hist;
            let (st, x0) = hist_x(w, hs.len());
            p.grid_db(w, &[0.0, -20.0, -40.0, -60.0, -80.0], map, " дБ");
            for (i, q) in hs.iter().enumerate() {
                if q.go {
                    p.rect(x0 + i as f64 * st - st / 2.0, 0.0, st + 1.0, h - 20.0, hexa(col, 0.08));
                }
            }
            let a: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| (x0 + i as f64 * st, map(fin(q.i, -80.0).clamp(-80.0, 0.0)))).collect();
            p.line(&a, c(0x555555), 1.2, None);
            let b: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| (x0 + i as f64 * st, map((fin(q.i, -80.0) + if on { q.gg } else { 0.0 }).clamp(-80.0, 0.0)))).collect();
            p.line(&b, c(0xededed), 1.5, None);
            let ty = map(m.v("gate", "thr"));
            p.seg(0.0, ty, w, ty, c(on_col(on, col)), 1.5, Some(&[5.0, 4.0]));
            tag(p, w - 8.0, ty - 10.0, &format!("Порог {}", fmtp(m, "gate", "thr")), on_col(on, col), Al::R);
            tag(p, 8.0, h - 8.0, "серая — вход   белая — после гейта", 0x4a4a4a, Al::L);
        }
        "nr" => {
            let map = spec_y(h);
            p.grid_f(w, h);
            p.grid_db(w, &[-20.0, -40.0, -60.0, -80.0], &map, " дБ");
            spectrum(p, l, cx.live, w, h, false, true);
            let red = if cx.live && on { l.gs("nr") } else { 0.0 };
            let nf = spec_pts(&l.nzf, w, &map);
            if red < -0.1 {
                let rd: Vec<Pt> = l.nzf.iter().enumerate().map(|(i, v)| (fx(fb(i), w), map(v + red))).collect();
                let mut poly = nf.clone();
                poly.extend(rd.iter().rev().copied());
                p.poly(&poly, hexa(col, 0.16));
                p.line(&rd, hexa(col, 0.5), 1.0, None);
            }
            p.line(&nf, c(col), 1.5, Some(&[4.0, 4.0]));
            if cx.live {
                let a = spec_pts(&l.aft, w, &map);
                p.line(&a, c(0xededed), 1.6, None);
            }
            let t = if on { format!("Шум найден автоматически · убрано {:.0} дБ", red.abs()) } else { "Модуль выключен".into() };
            tag(p, 10.0, 14.0, &t, if on { col } else { 0x707070 }, Al::L);
        }
        "hpf" => {
            let ry = |db: f64| 14.0 + (-db) / 48.0 * (h - 40.0);
            p.grid_f(w, h);
            spectrum(p, l, cx.live, w, h, true, false);
            p.grid_db(w, &[0.0, -12.0, -24.0, -36.0, -48.0], ry, " дБ");
            let pts: Vec<Pt> = (0..=220).map(|i| {
                let f = FMIN * (FMAX / FMIN).powf(i as f64 / 220.0);
                (fx(f, w), ry(hpf_raw(m, f).max(-48.0)))
            }).collect();
            let mut poly = pts.clone();
            poly.push((w, ry(0.0)));
            poly.push((0.0, ry(0.0)));
            p.poly(&poly, hexa(col, 0.12));
            p.line(&pts, c(on_col(on, col)), 2.0, None);
            let x = fx(m.v("hpf", "freq"), w);
            let y = ry(-3.0);
            p.dot(x, y, 6.0, Some(c(on_col(on, col))), None);
            tag(p, x + 12.0, y - 12.0, &format!("{} · {} дБ/окт", fmtp(m, "hpf", "freq"), m.v("hpf", "slope")), txt_col(on, col), Al::L);
        }
        "deess" => {
            let f = m.v("deess", "freq");
            let hw = 2f64.powf(m.v("deess", "width") / 2.0);
            let (x1, x2) = (fx(f / hw, w), fx(f * hw, w));
            let gw = w - 28.0;
            p.rect(x1, 0.0, x2 - x1, h, hexa(col, 0.1));
            p.grid_f(w, h);
            p.grid_db(w, &[-20.0, -40.0, -60.0, -80.0], spec_y(h), " дБ");
            spectrum(p, l, cx.live, w, h, false, false);
            p.seg(fx(f, w), 0.0, fx(f, w), h, hexa(col, 0.7), 1.0, Some(&[3.0, 3.0]));
            tag(p, fx(f, w) + 8.0, 14.0, &format!("Шипящие · {}", fmtp(m, "deess", "freq")), txt_col(on, col), Al::L);
            let gh = (h - 40.0) * (-(if cx.live && on { l.gs("deess") } else { 0.0 }) / 20.0).clamp(0.0, 1.0);
            p.rect(gw + 10.0, 10.0, 8.0, h - 40.0, c(0x1a1a1a));
            p.rect(gw + 10.0, 10.0, 8.0, gh, c(col));
        }
        "eq" => draw_eq(p, cx, w, h),
        "mb" => draw_mb(p, cx, w, h),
        "comp" => draw_comp(p, cx, w, h),
        "sat" => draw_sat(p, cx, w, h),
        "lim" => {
            let map = |db: f64| 12.0 + (-db) / 36.0 * (h - 30.0);
            let hs = &l.hist;
            let (st, x0) = hist_x(w, hs.len());
            p.grid_db(w, &[0.0, -6.0, -12.0, -18.0, -24.0, -30.0], map, " дБ");
            for (i, q) in hs.iter().enumerate() {
                if on && q.l < -0.05 {
                    p.rect(x0 + i as f64 * st, map(0.0), st.max(1.0), (-q.l).min(36.0) / 36.0 * (h - 30.0), hexa(col, 0.55));
                }
            }
            let pts: Vec<Pt> = hs.iter().enumerate().filter(|(_, q)| q.o.is_finite()).map(|(i, q)| (x0 + i as f64 * st, map(q.o.clamp(-36.0, 0.0)))).collect();
            p.line(&pts, c(0xededed), 1.4, None);
            let cy = map(m.v("lim", "ceil"));
            p.seg(0.0, cy, w, cy, c(on_col(on, col)), 1.5, Some(&[5.0, 4.0]));
            tag(p, w - 8.0, cy - 10.0, &format!("Потолок {}", fmtp(m, "lim", "ceil")), txt_col(on, col), Al::R);
            if pts.is_empty() {
                tag(p, 10.0, h - 10.0, "оба выхода выключены — уровень не виден", 0x4a4a4a, Al::L);
            }
        }
        "breath" => {
            let map = |db: f64| 12.0 + (-db) / 80.0 * (h - 34.0);
            let hs = &l.hist;
            let (st, x0) = hist_x(w, hs.len());
            let lon = on && cx.live;
            p.grid_db(w, &[0.0, -20.0, -40.0, -60.0, -80.0], map, " дБ");
            let mut count = 0;
            let mut prev = false;
            for (i, q) in hs.iter().enumerate() {
                let b = lon && q.b < -0.5;
                if b {
                    p.rect(x0 + i as f64 * st - st / 2.0, 0.0, st + 1.0, h - 22.0, hexa(col, 0.16));
                }
                if b && !prev {
                    count += 1;
                }
                prev = b;
            }
            let a: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| (x0 + i as f64 * st, map(fin(q.i, -80.0).clamp(-80.0, 0.0)))).collect();
            p.line(&a, c(0x555555), 1.2, None);
            let b: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| (x0 + i as f64 * st, map((fin(q.i, -80.0) + if lon { fin(q.b, 0.0) } else { 0.0 }).clamp(-80.0, 0.0)))).collect();
            p.line(&b, c(0xededed), 1.5, None);
            let ty = map(breath_thr(m, l).clamp(-80.0, 0.0));
            p.seg(0.0, ty, w, ty, c(on_col(on, col)), 1.5, Some(&[5.0, 4.0]));
            tag(p, w - 8.0, ty - 10.0, &format!("Граница вдоха · чувствительность {}", fmtp(m, "breath", "sens")), txt_col(on, col), Al::R);
            let now = lon && l.gs("breath") < -0.5;
            let t = if !on {
                "Модуль выключен".to_string()
            } else if now {
                format!("Вдох — тише на {:.1} дБ", l.gs("breath").abs())
            } else {
                format!("Вдохов за 8 с: {count} · тише на {}", fmtp(m, "breath", "amt").replace('−', ""))
            };
            tag(p, 10.0, 14.0, &t, if now { col } else { T1 }, Al::L);
            tag(p, 8.0, h - 8.0, "серая — вход   белая — после   цветом — вдохи", 0x4a4a4a, Al::L);
        }
        "lev" => draw_lev(p, cx, w, h),
        "res" => draw_res(p, cx, w, h),
        "clar" => {
            let f = m.v("clar", "focus");
            let g = m.v("clar", "amt") / 100.0 * CLAR_MAX_DB;
            let ry = |db: f64| h * 0.55 - db / 10.0 * (h * 0.42);
            let (x1, x2) = (fx(f / 1.68, w), fx(f * 1.68, w));
            p.rect(x1, 0.0, x2 - x1, h, hexa(col, if on { 0.08 } else { 0.03 }));
            p.grid_f(w, h);
            spectrum(p, l, cx.live, w, h, true, false);
            p.grid_db(w, &[8.0, 4.0, 0.0, -4.0], ry, " дБ");
            let cf = coef("pk", f.min(cx.sr * 0.45), g, 0.95, cx.sr);
            let pts: Vec<Pt> = freqs_lin(220, cx.sr).into_iter().map(|fr| (fx(fr, w), ry(mag_db(&cf, fr, cx.sr)))).collect();
            p.fill_under(&pts, ry(0.0), hexa(col, if on { 0.12 } else { 0.04 }));
            p.line(&pts, c(on_col(on, col)), 1.6, Some(&[5.0, 3.0]));
            p.seg(0.0, ry(0.0), w, ry(0.0), c(if on { 0xededed } else { 0x555555 }), 1.6, None);
            let x = fx(f, w);
            p.dot(x, ry(g), 6.0, Some(c(on_col(on, col))), None);
            tag(p, x + 10.0, ry(g) - 14.0, &format!("{} · до +{:.1} дБ", fmtp(m, "clar", "focus"), g), txt_col(on, col), Al::L);
            tag(p, 10.0, 14.0, if on { "Белая линия — гласные, их тембр не меняется. Пунктир — подъём в момент согласной" } else { "Модуль выключен" }, 0x707070, Al::L);
        }
        "chest" => {
            let f = m.v("chest", "freq");
            let a = m.v("chest", "amt") / 100.0;
            let ry = |db: f64| h * 0.45 - db / 9.0 * (h * 0.4);
            p.rect(fx(40.0, w), 0.0, fx(f, w) - fx(40.0, w), h, hexa(col, if on { 0.14 } else { 0.04 }));
            p.rect(fx(f, w), 0.0, fx(f * 4.0, w) - fx(f, w), h, hexa(col, if on { 0.04 + 0.12 * a as f32 } else { 0.03 }));
            p.grid_f(w, h);
            spectrum(p, l, cx.live, w, h, true, false);
            p.grid_db(w, &[6.0, 0.0, -6.0], ry, " дБ");
            let sh = coef("ls", (f * 1.2).min(cx.sr * 0.45), -6.0 * m.v("chest", "tight") / 100.0, 0.7, cx.sr);
            let pts: Vec<Pt> = freqs_lin(200, cx.sr).into_iter().map(|fr| (fx(fr, w), ry(mag_db(&sh, fr, cx.sr)))).collect();
            p.line(&pts, c(if on { 0xededed } else { 0x555555 }), 1.8, None);
            let n0 = f * 0.7;
            for (n, k) in [(1.0, 1.0), (2.0, a * 0.8), (3.0, a * 0.55)] {
                let x = fx(n0 * n, w);
                let y0 = ry(0.0);
                let hh = (h * 0.38) * k;
                let fill = if n == 1.0 { ca(0xededed, if on { 0.55 } else { 0.25 }) } else { hexa(col, if on { 0.85 } else { 0.25 }) };
                p.rect(x - 3.0, y0 - hh, 6.0, hh, fill);
                if n > 1.0 && k > 0.05 {
                    tag(p, x, y0 - hh - 10.0, &format!("{}×", n as i32), T1, Al::C);
                }
            }
            let x = fx(f, w);
            p.seg(x, 0.0, x, h - 20.0, hexa(col, 0.7), 1.0, Some(&[3.0, 3.0]));
            tag(p, x + 8.0, 34.0, &format!("ноты ниже {}", fmtp(m, "chest", "freq")), txt_col(on, col), Al::L);
            let t = if on {
                format!("Плотность {}{}", fmtp(m, "chest", "amt"), if m.v("chest", "tight") >= 0.5 { format!(" · низ {}", fmtp(m, "chest", "tight")) } else { String::new() })
            } else {
                "Модуль выключен".into()
            };
            tag(p, 10.0, 14.0, &t, 0x707070, Al::L);
        }
        "msat" => {
            let lo = m.v("msat", "lo");
            let xl = fx(lo, w);
            let xh = fx(m.v("msat", "hi").max(lo * 2.0), w);
            let bands = [(0.0, xl, "dlo", "Низ · тепло"), (xl, xh, "dmid", "Середина · плотность"), (xh, w, "dhi", "Верх · блеск")];
            for (a, b, k, _) in bands {
                p.rect(a, 0.0, b - a, h, hexa(col, if on { 0.04 + 0.26 * (m.v("msat", k) / 100.0) as f32 } else { 0.03 }));
            }
            p.grid_f(w, h);
            spectrum(p, l, cx.live, w, h, true, false);
            for (i, x) in [xl, xh].into_iter().enumerate() {
                let hot = cx.v.msat_hov == i as i32;
                p.seg(x, 0.0, x, h - 20.0, hexa(col, if hot { 1.0 } else { 0.7 }), if hot { 2.0 } else { 1.2 }, None);
            }
            for (a, b, k, n) in bands {
                let cxm = (a + b) / 2.0;
                tag(p, cxm, h * 0.42, n, if on { 0xededed } else { 0x707070 }, Al::C);
                tag(p, cxm, h * 0.42 + 18.0, &format!("драйв {}", fmtp(m, "msat", k)), txt_col(on, col), Al::C);
            }
            let t = if on { format!("{} · смесь {} · границы {} и {}", fmtp(m, "msat", "mode"), fmtp(m, "msat", "mix"), fmtp(m, "msat", "lo"), fmtp(m, "msat", "hi")) } else { "Модуль выключен".into() };
            tag(p, 10.0, 14.0, &t, 0x707070, Al::L);
        }
        "deq" => draw_deq(p, cx, w, h),
        "refeq" => {
            let k = m.v("refeq", "amt") / 100.0;
            let ry = |db: f64| h / 2.0 - db / 12.0 * (h * 0.42);
            p.grid_f(w, h);
            spectrum(p, l, cx.live, w, h, true, false);
            p.grid_db(w, &[9.0, 6.0, 3.0, 0.0, -3.0, -6.0, -9.0], ry, " дБ");
            if !m.ref_has_curve() {
                tag(p, w / 2.0, h / 2.0 - 22.0, "Загрузи образец и запиши свой голос — справа", 0x707070, Al::C);
                return;
            }
            let g = m.gains();
            let centres = match_centres();
            let full: Vec<Pt> = centres.iter().zip(&g).map(|(f, v)| (fx(*f as f64, w), ry(*v))).collect();
            let now: Vec<Pt> = centres.iter().zip(&g).map(|(f, v)| (fx(*f as f64, w), ry(v * k))).collect();
            p.line(&full, hexa(col, 0.55), 1.2, Some(&[4.0, 3.0]));
            p.fill_under(&now, ry(0.0), hexa(col, if on { 0.12 } else { 0.04 }));
            p.line(&now, c(if on { 0xededed } else { 0x555555 }), 2.0, None);
            for (x, y) in &now {
                p.dot(*x, *y, 2.5, Some(c(on_col(on, col))), None);
            }
            let name = m.s("refeq", "name");
            let t = if on { format!("Образец: {} · сила {}", if name.is_empty() { "без имени" } else { name }, fmtp(m, "refeq", "amt")) } else { "Модуль выключен".into() };
            tag(p, 10.0, 14.0, &t, txt_col(on, col), Al::L);
        }
        "exc" => draw_exc(p, cx, w, h),
        "mic" => draw_mic(p, cx, w, h),
        "ny" => draw_ny(p, cx, w, h),
        _ => {}
    }
}

fn draw_eq(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("eq");
    let sel = cx.v.eq_sel.min(3);
    let ey = eq_y(h);
    p.grid_f(w, h);
    spectrum(p, cx.l, cx.live, w, h, true, false);
    p.grid_db(w, &[12.0, 6.0, 0.0, -6.0, -12.0], &ey, " дБ");
    let fs: Vec<f64> = (0..=180).map(|k| FMIN * (FMAX / FMIN).powf(k as f64 / 180.0)).collect();
    for i in 0..4 {
        if m.bon("eq", i) {
            let pts: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ey(eq_band_db(m, i, *f, cx.sr)))).collect();
            p.line(&pts, hexa(EQC[i], if i == sel { 0.7 } else { 0.28 }), 1.0, None);
        }
    }
    let pts: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ey((0..4).map(|i| eq_band_db(m, i, *f, cx.sr)).sum()))).collect();
    let mut poly = pts.clone();
    poly.push((w, ey(0.0)));
    poly.push((0.0, ey(0.0)));
    p.poly(&poly, ca(0xededed, 0.06));
    p.line(&pts, c(if on { 0xededed } else { 0x555555 }), 2.0, None);
    let solo = cx.solo_of("eq");
    if let Some(si) = solo {
        let (lo, hi) = eq_solo_range(m, si);
        solo_shade(p, w, h, fx(lo, w), fx(hi, w), EQC[si], &format!("СОЛО · {}", EQ_NAMES[si]));
    }
    for i in 0..4 {
        let (x, y) = (fx(m.bv("eq", i, "f"), w), ey(m.bv("eq", i, "g")));
        let s = i == sel;
        let bon = m.bon("eq", i);
        let col = if bon { EQC[i] } else { 0x5a5a5a };
        let r = if s { 9.0 } else { 7.0 };
        if solo == Some(i) {
            p.dot(x, y, r + 5.0, None, Some((hexa(EQC[i], 0.55), 2.0)));
        }
        p.dot(x, y, r, Some(c(if s && bon { col } else { 0x0a0a0a })), Some((c(col), 2.0)));
        p.text_with(x, y + 0.5, &(i + 1).to_string(), c(if s && bon { 0 } else { col }), Al::C, 10.0, 600.0);
    }
    let pi = if cx.v.hov >= 0 { (cx.v.hov as usize).min(3) } else { sel };
    draw_pill(p, cx, fx(m.bv("eq", pi, "f"), w), ey(m.bv("eq", pi, "g")), w, pi, m.bon("eq", pi), Some(solo == Some(pi)), EQC[pi]);
    let (bx, by) = (fx(m.bv("eq", sel, "f"), w), ey(m.bv("eq", sel, "g")));
    let above = cx.geo.borrow().pill.is_some_and(|pl| pl.above);
    let pill_on_sel = pi == sel;
    let mut ly = if pill_on_sel { if above { by + 24.0 } else { by + 54.0 } } else if by < 40.0 { by + 24.0 } else { by - 22.0 };
    if ly > h - 18.0 {
        ly = if pill_on_sel && above { by - 56.0 } else { by - 22.0 };
    }
    let fp = |k: &str| band_spec("eq").iter().find(|s| s.key == k).map(|s| fmt_num(s, m.bv("eq", sel, k))).unwrap_or_default();
    let lt = format!("{} · {} · {}{}", EQ_NAMES[sel], fp("f"), fp("g"), if m.bon("eq", sel) { "" } else { " · выкл" });
    let half = p.text_width(&lt, 11.0, 500.0) / 2.0 + 8.0;
    tag(p, bx.clamp(half, half.max(w - half)), ly, &lt, if m.bon("eq", sel) { EQC[sel] } else { 0x707070 }, Al::C);
}

fn draw_mb(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("mb");
    let n = m.mb_count();
    let sel = cx.v.mb_sel.min(n - 1);
    let my = mb_y(h);
    let act = cx.live && on;
    let solo = cx.solo_of("mb");
    p.grid_f(w, h);
    spectrum(p, cx.l, cx.live, w, h, true, false);
    p.grid_db(w, &[0.0, -20.0, -40.0, -60.0], &my, " дБ");
    for i in 0..n {
        let bon = m.bon("mb", i);
        let (lo, hi) = m.mb_edges(i);
        let (x1, x2) = (fx(lo, w), fx(hi, w));
        let s = i == sel;
        let col = if bon { MBC[i] } else { 0x5a5a5a };
        let cxm = (x1 + x2) / 2.0;
        p.rect(x1, 0.0, x2 - x1, h, hexa(col, if s { 0.11 } else { 0.05 }));
        let ty = my(m.bv("mb", i, "thr"));
        let gr = if bon && act { (-cx.l.mbs[i]).min(24.0) } else { 0.0 };
        if gr > 0.05 {
            let gh = gr / 24.0 * (h * 0.35);
            p.rect(x1 + 3.0, ty, x2 - x1 - 6.0, gh, hexa(col, 0.28));
            p.seg(x1 + 3.0, ty + gh, x2 - 3.0, ty + gh, hexa(col, 0.85), 1.2, None);
        }
        p.seg(x1 + 3.0, ty, x2 - 3.0, ty, c(if on { col } else { 0x555555 }), if s { 2.0 } else { 1.4 }, if bon { None } else { Some(&[4.0, 3.0]) });
        p.dot(cxm, ty, if s { 7.0 } else { 5.0 }, Some(c(if s && bon { col } else { 0x0a0a0a })), Some((c(col), 2.0)));
        let nm = mb_name(i, n);
        let wide = x2 - x1 - 8.0 > p.text_width(&nm, 11.0, 500.0);
        tag(p, cxm, 12.0, if wide { &nm } else { "" }, col, Al::C);
        if !wide {
            tag(p, cxm, 12.0, &(i + 1).to_string(), col, Al::C);
        }
        let ratio = band_spec("mb").iter().find(|s| s.key == "ratio").map(|s| fmt_num(s, m.bv("mb", i, "ratio"))).unwrap_or_default();
        let sub = if !bon { "выкл".to_string() } else if solo == Some(i) { "СОЛО".into() } else if gr > 0.05 { format!("−{gr:.1}") } else { ratio };
        tag(p, cxm, 27.0, &sub, if solo == Some(i) || gr > 0.05 { col } else { 0x707070 }, Al::C);
    }
    if let Some(si) = solo.filter(|s| *s < n) {
        let (lo, hi) = m.mb_edges(si);
        let (x1, x2) = (fx(lo, w), fx(hi, w));
        p.rect(0.0, 0.0, x1, h, ca(0, 0.58));
        p.rect(x2, 0.0, w - x2, h, ca(0, 0.58));
        p.rrect(x1 + 0.75, 0.75, x2 - x1 - 1.5, h - 1.5, 0.0, None, Some((hexa(MBC[si], 0.8), 1.5)));
    }
    let xo = m.xo();
    for k in 0..n - 1 {
        let x = fx(xo.get(k).copied().unwrap_or(FMAX), w).round() + 0.5;
        let hot = cx.v.xo_hov == k as i32 || cx.v.xo_drag == Some(k);
        p.seg(x, 36.0, x, h - 18.0, if hot { c(0xededed) } else { ca(0xededed, 0.38) }, if hot { 2.0 } else { 1.0 }, None);
        p.rrect(x - 4.0, h - 40.0, 8.0, 16.0, 3.0, Some(c(if hot { 0xededed } else { 0x8a8a8a })), None);
        if hot {
            tag(p, x + 9.0, h - 32.0, &fmt_hz(xo[k]), 0xededed, Al::L);
        }
    }
    let pi = if cx.v.hov >= 0 && (cx.v.hov as usize) < n { cx.v.hov as usize } else { sel };
    draw_pill(p, cx, mb_center(m, pi, w), my(m.bv("mb", pi, "thr")), w, pi, m.bon("mb", pi), Some(solo == Some(pi)), MBC[pi]);
    if !on {
        tag(p, 10.0, h - 52.0, "Модуль выключен — включи переключателем справа вверху", 0x707070, Al::L);
    }
}

fn draw_comp(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("comp");
    let col = spec("comp").color;
    let (thr, ratio, knee) = (m.v("comp", "thr"), m.v("comp", "ratio"), m.v("comp", "knee"));
    let s = (h - 28.0).min(w * 0.5);
    let (x0, y0) = (14.0, 12.0);
    let xm = |d: f64| x0 + (d + 60.0) / 60.0 * s;
    let ym = |d: f64| y0 + s - (d + 60.0) / 60.0 * s;
    let mut d = -60.0;
    while d <= 0.0 {
        p.seg(xm(d) + 0.5, y0, xm(d) + 0.5, y0 + s, c(0x181818), 1.0, None);
        p.seg(x0, ym(d) + 0.5, x0 + s, ym(d) + 0.5, c(0x181818), 1.0, None);
        small(p, xm(d) + 3.0, y0 + s + 9.0, &minus(format!("{}", d as i32)), 0x4a4a4a, Al::L);
        d += 12.0;
    }
    p.seg(xm(-60.0), ym(-60.0), xm(0.0), ym(0.0), c(0x2b2b2b), 1.0, Some(&[4.0, 4.0]));
    p.seg(xm(thr), y0, xm(thr), y0 + s, hexa(col, 0.45), 1.0, Some(&[3.0, 3.0]));
    let pts: Vec<Pt> = (0..=120).map(|i| {
        let d = -60.0 + i as f64 * 0.5;
        (xm(d), ym(comp_out(d, thr, ratio, knee).clamp(-60.0, 0.0)))
    }).collect();
    p.line(&pts, c(on_col(on, col)), 2.0, None);
    tag(p, xm(thr) + 6.0, y0 + 10.0, &format!("Порог {} · {}", fmtp(m, "comp", "thr"), fmtp(m, "comp", "ratio")), txt_col(on, col), Al::L);
    let gr = if cx.live && on { cx.l.gs("comp") } else { 0.0 };
    if cx.live && on && cx.l.in_l.is_finite() && cx.l.in_l > -60.0 {
        let mut xi = thr;
        if gr < -0.05 {
            let mut d = -60.0;
            while d <= 0.0 {
                xi = d;
                if comp_out(d, thr, ratio, knee) - d <= gr {
                    break;
                }
                d += 0.25;
            }
        } else {
            xi = (thr - knee / 2.0).min(cx.l.in_l.clamp(-60.0, 0.0));
        }
        p.dot(xm(xi), ym(comp_out(xi, thr, ratio, knee).clamp(-60.0, 0.0)), 5.0, Some(c(0xffffff)), None);
    }
    let rx = x0 + s + 32.0;
    let rw = w - rx - 14.0;
    if rw < 60.0 {
        return;
    }
    tag(p, rx, y0 + 8.0, "Сжатие сейчас", 0x707070, Al::L);
    big(p, rx, y0 + 20.0, &fmt_unit_db(gr), on_col(on, col));
    let by = y0 + 62.0;
    let bh = h - by - 18.0;
    let bmap = |d: f64| by + (-d) / 24.0 * bh;
    for d in [0.0, -6.0, -12.0, -18.0, -24.0] {
        let y = bmap(d).round() + 0.5;
        p.seg(rx, y, rx + rw, y, c(0x181818), 1.0, None);
        small(p, rx + rw - 22.0, y - 7.0, &minus(format!("{}", d as i32)), 0x4a4a4a, Al::L);
    }
    let hs = &cx.l.hist;
    let bst = rw / (HN - 1) as f64;
    let bx0 = rx + rw - (hs.len().max(1) - 1) as f64 * bst;
    let mut sm = 0.0;
    let gp: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| {
        sm += ((if on { q.c } else { 0.0 }) - sm) * 0.35;
        (bx0 + i as f64 * bst, bmap(sm.clamp(-24.0, 0.0)))
    }).collect();
    if gp.len() > 1 {
        let mut poly = vec![(gp[0].0, by)];
        poly.extend(gp.iter().copied());
        poly.push((gp[gp.len() - 1].0, by));
        p.poly(&poly, hexa(col, 0.22));
        p.line(&gp, c(col), 1.5, None);
    }
}

fn draw_sat(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("sat");
    let col = spec("sat").color;
    let s = (h - 28.0).min(w * 0.5);
    let (x0, y0) = (14.0, 12.0);
    let xm = |v: f64| x0 + (v + 1.0) / 2.0 * s;
    let ym = |v: f64| y0 + s - (v + 1.0) / 2.0 * s;
    for v in [-1.0, -0.5, 0.0, 0.5, 1.0] {
        p.seg(xm(v) + 0.5, y0, xm(v) + 0.5, y0 + s, c(0x181818), 1.0, None);
        p.seg(x0, ym(v) + 0.5, x0 + s, ym(v) + 0.5, c(0x181818), 1.0, None);
    }
    p.seg(xm(-1.0), ym(-1.0), xm(1.0), ym(1.0), c(0x2b2b2b), 1.0, Some(&[4.0, 4.0]));
    let mode = m.s("sat", "mode").to_string();
    let gd = 1.0 + m.v("sat", "drive") / 100.0 * 6.0;
    let nm = sat_shape(&mode, gd).abs().max(sat_shape(&mode, -gd).abs());
    let mx = m.v("sat", "mix") / 100.0;
    let pts: Vec<Pt> = (0..=200).map(|i| {
        let x = -1.0 + i as f64 / 100.0;
        (xm(x), ym(((1.0 - mx) * x + mx * sat_shape(&mode, x * gd) / nm).clamp(-1.0, 1.0)))
    }).collect();
    p.line(&pts, c(on_col(on, col)), 2.0, None);
    tag(p, x0 + 6.0, y0 + 10.0, &format!("{} · драйв {}", fmtp(m, "sat", "mode"), fmtp(m, "sat", "drive")), txt_col(on, col), Al::L);
    let rx = x0 + s + 32.0;
    let rw = w - rx - 14.0;
    if rw < 80.0 {
        return;
    }
    tag(p, rx, y0 + 8.0, "Добавленные гармоники", 0x707070, Al::L);
    let amt = if on { m.v("sat", "drive") / 100.0 * mx } else { 0.0 };
    let bh = h - y0 - 70.0;
    let bw = rw / 8.0;
    for n in 2..=9 {
        let odd = n % 2 == 1;
        let nf = n as f64;
        let hv = match mode.as_str() {
            "tape" => if odd { 0.9 / (nf - 1.0) } else { 0.1 / nf },
            "tube" => if odd { 0.35 / nf } else { 0.95 / (nf - 1.0) },
            _ => if odd { 0.9 / nf.sqrt() } else { 0.03 },
        };
        let bhh = bh * (hv * amt * 1.6).clamp(0.0, 1.0);
        let bx = rx + (n - 2) as f64 * bw + 4.0;
        p.rect(bx, y0 + 34.0, bw - 8.0, bh, c(0x161616));
        p.rect(bx, y0 + 34.0 + bh - bhh, bw - 8.0, bhh, hexa(col, if odd { 0.85 } else { 0.55 }));
        small(p, bx + (bw - 8.0) / 2.0, y0 + 46.0 + bh, &format!("{n}×"), 0x4a4a4a, Al::C);
    }
}

fn draw_lev(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on_m = m.on("lev");
    let col = spec("lev").color;
    let on = on_m && cx.live;
    let rw = lev_side(w);
    let gw = w - rw;
    let map = |db: f64| 12.0 + (-db) / 80.0 * (h - 34.0);
    let hs = &cx.l.hist;
    let st = gw / (HN - 1) as f64;
    let x0 = gw - (hs.len().max(1) - 1) as f64 * st;
    p.grid_db(gw, &[0.0, -10.0, -20.0, -30.0, -40.0, -50.0, -60.0, -70.0], map, " дБ");
    let floor = m.v("lev", "floor");
    let target = m.v("lev", "target");
    let fy = map(floor);
    p.rect(0.0, fy, gw, (h - 22.0 - fy).max(0.0), ca(0xffffff, 0.03));
    p.seg(0.0, fy, gw, fy, c(if cx.v.lev_floor { T1 } else { 0x5a5a5a }), 1.0, Some(&[2.0, 4.0]));
    tag(p, gw - 8.0, fy + 11.0, &format!("Пауза тише {} — громкость замирает", fmtp(m, "lev", "floor")), 0x5a5a5a, Al::R);
    let ty = map(target);
    p.rect(0.0, map(target + 3.0), gw, map(target - 3.0) - map(target + 3.0), hexa(col, 0.07));
    let r = |q: &super::live::Hist| fin(q.r, -80.0).clamp(-80.0, 0.0);
    let a: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| (x0 + i as f64 * st, map(r(q)))).collect();
    p.line(&a, c(0x555555), 1.2, None);
    let b: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| (x0 + i as f64 * st, map((r(q) + if on { fin(q.lv, 0.0) } else { 0.0 }).clamp(-80.0, 0.0)))).collect();
    p.line(&b, c(0xededed), 1.5, None);
    p.seg(0.0, ty, gw, ty, c(on_col(on_m, col)), 1.5, Some(&[5.0, 4.0]));
    tag(p, gw - 8.0, ty - 10.0, &format!("Цель {}", fmtp(m, "lev", "target")), txt_col(on_m, col), Al::R);
    tag(p, 8.0, h - 8.0, "серая — вход   белая — после автогромкости", 0x4a4a4a, Al::L);
    if rw == 0.0 {
        return;
    }
    let rx = gw + 26.0;
    let g = if on { cx.l.gs("lev") } else { 0.0 };
    let rg = m.v("lev", "range").max(1.0);
    let frozen = on && fin(cx.l.m.input_rms_db as f64, -120.0) < floor;
    tag(p, rx, 18.0, "Сейчас", 0x707070, Al::L);
    big(p, rx, 30.0, &if g.abs() < 0.05 { "0.0 дБ".to_string() } else { fmt_db(g) }, on_col(on_m, col));
    let st_t = if !on_m { "выключена" } else if frozen { "пауза — замерла" } else if g > 0.3 { "поднимает голос" } else if g < -0.3 { "убавляет голос" } else { "голос на цели" };
    tag(p, rx, 70.0, st_t, T1, Al::L);
    let by = 92.0;
    let bh = h - by - 24.0;
    let mid = by + bh / 2.0;
    let bx = rx + 8.0;
    let bw = 14.0;
    let gy = |v: f64| mid - (v / rg).clamp(-1.0, 1.0) * bh / 2.0;
    p.rect(bx, by, bw, bh, c(0x161616));
    let y1 = gy(g);
    p.rect(bx, mid.min(y1), bw, (y1 - mid).abs(), hexa(col, 0.75));
    p.seg(bx - 4.0, mid, bx + bw + 4.0, mid, c(0x707070), 1.0, None);
    small(p, bx + bw + 8.0, by + 5.0, &format!("+{:.0}", rg), 0x4a4a4a, Al::L);
    small(p, bx + bw + 8.0, mid, "0", 0x4a4a4a, Al::L);
    small(p, bx + bw + 8.0, by + bh - 5.0, &format!("−{:.0}", rg), 0x4a4a4a, Al::L);
}

fn draw_res(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on_m = m.on("res");
    let col = spec("res").color;
    let ry = res_y(h);
    let depth = m.v("res", "depth").max(0.1);
    let nb = m.bands("res").len();
    let sel = cx.v.res_sel.min(nb.saturating_sub(1));
    p.grid_f(w, h);
    spectrum(p, cx.l, cx.live, w, h, true, false);
    p.grid_db(w, &[0.0, -6.0, -12.0, -18.0], &ry, " дБ");
    let fs = freqs_lin(200, cx.sr);
    let cuts: Vec<f64> = (0..nb).map(|i| res_cut(m, cx.l, cx.live, i)).collect();
    for i in 0..nb {
        if !m.bon("res", i) {
            continue;
        }
        let cf = coef("pk", m.bv("res", i, "f").min(cx.sr * 0.45), -depth, m.bv("res", i, "q"), cx.sr);
        let pts: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ry(mag_db(&cf, *f, cx.sr)))).collect();
        p.line(&pts, hexa(MBC[i % 6], if i == sel { 0.6 } else { 0.28 }), 1.0, Some(&[3.0, 3.0]));
    }
    let now: Vec<Option<Bq>> = (0..nb).map(|i| (cuts[i] > 0.05).then(|| coef("pk", m.bv("res", i, "f").min(cx.sr * 0.45), -cuts[i], m.bv("res", i, "q"), cx.sr))).collect();
    let pts: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ry(now.iter().flatten().map(|cf| mag_db(cf, *f, cx.sr)).sum()))).collect();
    let mut poly = pts.clone();
    poly.push((w, ry(0.0)));
    poly.push((0.0, ry(0.0)));
    p.poly(&poly, hexa(col, 0.22));
    p.line(&pts, c(on_col(on_m, col)), 2.0, None);
    for i in 0..nb {
        let (x, y) = (fx(m.bv("res", i, "f"), w), ry(-cuts[i]));
        let s = i == sel;
        let bon = m.bon("res", i);
        let bc = if bon { MBC[i % 6] } else { 0x5a5a5a };
        let r = if s { 9.0 } else { 7.0 };
        p.dot(x, y, r, Some(c(if s && bon { bc } else { 0x0a0a0a })), Some((c(bc), 2.0)));
        p.text_with(x, y + 0.5, &(i + 1).to_string(), c(if s && bon { 0 } else { bc }), Al::C, 10.0, 600.0);
        if cuts[i] > 0.3 {
            tag(p, x, y + r + 10.0, &format!("−{:.1}", cuts[i]), bc, Al::C);
        }
    }
    if nb > 0 {
        let pi = if cx.v.hov >= 0 && (cx.v.hov as usize) < nb { cx.v.hov as usize } else { sel };
        draw_pill(p, cx, fx(m.bv("res", pi, "f"), w), ry(-cuts[pi]), w, pi, m.bon("res", pi), None, MBC[pi % 6]);
        let fq = |k: &str| band_spec("res").iter().find(|s| s.key == k).map(|s| fmt_num(s, m.bv("res", sel, k))).unwrap_or_default();
        let any_on = m.res_on_count() > 0;
        let t = if !on_m {
            "Модуль выключен".to_string()
        } else if !any_on {
            "Все полосы выключены — включи нужные ⏻ над точкой или выбери пресет".into()
        } else {
            format!("Полоса {} · {} · Q {}{}", sel + 1, fq("f"), fq("q"), if m.bon("res", sel) { "" } else { " · выкл" })
        };
        tag(p, 10.0, 14.0, &t, if !on_m || !any_on { 0x707070 } else { MBC[sel % 6] }, Al::L);
    }
}

fn draw_deq(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("deq");
    let ry = deq_y(h);
    let nb = m.bands("deq").len();
    let sel = cx.v.deq_sel.min(nb.saturating_sub(1));
    p.grid_f(w, h);
    spectrum(p, cx.l, cx.live, w, h, true, false);
    p.grid_db(w, &[12.0, 6.0, 0.0, -6.0, -12.0, -18.0], &ry, " дБ");
    let fs = freqs_lin(220, cx.sr);
    for i in 0..nb {
        if !m.bon("deq", i) {
            continue;
        }
        let cf = coef("pk", m.bv("deq", i, "f").min(cx.sr * 0.45), m.bv("deq", i, "range"), m.bv("deq", i, "q"), cx.sr);
        let pts: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ry(mag_db(&cf, *f, cx.sr)))).collect();
        p.fill_under(&pts, ry(0.0), hexa(DEQC[i % 4], if on { 0.1 } else { 0.04 }));
        p.line(&pts, hexa(DEQC[i % 4], if on { 0.85 } else { 0.35 }), 1.4, Some(&[4.0, 3.0]));
    }
    for i in 0..nb {
        let (x, y) = (fx(m.bv("deq", i, "f"), w), ry(m.bv("deq", i, "range")));
        let s = i == sel;
        p.dot(x, y, if s { 9.0 } else { 7.0 }, Some(c(if m.bon("deq", i) && on { DEQC[i % 4] } else { 0x5a5a5a })), if s { Some((c(0xededed), 2.0)) } else { None });
        tag(p, x, y, &(i + 1).to_string(), 0, Al::C);
    }
    if nb > 0 {
        let x = fx(m.bv("deq", sel, "f"), w);
        let rng = m.bv("deq", sel, "range");
        let fq = |k: &str| band_spec("deq").iter().find(|s| s.key == k).map(|s| fmt_num(s, m.bv("deq", sel, k))).unwrap_or_default();
        let t = format!("{} · порог {} · {}{}", fq("f"), fq("thr"), if rng < 0.0 { "срез " } else { "подъём " }, fq("range"));
        tag(p, (x + 14.0).clamp(10.0, (w - 260.0).max(10.0)), ry(rng) + if rng < 0.0 { 22.0 } else { -22.0 }, &t, DEQC[sel % 4], Al::L);
    }
    let gr = if on && cx.live { cx.l.gs("deq") } else { 0.0 };
    let t = if !on { "Модуль выключен".to_string() } else if gr.abs() < 0.2 { "сейчас не срезает".into() } else { format!("сейчас срезает {}", fmt_db(gr)) };
    tag(p, w - 10.0, 14.0, &t, if on { T1 } else { 0x707070 }, Al::R);
}

fn draw_exc(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("exc");
    let col = spec("exc").color;
    let rw = exc_side(w);
    let gw = w - rw;
    let ry = |db: f64| 20.0 + (9.0 - db) / 33.0 * (h - 46.0);
    p.grid_f(gw, h);
    spectrum(p, cx.l, cx.live, gw, h, true, false);
    p.grid_db(gw, &[6.0, 0.0, -6.0, -12.0, -18.0, -24.0], ry, " дБ");
    let sr = cx.sr;
    let fc = m.v("exc", "freq").min(sr * 0.4);
    let hc = hp_coef(fc, std::f64::consts::FRAC_1_SQRT_2, sr);
    let ac = ap_coef(fc, std::f64::consts::FRAC_1_SQRT_2, sr);
    let mode = m.s("exc", "mode");
    let a = (if on { m.v("exc", "mix") / 100.0 } else { 0.0 }) * if mode == "tube" { 1.0 - 0.3f64.tanh().powi(2) } else { 1.0 };
    let mut add = Vec::new();
    let mut tot = Vec::new();
    for f in freqs_lin(220, sr) {
        let (r1, i1) = bq_c(&hc, f, sr);
        let (ar, ai) = bq_c(&ac, f, sr);
        let re = r1 * r1 - i1 * i1;
        let im = 2.0 * r1 * i1;
        let x = fx(f, gw);
        add.push((x, ry((20.0 * (a * re.hypot(im)).max(1e-6).log10()).clamp(-40.0, 12.0))));
        tot.push((x, ry(20.0 * (ar + a * re).hypot(ai + a * im).log10())));
    }
    if a > 0.0 {
        p.fill_under(&add, h - 20.0, hexa(col, 0.1));
        p.line(&add, hexa(col, 0.7), 1.2, Some(&[4.0, 3.0]));
    }
    p.line(&tot, c(if on { 0xededed } else { 0x555555 }), 2.0, None);
    let x = fx(fc, gw);
    p.seg(x, 0.0, x, h - 20.0, hexa(col, 0.6), 1.0, Some(&[3.0, 3.0]));
    p.dot(x, ry(0.0), 6.0, Some(c(on_col(on, col))), None);
    tag(p, x + 10.0, ry(0.0) - 14.0, &format!("от {}", fmtp(m, "exc", "freq")), txt_col(on, col), Al::L);
    let t = if on { format!("{} · драйв {} · количество {}", fmtp(m, "exc", "mode"), fmtp(m, "exc", "drive"), fmtp(m, "exc", "mix")) } else { "Модуль выключен".into() };
    tag(p, 10.0, 14.0, &t, txt_col(on, col), Al::L);
    if rw == 0.0 {
        return;
    }
    let rx = gw + 26.0;
    let bw = (rw - 40.0) / 6.0;
    let bh = h - 96.0;
    let amt = if on { m.v("exc", "drive") / 100.0 * m.v("exc", "mix") / 100.0 } else { 0.0 };
    tag(p, rx, 18.0, "Добавленные обертона", 0x707070, Al::L);
    for n in 2..=7 {
        let odd = n % 2 == 1;
        let nf = n as f64;
        let hv = if mode == "tube" { if odd { 0.3 / nf } else { 0.95 / (nf - 1.0) } } else if odd { 0.9 / (nf - 1.0) } else { 0.08 / nf };
        let bhh = bh * (hv * amt * 2.4).clamp(0.0, 1.0);
        let bx = rx + (n - 2) as f64 * bw;
        p.rect(bx, 40.0, bw - 6.0, bh, c(0x161616));
        p.rect(bx, 40.0 + bh - bhh, bw - 6.0, bhh, hexa(col, if odd { 0.85 } else { 0.55 }));
        small(p, bx + (bw - 6.0) / 2.0, 52.0 + bh, &format!("{n}×"), 0x4a4a4a, Al::C);
    }
}

fn draw_mic(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on = m.on("mic");
    let col = spec("mic").color;
    let sr = cx.sr;
    let ry = |db: f64| h / 2.0 - db / 9.0 * (h * 0.4);
    let s = m.v("mic", "strength") / 100.0;
    p.grid_f(w, h);
    spectrum(p, cx.l, cx.live, w, h, true, false);
    p.grid_db(w, &[6.0, 3.0, 0.0, -3.0, -6.0], ry, " дБ");
    let mk = |list: &[(&str, f64, f64, f64)]| -> Vec<Bq> { list.iter().map(|(t, f0, g, q)| coef(t, f0.min(sr * 0.45), g * s, *q, sr)).collect() };
    let model = mic_model(m.s("mic", "model"));
    let room = mic_room(m.s("mic", "room"));
    let prox = m.v("mic", "proximity");
    let parts: [(Vec<Bq>, u32, &str); 3] = [
        (mk(&model.f), col, "микрофон"),
        (mk(&room.f), 0x34d399, "комната"),
        (if prox > 0.5 { vec![coef("ls", 180.0, -5.0 * prox / 100.0, 0.6, sr)] } else { vec![] }, 0xfacc15, "близость"),
    ];
    let fs = freqs_lin(200, sr);
    let sum = |cfs: &[Bq], f: f64| cfs.iter().map(|cf| mag_db(cf, f, sr)).sum::<f64>();
    for (cf, pc, _) in &parts {
        if !cf.is_empty() {
            let pts: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ry(sum(cf, *f).clamp(-9.0, 9.0)))).collect();
            p.line(&pts, hexa(*pc, if on { 0.75 } else { 0.3 }), 1.2, Some(&[4.0, 3.0]));
        }
    }
    let tot: Vec<Pt> = fs.iter().map(|f| (fx(*f, w), ry(parts.iter().map(|(cf, _, _)| sum(cf, *f)).sum::<f64>().clamp(-9.0, 9.0)))).collect();
    if !tot.is_empty() {
        p.fill_under(&tot, ry(0.0), hexa(col, 0.1));
    }
    p.line(&tot, c(if on { 0xededed } else { 0x555555 }), 2.0, None);
    let t = if on { format!("{} · комната: {} · сила {}", model.short, room.short.to_lowercase(), fmtp(m, "mic", "strength")) } else { "Модуль выключен".into() };
    tag(p, 10.0, 14.0, &t, txt_col(on, col), Al::L);
    let mut lx = 10.0;
    for (cf, pc, name) in &parts {
        let has = !cf.is_empty();
        p.seg(lx, 34.0, lx + 14.0, 34.0, c(if has { *pc } else { 0x3d3d3d }), 1.4, Some(&[4.0, 3.0]));
        tag(p, lx + 19.0, 34.0, name, if has { T1 } else { 0x4a4a4a }, Al::L);
        lx += 26.0 + p.text_width(name, 11.0, 500.0) + 14.0;
    }
    if !m.mic_active() {
        tag(p, w / 2.0, ry(0.0) - 16.0, "Выбери микрофон или комнату справа", 0x707070, Al::C);
    }
}

fn draw_ny(p: &mut Painter, cx: &Ctx, w: f64, h: f64) {
    let m = cx.m;
    let on_m = m.on("ny");
    let col = spec("ny").color;
    let on = on_m && cx.live;
    let rw = if w > 600.0 { 320f64.min((w * 0.42).round()) } else { 0.0 };
    let gw = w - rw;
    let gr = if on { cx.l.gs("ny") } else { 0.0 };
    let blend = m.v("ny", "blend");
    let tone = m.v("ny", "tone");
    tag(p, 14.0, 18.0, "Копия сжата сейчас", 0x707070, Al::L);
    big(p, 14.0, 30.0, &fmt_unit_db(gr), on_col(on_m, col));
    let st = if !on_m { "модуль выключен" } else if gr.abs() < 0.3 { "пауза — копия отдыхает" } else { "чистый голос не тронут, копия добавляет плотность" };
    tag(p, 14.0, 70.0, st, T1, Al::L);
    let by = if rw > 0.0 { 96.0 } else { 140.0 };
    let bh = h - by - 24.0;
    let gx = 14.0;
    let gww = gw - 28.0;
    let bmap = |d: f64| by + (-d) / 30.0 * bh;
    if rw == 0.0 {
        let lx = gx + 52.0;
        let lw = 40f64.max(200f64.min(gww - 150.0));
        let rows = [("Голос", 1.0, ca(0xededed, if on_m { 0.8 } else { 0.3 }), "100 %".to_string()), ("Копия", blend / 100.0, hexa(col, if on_m { 0.85 } else { 0.3 }), format!("{} · улыбка +{:.1} дБ", fmtp(m, "ny", "blend"), tone / 100.0 * 6.0))];
        for (i, (n, k, fill, v)) in rows.into_iter().enumerate() {
            let y = 92.0 + i as f64 * 18.0;
            tag(p, gx, y + 4.0, n, T1, Al::L);
            p.rect(lx, y, lw, 8.0, c(0x161616));
            p.rect(lx, y, lw * k, 8.0, fill);
            tag(p, lx + lw + 8.0, y + 4.0, &v, 0x707070, Al::L);
        }
    }
    for d in [0.0, -6.0, -12.0, -18.0, -24.0, -30.0] {
        let y = bmap(d).round() + 0.5;
        p.seg(gx, y, gx + gww, y, c(0x181818), 1.0, None);
        small(p, gx + gww - 22.0, y - 7.0, &minus(format!("{}", d as i32)), 0x4a4a4a, Al::L);
    }
    let hs = &cx.l.hist;
    let stp = gww / (HN - 1) as f64;
    let x0 = gx + gww - (hs.len().max(1) - 1) as f64 * stp;
    let mut sm = 0.0;
    let gp: Vec<Pt> = hs.iter().enumerate().map(|(i, q)| {
        sm += ((if on_m { fin(q.ny, 0.0) } else { 0.0 }) - sm) * 0.35;
        (x0 + i as f64 * stp, bmap(sm.clamp(-30.0, 0.0)))
    }).collect();
    if gp.len() > 1 {
        let mut poly = vec![(gp[0].0, by)];
        poly.extend(gp.iter().copied());
        poly.push((gp[gp.len() - 1].0, by));
        p.poly(&poly, hexa(col, 0.22));
        p.line(&gp, c(on_col(on_m, col)), 1.5, None);
    }
    tag(p, gx, h - 8.0, "сжатие копии за последние 8 с", 0x4a4a4a, Al::L);
    if rw == 0.0 {
        return;
    }
    let rx = gw + 18.0;
    let top = 44.0;
    let bh2 = (h * 0.32).clamp(60.0, 160.0).round();
    let bw = 38.0;
    let dry = rx + 6.0;
    let cp = rx + 6.0 + bw + 44.0;
    p.seg(gw, 10.0, gw, h - 10.0, c(0x1f1f1f), 1.0, None);
    tag(p, rx, 18.0, "Что уходит на выход", 0x707070, Al::L);
    p.rect(dry, top, bw, bh2, c(0x161616));
    p.rect(cp, top, bw, bh2, c(0x161616));
    p.rect(dry, top, bw, bh2, ca(0xededed, if on_m { 0.8 } else { 0.3 }));
    let chh = bh2 * blend / 100.0;
    p.rect(cp, top + bh2 - chh, bw, chh, hexa(col, if on_m { 0.85 } else { 0.3 }));
    let mut y = top + bh2 - chh + 5.0;
    while y < top + bh2 {
        p.seg(cp, y, cp + bw, y, ca(0, 0.35), 2.0, None);
        y += 7.0;
    }
    p.text_with((dry + bw + cp) / 2.0, top + bh2 / 2.0, "+", c(0x707070), Al::C, 18.0, 600.0);
    tag(p, dry + bw / 2.0, top + bh2 + 14.0, "Голос", T1, Al::C);
    tag(p, dry + bw / 2.0, top + bh2 + 28.0, "100 %", 0x4a4a4a, Al::C);
    tag(p, cp + bw / 2.0, top + bh2 + 14.0, "Копия", txt_col(on_m, col), Al::C);
    tag(p, cp + bw / 2.0, top + bh2 + 28.0, &fmtp(m, "ny", "blend"), 0x4a4a4a, Al::C);
    let sx = rx;
    let sw = rw - 36.0;
    let sy = top + bh2 + 66.0;
    let sh = 160f64.min(h - sy - 20.0);
    if sh < 50.0 {
        return;
    }
    let g = tone / 100.0 * 6.0;
    let sp = sh / 2.0 + sy;
    let smy = |db: f64| sp - db / 7.0 * (sh / 2.0);
    let ls = coef("ls", 120.0, g, 0.7, cx.sr);
    let hsc = coef("hs", 6000f64.min(cx.sr * 0.45), g, 0.7, cx.sr);
    let pts: Vec<Pt> = freqs_lin(80, cx.sr).into_iter().map(|f| (sx + fx(f, sw), smy(mag_db(&ls, f, cx.sr) + mag_db(&hsc, f, cx.sr)))).collect();
    tag(p, sx, sy - 10.0, &format!("Улыбка копии · +{g:.1} дБ"), 0x707070, Al::L);
    p.seg(sx, smy(0.0), sx + sw, smy(0.0), c(0x262626), 1.0, None);
    for f in [120.0, 6000.0] {
        let x = (sx + fx(f, sw)).round() + 0.5;
        p.seg(x, sy, x, sy + sh, c(0x1f1f1f), 1.0, None);
        tag(p, x + 3.0, sy + sh - 4.0, if f >= 1000.0 { "6к" } else { "120" }, 0x4a4a4a, Al::L);
    }
    p.line(&pts, c(on_col(on_m, col)), 1.8, None);
}

// ---------- interaction ----------

fn has_hit(id: &str) -> bool {
    matches!(id, "eq" | "mb")
}

fn band_hit(ui: &Ui, id: &str, x: f64, y: f64, w: f64, h: f64) -> i32 {
    match id {
        "eq" => eq_hit(&ui.m, x, y, w, h),
        "mb" => mb_at(&ui.m, x, w) as i32,
        _ => -1,
    }
}

fn no_jump(id: &str) -> bool {
    matches!(id, "eq" | "mb" | "res" | "msat" | "deq")
}

pub fn default_cursor(id: &str) -> CursorStyle {
    match id {
        "gate" | "mb" | "lim" | "breath" | "lev" => CursorStyle::ResizeUpDown,
        "hpf" | "deess" | "comp" | "clar" | "chest" | "exc" => CursorStyle::ResizeLeftRight,
        _ => CursorStyle::Arrow,
    }
}

pub fn toggle_band(ui: &mut Ui, id: &'static str, i: usize) {
    let on = ui.m.bon(id, i);
    ui.tset_band_on(id, i, !on);
}

impl Ui {
    pub fn tset_band_on(&mut self, id: &'static str, i: usize, on: bool) {
        if !on && self.solo == Some((id, i)) {
            self.clear_solo();
        }
        let arr = self.m.bands_with(id, i, "on", json!(on));
        self.set_param(id, "bands", arr);
    }
}

/// Mouse down on the graph at local (x, y).
pub fn down(ui: &mut Ui, id: &'static str, ox: f64, oy: f64, x: f64, y: f64, w: f64, h: f64, alt: bool, clicks: usize) {
    let live = !ui.bypass;
    if clicks >= 2 {
        dbl(ui, id, x, y, w, h, live);
        return;
    }
    if alt && has_hit(id) {
        let i = band_hit(ui, id, x, y, w, h);
        if i < 0 {
            return;
        }
        let prev = ui.solo.filter(|(s, _)| *s == id).map(|(_, b)| b);
        ui.set_solo(id, Some(i as usize));
        ui.viz.alt_solo = Some(prev);
        ui.drag = Some(Drag::Viz(VDrag { id, ox, oy, w, h, dx: 0.0, dy: 0.0, kind: VKind::AltHold }));
        return;
    }
    let pill = pill_hit(&ui.viz_geo.borrow(), x, y);
    let mut d = VDrag { id, ox, oy, w, h, dx: 0.0, dy: 0.0, kind: VKind::Plain };
    match id {
        "eq" | "mb" | "res" => {
            if let Some((i, part)) = pill {
                match (id, part) {
                    ("eq", _) => ui.viz.eq_sel = i,
                    ("mb", _) => ui.viz.mb_sel = i,
                    _ => ui.viz.res_sel = i,
                }
                match part {
                    PillPart::On => toggle_band(ui, id, i),
                    PillPart::Solo => {
                        let cur = ui.solo == Some((id, i));
                        ui.set_solo(id, if cur { None } else { Some(i) });
                    }
                }
                return;
            }
            match id {
                "eq" => {
                    let best = eq_hit(&ui.m, x, y, w, h);
                    if best < 0 {
                        return;
                    }
                    let b = best as usize;
                    ui.viz.eq_sel = b;
                    d.dx = fx(ui.m.bv("eq", b, "f"), w) - x;
                    d.dy = eq_y(h)(ui.m.bv("eq", b, "g")) - y;
                    d.kind = VKind::Band(b);
                }
                "mb" => {
                    let k = mb_xo_hit(&ui.m, x, w);
                    if k >= 0 {
                        d.kind = VKind::Xo(k as usize);
                        ui.viz.xo_drag = Some(k as usize);
                    } else {
                        let i = mb_at(&ui.m, x, w);
                        ui.viz.mb_sel = i;
                        d.dy = mb_y(h)(ui.m.bv("mb", i, "thr")) - y;
                        d.kind = VKind::Band(i);
                    }
                }
                _ => {
                    let i = res_hit(&ui.m, &ui.live.borrow(), live, x, y, w, h);
                    if i < 0 {
                        return;
                    }
                    let i = i as usize;
                    ui.viz.res_sel = i;
                    d.dx = fx(ui.m.bv("res", i, "f"), w) - x;
                    d.kind = VKind::Band(i);
                }
            }
        }
        "deq" => {
            let i = deq_hit(&ui.m, x, y, w, h);
            if i < 0 {
                return;
            }
            let i = i as usize;
            ui.viz.deq_sel = i;
            d.dx = fx(ui.m.bv("deq", i, "f"), w) - x;
            d.dy = deq_y(h)(ui.m.bv("deq", i, "range")) - y;
            d.kind = VKind::Band(i);
        }
        "msat" => {
            let e = msat_hit(&ui.m, x, w);
            if e < 0 {
                return;
            }
            d.kind = VKind::Band(e as usize);
        }
        "lev" => {
            if x > w - lev_side(w) {
                return;
            }
            let map = |db: f64| 12.0 + (-db) / 80.0 * (h - 34.0);
            ui.viz.lev_floor = (y - map(ui.m.v("lev", "floor"))).abs() < (y - map(ui.m.v("lev", "target"))).abs();
        }
        "comp" => {
            if x >= 14.0 + (h - 28.0).min(w * 0.5) + 10.0 {
                return;
            }
        }
        "exc" => {
            if x >= w - exc_side(w) {
                return;
            }
        }
        "gate" | "hpf" | "deess" | "lim" | "breath" | "clar" | "chest" => {}
        _ => return,
    }
    ui.drag = Some(Drag::Viz(d));
    if !no_jump(id) {
        mv(ui, &d, x, y);
    }
}

fn dbl(ui: &mut Ui, id: &'static str, x: f64, y: f64, w: f64, h: f64, live: bool) {
    if pill_hit(&ui.viz_geo.borrow(), x, y).is_some() {
        return;
    }
    match id {
        "eq" => {
            let i = eq_hit(&ui.m, x, y, w, h);
            if i >= 0 {
                ui.viz.eq_sel = i as usize;
                toggle_band(ui, "eq", i as usize);
            }
        }
        "mb" => {
            if mb_xo_hit(&ui.m, x, w) >= 0 {
                return;
            }
            let i = mb_at(&ui.m, x, w);
            ui.viz.mb_sel = i;
            toggle_band(ui, "mb", i);
        }
        "res" => {
            let i = res_hit(&ui.m, &ui.live.borrow(), live, x, y, w, h);
            if i >= 0 {
                ui.viz.res_sel = i as usize;
                toggle_band(ui, "res", i as usize);
            }
        }
        "deq" => {
            let i = deq_hit(&ui.m, x, y, w, h);
            if i >= 0 {
                ui.viz.deq_sel = i as usize;
                toggle_band(ui, "deq", i as usize);
            }
        }
        _ => {}
    }
}

fn mv(ui: &mut Ui, d: &VDrag, x: f64, y: f64) {
    let (w, h) = (d.w, d.h);
    let set = |ui: &mut Ui, key: &'static str, v: f64| ui.set_param(d.id, key, json!(v));
    match (d.id, d.kind) {
        ("gate", _) => set(ui, "thr", (-(y - 10.0) / (h - 30.0) * 80.0).clamp(-80.0, -20.0)),
        ("hpf", _) => set(ui, "freq", xf(x, w).clamp(20.0, 300.0)),
        ("deess", _) => set(ui, "freq", xf(x, w).clamp(3000.0, 12000.0)),
        ("lim", _) => set(ui, "ceil", (-(y - 12.0) / (h - 30.0) * 36.0).clamp(-12.0, 0.0)),
        ("comp", _) => {
            let s = (h - 28.0).min(w * 0.5);
            set(ui, "thr", (-60.0 + (x - 14.0) / s * 60.0).clamp(-50.0, 0.0));
        }
        ("breath", _) => {
            let db = -(y - 12.0) / (h - 34.0) * 80.0;
            let gap = ui.live.borrow().breath_ref() - db;
            set(ui, "sens", ((24.0 - gap) / 14.0 * 100.0).clamp(0.0, 100.0).round());
        }
        ("lev", _) => {
            let db = -(y - 12.0) / (h - 34.0) * 80.0;
            if ui.viz.lev_floor {
                set(ui, "floor", db.clamp(-70.0, -30.0).round());
            } else {
                set(ui, "target", (db.clamp(-30.0, -10.0) * 2.0).round() / 2.0);
            }
        }
        ("clar", _) => set(ui, "focus", xf(x, w).clamp(2000.0, 8000.0).round()),
        ("chest", _) => set(ui, "freq", xf(x, w).clamp(60.0, 250.0).round()),
        ("exc", _) => set(ui, "freq", xf(x, w - exc_side(w)).clamp(1500.0, 12000.0).round()),
        ("msat", VKind::Band(e)) => {
            let (lo, hi) = (ui.m.v("msat", "lo"), ui.m.v("msat", "hi"));
            if e == 0 {
                set(ui, "lo", xf(x, w).clamp(100.0, 1000f64.min(hi / 2.0)).round());
            } else {
                set(ui, "hi", xf(x, w).clamp(1500f64.max(lo * 2.0), 8000.0).round());
            }
        }
        ("eq", VKind::Band(b)) => {
            let f = xf(x + d.dx, w).clamp(20.0, 20000.0);
            let g = ((h / 2.0 - (y + d.dy)) / (h * 0.42) * 18.0).clamp(-18.0, 18.0);
            let arr = ui.m.bands_with("eq", b, "f", json!(f));
            let mut arr = arr;
            if let Some(o) = arr.get_mut(b).and_then(|v| v.as_object_mut()) {
                o.insert("g".into(), json!(g));
            }
            ui.set_param("eq", "bands", arr);
        }
        ("mb", VKind::Xo(k)) => {
            let n = ui.m.mb_count();
            let mut xo = ui.m.xo();
            let lo = if k > 0 { xo[k - 1] * 1.25 } else { 30.0 };
            let hi = if k + 2 < n { xo[k + 1] / 1.25 } else { 16000.0 };
            if k < xo.len() {
                xo[k] = xf(x, w).clamp(lo, hi.max(lo)).round();
                ui.set_param("mb", "xo", json!(xo));
            }
        }
        ("mb", VKind::Band(i)) => {
            let v = (mb_yi(y + d.dy, h).clamp(-60.0, 0.0) * 10.0).round() / 10.0;
            let arr = ui.m.bands_with("mb", i, "thr", json!(v));
            ui.set_param("mb", "bands", arr);
        }
        ("res", VKind::Band(i)) => {
            let arr = ui.m.bands_with("res", i, "f", json!(xf(x + d.dx, w).clamp(40.0, 18000.0).round()));
            ui.set_param("res", "bands", arr);
        }
        ("deq", VKind::Band(i)) => {
            let f = xf(x + d.dx, w).clamp(40.0, 16000.0).round();
            let r = (deq_yi(y + d.dy, h).clamp(-18.0, 12.0) * 10.0).round() / 10.0;
            let mut arr = ui.m.bands_with("deq", i, "f", json!(f));
            if let Some(o) = arr.get_mut(i).and_then(|v| v.as_object_mut()) {
                o.insert("range".into(), json!(r));
            }
            ui.set_param("deq", "bands", arr);
        }
        _ => {}
    }
}

pub fn drag_move(ui: &mut Ui, ax: f64, ay: f64, _mods: Modifiers, _window: &mut Window) {
    let Some(Drag::Viz(d)) = &ui.drag else { return };
    let d = *d;
    if matches!(d.kind, VKind::AltHold) {
        return;
    }
    mv(ui, &d, ax - d.ox, ay - d.oy);
}

pub fn drag_end(ui: &mut Ui) {
    if let Some(Drag::Viz(d)) = &ui.drag {
        if matches!(d.kind, VKind::AltHold) {
            let id = d.id;
            let prev = ui.viz.alt_solo.take().flatten();
            ui.set_solo(id, prev);
        }
    }
    ui.viz.xo_drag = None;
    ui.viz.lev_floor = false;
}

/// Pointer over the graph (not dragging): hover marks and the cursor.
pub fn hover(ui: &mut Ui, id: &str, x: f64, y: f64, w: f64, h: f64) {
    let live = !ui.bypass;
    let mut cur = default_cursor(id);
    match id {
        "eq" | "mb" | "res" => {
            let p = pill_hit(&ui.viz_geo.borrow(), x, y).map(|(_, part)| part);
            ui.viz.pill_hov = p;
            if p.is_some() {
                cur = CursorStyle::PointingHand;
            } else if id == "eq" {
                ui.viz.hov = eq_hit(&ui.m, x, y, w, h);
                cur = if ui.viz.hov >= 0 { CursorStyle::OpenHand } else { CursorStyle::Arrow };
            } else if id == "mb" {
                if x < 0.0 || x > w || y < 0.0 || y > h {
                    ui.viz.hov = -1;
                    ui.viz.xo_hov = -1;
                } else {
                    ui.viz.xo_hov = mb_xo_hit(&ui.m, x, w);
                    ui.viz.hov = mb_at(&ui.m, x, w) as i32;
                    cur = if ui.viz.xo_hov >= 0 { CursorStyle::ResizeLeftRight } else { CursorStyle::ResizeUpDown };
                }
            } else {
                ui.viz.hov = res_hit(&ui.m, &ui.live.borrow(), live, x, y, w, h);
                cur = if ui.viz.hov >= 0 { CursorStyle::ResizeLeftRight } else { CursorStyle::Arrow };
            }
        }
        "deq" => {
            ui.viz.hov = deq_hit(&ui.m, x, y, w, h);
            if ui.viz.hov >= 0 {
                cur = CursorStyle::OpenHand;
            }
        }
        "msat" => {
            ui.viz.msat_hov = msat_hit(&ui.m, x, w);
            if ui.viz.msat_hov >= 0 {
                cur = CursorStyle::ResizeLeftRight;
            }
        }
        _ => {}
    }
    ui.viz.cursor = cur;
}

pub fn leave(ui: &mut Ui) {
    ui.viz.hov = -1;
    ui.viz.pill_hov = None;
    ui.viz.xo_hov = -1;
    ui.viz.msat_hov = -1;
}

/// Wheel over the graph; `up` is the wheel turned away from the user.
pub fn wheel(ui: &mut Ui, id: &'static str, x: f64, w: f64, up: bool) {
    let step = |ui: &mut Ui, id: &'static str, key: &'static str| {
        let v = (ui.m.v(id, key) + if up { 2.0 } else { -2.0 }).clamp(0.0, 100.0);
        ui.set_param(id, key, json!(v));
    };
    let mul = |v: f64, k: f64| if up { v * k } else { v / k };
    match id {
        "nr" => step(ui, "nr", "amt"),
        "sat" => step(ui, "sat", "drive"),
        "breath" => step(ui, "breath", "amt"),
        "clar" => step(ui, "clar", "amt"),
        "chest" => step(ui, "chest", "amt"),
        "refeq" => step(ui, "refeq", "amt"),
        "exc" => step(ui, "exc", "drive"),
        "mic" => step(ui, "mic", "strength"),
        "ny" => step(ui, "ny", "blend"),
        "comp" => {
            let r = mul(ui.m.v("comp", "ratio"), 1.08).clamp(1.0, 20.0);
            ui.set_param("comp", "ratio", json!(r));
        }
        "lev" => {
            let r = ((ui.m.v("lev", "range") + if up { 0.5 } else { -0.5 }) * 2.0).round() / 2.0;
            ui.set_param("lev", "range", json!(r.clamp(0.0, 18.0)));
        }
        "eq" => {
            let i = ui.viz.eq_sel;
            let q = mul(ui.m.bv("eq", i, "q"), 1.1).clamp(0.3, 10.0);
            let arr = ui.m.bands_with("eq", i, "q", json!(q));
            ui.set_param("eq", "bands", arr);
        }
        "mb" => {
            let i = ui.viz.mb_sel.min(ui.m.mb_count() - 1);
            let r = mul(ui.m.bv("mb", i, "ratio"), 1.08).clamp(1.0, 20.0);
            let arr = ui.m.bands_with("mb", i, "ratio", json!(r));
            ui.set_param("mb", "bands", arr);
        }
        "res" => {
            if ui.viz.hov >= 0 {
                ui.viz.res_sel = ui.viz.hov as usize;
            }
            let i = ui.viz.res_sel;
            let q = mul(ui.m.bv("res", i, "q"), 1.1).clamp(1.0, 20.0);
            let arr = ui.m.bands_with("res", i, "q", json!(q));
            ui.set_param("res", "bands", arr);
        }
        "deq" => {
            let i = if ui.viz.hov >= 0 { ui.viz.hov as usize } else { ui.viz.deq_sel };
            ui.viz.deq_sel = i;
            let q = mul(ui.m.bv("deq", i, "q"), 1.1).clamp(0.3, 8.0);
            let arr = ui.m.bands_with("deq", i, "q", json!(q));
            ui.set_param("deq", "bands", arr);
        }
        "msat" => {
            let f = xf(x, w);
            let key = if f < ui.m.v("msat", "lo") { "dlo" } else if f < ui.m.v("msat", "hi") { "dmid" } else { "dhi" };
            step(ui, "msat", key);
        }
        _ => {}
    }
}

/// A steady ring from the spectrogram goes to the resonance suppressor.
pub fn send_to_res(ui: &mut Ui, f: f64, prom: f64) {
    let m = ui.m.clone();
    let n = m.bands("res").len();
    if n == 0 {
        return;
    }
    let d = |i: usize| (m.bv("res", i, "f") / f).log2().abs();
    let mut i = (0..n).find(|&i| m.bon("res", i) && d(i) < 0.1);
    if i.is_none() {
        i = (0..n).find(|&i| !m.bon("res", i));
    }
    let i = i.unwrap_or_else(|| (0..n).min_by(|a, b| d(*a).total_cmp(&d(*b))).unwrap_or(0));
    let mut arr = m.val("res", "bands").clone();
    if let Some(o) = arr.get_mut(i).and_then(|v| v.as_object_mut()) {
        o.insert("f".into(), json!(f.clamp(40.0, 18000.0).round()));
        o.insert("q".into(), json!(((4.0 + fin(prom, 4.0)).clamp(5.0, 12.0) * 10.0).round() / 10.0));
        o.insert("on".into(), json!(true));
    }
    ui.viz.res_sel = i;
    ui.edit(Some("res"), move |c| {
        c.set_enabled("res", true)?;
        c.set_param("res", "bands", &arr)
    });
    ui.toast(format!("Резонанс {} отдан антирезонансу", fmt_hz(f)));
}

/// Shared between paints and handlers.
pub type GeoCell = Rc<RefCell<VizGeo>>;

/// Rings near an active resonance band are marked as given.
pub fn res_on_near(m: &Model, f: f64) -> bool {
    m.on("res") && (0..m.bands("res").len()).any(|i| m.bon("res", i) && (m.bv("res", i, "f") / f).log2().abs() < 0.1)
}
