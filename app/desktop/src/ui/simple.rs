//! The simple view: the voice spectrum or spectrogram, «Начать с:» presets and the six macro knobs.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, point, prelude::*, px, size, Bounds, Context, Corners, Div, FontWeight, MouseButton, MouseMoveEvent,
    RenderImage, SharedString,
};
use voicechain_chainstate::schema::SPECTRUM_BINS as NB;

use super::live::{fb, fin, Live, WF_HI, WF_LO, WF_N};
use super::model::*;
use super::paint::{spec_y, Al, Painter, Pt};
use super::theme::*;
use super::viz::{self, Mark};
use super::widgets::*;
use super::{wizard, Ui};
use crate::core::Control;

const WF_GUT: f64 = 150.0;
const OTHER_GROUP: &str = "Другие";

/// The spectrogram picture as last uploaded: (which buffer, its revision, the image).
#[derive(Default)]
pub struct WfImg {
    key: (bool, u64),
    img: Option<Arc<RenderImage>>,
}

pub type WfCache = Rc<RefCell<WfImg>>;

fn wf_image(l: &Live, after: bool) -> Option<Arc<RenderImage>> {
    let src = if after { &l.wf_after } else { &l.wf_before };
    // Oldest column first: the one after the write position.
    let mut buf = Vec::with_capacity(src.len());
    let p1 = (l.wf_p + 1) % WF_N;
    for r in 0..NB {
        let row = &src[r * WF_N * 4..(r + 1) * WF_N * 4];
        buf.extend_from_slice(&row[p1 * 4..]);
        buf.extend_from_slice(&row[..p1 * 4]);
    }
    let img = image::RgbaImage::from_raw(WF_N as u32, NB as u32, buf)?;
    Some(Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(img)])))
}

fn wf_y(f: f64, ph: f64) -> f64 {
    let (f0, f1) = (fb(0), fb(NB - 1));
    ph * (1.0 - ((f / f0).ln() / (f1 / f0).ln() * (NB - 1) as f64 + 0.5) / NB as f64)
}

pub fn render(ui: &mut Ui, narrow: bool, cx: &mut Context<Ui>) -> impl IntoElement {
    div().flex().flex_col().gap(px(14.0)).child(spec_card(ui, cx)).child(starts(ui, cx)).child(macros(ui, narrow, cx))
}

fn spec_card(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let wf = ui.spec_wf;
    let mode = seg(
        "specSeg",
        vec![
            seg_item("Спектр", !wf, act(|ui, _, cx| {
                ui.spec_wf = false;
                cx.notify();
            })),
            seg_item("Спектрограмма", wf, act(|ui, _, cx| {
                ui.spec_wf = true;
                ui.viz.wf_hov = -1;
                cx.notify();
            })),
        ],
        false,
        false,
        cx,
    );
    let mut left = div().flex().items_center().gap(px(10.0)).flex_wrap().child(div().text_size(px(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).mr(px(2.0)).child("Голос")).child(mode);
    if wf {
        let after = ui.wf_after;
        left = left.child(seg(
            "wfSrc",
            vec![
                seg_item("До обработки", !after, act(|ui, _, cx| {
                    ui.wf_after = false;
                    cx.notify();
                })),
                seg_item("После", after, act(|ui, _, cx| {
                    ui.wf_after = true;
                    cx.notify();
                })),
            ],
            false,
            false,
            cx,
        ));
    } else {
        let lg = |col: gpui::Hsla| div().w(px(14.0)).h(px(3.0)).rounded(px(2.0)).bg(col).ml(px(6.0));
        left = left.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(12.0))
                .text_color(c(T2))
                .child(lg(c(0x5a5a5a)))
                .child("до обработки")
                .child(lg(c(T0)))
                .child("после"),
        );
    }
    let raw = ui.st.monitor_raw;
    let hold_tip = if raw { "Пока держишь — в наушниках обработанный звук" } else { "Пока держишь — в наушниках необработанный звук (в Discord всё равно обработанный)" };
    let holding = ui.holding;
    let hold = with_tip(
        div()
            .id("holdBtn")
            .flex()
            .items_center()
            .h(px(28.0))
            .px(px(11.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(c(if holding { T0 } else { LN2 }))
            .bg(c(if holding { BG4 } else { BG1 }))
            .text_size(px(12.5))
            .text_color(c(if holding { T0 } else { T1 }))
            .cursor_pointer()
            .whitespace_nowrap()
            .hover(|s| s.border_color(c(LN3)).text_color(c(T0)))
            .child("Удерживай — оригинал")
            .on_mouse_down(MouseButton::Left, cx.listener(|ui, _, _, cx| {
                if ui.bypass {
                    return;
                }
                ui.holding = true;
                ui.core.set_control(Control::MonitorAudition(true));
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|ui, _, _, cx| release(ui, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|ui, _, _, cx| release(ui, cx)))
            .on_hover(cx.listener(|ui, h: &bool, _, cx| {
                if !*h {
                    release(ui, cx);
                }
            })),
        hold_tip,
    );
    let assist = btn("assistBtn", Kind::Primary, cx, |ui, _, cx| {
        wizard::open(ui);
        cx.notify();
    })
    .child(icon(Icon::Sparkle, 14.0, 0))
    .child("Подобрать под мой голос");
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(14.0))
        .pt(px(12.0))
        .child(left)
        .child(div().flex().items_center().gap(px(8.0)).child(hold).child(assist));
    let mut wrap = div().relative().h(px(if wf { 320.0 } else { 240.0 })).mx(px(6.0)).mt(px(8.0)).mb(px(6.0));
    wrap = if wf { wrap.child(wf_canvas(ui, cx)) } else { wrap.child(main_canvas(ui)) };
    if ui.bypass || ui.holding {
        let t = if ui.bypass { "ОБРАБОТКА ВЫКЛЮЧЕНА" } else if ui.st.monitor_raw { "В НАУШНИКАХ — ОБРАБОТКА" } else { "В НАУШНИКАХ — ОРИГИНАЛ" };
        wrap = wrap.child(
            div().absolute().top(px(8.0)).left_0().right_0().flex().justify_center().child(
                div().text_size(px(11.0)).font_weight(FontWeight::SEMIBOLD).font_family(MONO_FONT).text_color(c(0)).bg(c(WARN)).px(px(8.0)).py(px(3.0)).rounded(px(5.0)).child(t),
            ),
        );
    }
    let mut card = div().flex().flex_col().bg(c(BG1)).border_1().border_color(c(LN)).rounded(px(12.0)).child(head).child(wrap);
    if wf {
        card = card.child(
            div().px(px(14.0)).pb(px(12.0)).child(rich(
                &[("Время идёт слева направо, внизу низкие частоты, вверху высокие.", false), ("Жёлтым", true), ("подсвечено то, что звенит постоянно. Нажми на метку справа — частота уйдёт в «Антирезонанс».", false)],
                12.0,
                T2,
            )),
        );
    }
    card
}

fn release(ui: &mut Ui, cx: &mut Context<Ui>) {
    if ui.holding {
        ui.holding = false;
        ui.core.set_control(Control::MonitorAudition(false));
        cx.notify();
    }
}

fn main_canvas(ui: &Ui) -> impl IntoElement {
    let live = ui.live.clone();
    let bypass = ui.bypass;
    let gate_thr = ui.m.v("gate", "thr");
    let gate_on = ui.m.on("gate");
    canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let l = live.borrow();
            let mut p = Painter::new(b, win, app);
            let (w, h) = (p.w, p.h);
            let lv = !bypass && l.seq > 0;
            p.grid_f(w, h);
            p.grid_db(w, &[-20.0, -40.0, -60.0, -80.0], spec_y(h), " дБ");
            viz::spectrum(&mut p, &l, lv, w, h, false, false);
            let talk = l.in_l.is_finite() && l.in_l > gate_thr + 6.0;
            let gated = gate_on && lv && l.gs("gate") < -3.0;
            if l.seq > 0 {
                let (t, col) = if talk { ("голос", T1) } else if gated { ("пауза · гейт заглушил фон", OK) } else { ("пауза", T2) };
                p.text(w - 10.0, 14.0, t, c(col), Al::R);
            } else {
                p.text(w - 10.0, 14.0, "нет сигнала", c(T2), Al::R);
            }
        },
    )
    .size_full()
}

fn wf_canvas(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    let live = ui.live.clone();
    let cache = ui.wf_cache.clone();
    let after = ui.wf_after;
    let lv = !ui.bypass;
    let m = ui.m.clone();
    let geo = ui.viz_geo.clone();
    let hov = ui.viz.wf_hov;
    let cv = canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let l = live.borrow();
            let lv = lv && l.seq > 0;
            let use_after = after && lv;
            {
                let mut wc = cache.borrow_mut();
                let key = (use_after, l.wf_rev);
                if wc.img.is_none() || wc.key != key {
                    if let Some(old) = wc.img.take() {
                        let _ = win.drop_image(old);
                    }
                    wc.img = wf_image(&l, use_after);
                    wc.key = key;
                }
            }
            let img = cache.borrow().img.clone();
            let mut p = Painter::new(b, win, app);
            let (w, h) = (p.w, p.h);
            let gw = (w - WF_GUT).max(60.0);
            let ph = h - 20.0;
            if l.seq == 0 {
                p.text(gw / 2.0, ph / 2.0, "нет сигнала", c(T2), Al::C);
                return;
            }
            if let Some(img) = img {
                let ib = Bounds { origin: point(b.origin.x, b.origin.y), size: size(px(gw as f32), px(ph as f32)) };
                let _ = p.win.paint_image(ib, ib, Corners::default(), img, 0, false);
            }
            if l.wf_n < WF_N {
                p.rect(0.0, 0.0, ((WF_N - l.wf_n) as f64 / WF_N as f64 * gw).round(), ph, c(0));
            }
            for (f, lab) in [(100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1к"), (2000.0, "2к"), (5000.0, "5к"), (10000.0, "10к")] {
                let y = wf_y(f, ph).round() + 0.5;
                p.seg(0.0, y, gw, y, ca(0xffffff, 0.07), 1.0, None);
                let tw = p.text_width(lab, 10.0, 400.0);
                p.rect(3.0, y - 7.0, tw + 6.0, 13.0, ca(0, 0.55));
                p.text_with(6.0, y, lab, c(T1), Al::L, 10.0, 400.0);
            }
            let secs = WF_N as f64 * l.wf_dt;
            p.text_with(4.0, h - 8.0, &format!("−{} с", secs.round()), c(T3), Al::L, 10.0, 400.0);
            p.text_with(gw / 2.0, h - 8.0, &format!("−{} с", (secs / 2.0).round()), c(T3), Al::C, 10.0, 400.0);
            p.text_with(gw - 2.0, h - 8.0, "сейчас", c(T3), Al::R, 10.0, 400.0);
            p.seg(gw + 0.5, 0.0, gw + 0.5, ph, c(LN), 1.0, None);
            let src = if use_after { &l.taft } else { &l.tbef };
            let (px0, pw) = (gw + 4.0, 36.0);
            let prof: Vec<Pt> = (0..NB).map(|i| (px0 + ((src[i] - WF_LO) / (WF_HI - WF_LO)).clamp(0.0, 1.0) * pw, wf_y(fb(i), ph))).collect();
            p.line(&prof, c(0x5a5a5a), 1.0, None);
            if m.on("res") {
                for i in 0..m.bands("res").len() {
                    if m.bon("res", i) {
                        let y = wf_y(m.bv("res", i, "f").clamp(fb(0), fb(NB - 1)), ph);
                        p.dot(px0 + pw + 2.0, y, 2.5, Some(c(MBC[i % 6])), None);
                    }
                }
            }
            let lr = &l.live_res;
            let n = lr.len().min(6);
            let lx = gw + 46.0;
            let lw = w - lx - 4.0;
            let mut marks = [Mark::default(); 6];
            if n == 0 {
                p.text(lx, 14.0, "звона нет", c(T3), Al::L);
                geo.borrow_mut().marks = marks;
                return;
            }
            let mut per = [0.0; 6];
            let mut ty = [0.0; 6];
            for k in 0..n {
                let r = &lr[n - 1 - k];
                let mk = &mut marks[k];
                mk.on = true;
                mk.f = fin(r.f as f64, 1000.0);
                mk.prom = fin(r.prom as f64, 0.0);
                per[k] = fin(r.persist as f64, 1.0).clamp(0.0, 1.0);
                ty[k] = wf_y(mk.f.clamp(fb(0), fb(NB - 1)), ph);
                mk.y = ty[k] - 10.0;
            }
            for k in 1..n {
                if marks[k].y < marks[k - 1].y + 22.0 {
                    marks[k].y = marks[k - 1].y + 22.0;
                }
            }
            let over = marks[n - 1].y + 20.0 - ph;
            if over > 0.0 {
                for mk in marks.iter_mut().take(n) {
                    mk.y -= over;
                }
            }
            for k in 0..n {
                if marks[k].y < 0.0 {
                    marks[k].y = 0.0;
                }
                if k > 0 && marks[k].y < marks[k - 1].y + 22.0 {
                    marks[k].y = marks[k - 1].y + 22.0;
                }
            }
            for k in 0..n {
                let al = (0.45 + 0.55 * per[k]) as f32;
                let mk = &mut marks[k];
                let is_hov = hov == k as i32;
                let given = viz::res_on_near(&m, mk.f);
                let col = ca(0xeab308, al);
                p.seg(0.0, ty[k], gw, ty[k], ca(0xeab308, 0.25 * al), 1.0, Some(&[3.0, 4.0]));
                p.seg(gw - 6.0, ty[k], lx, mk.y + 10.0, col, 1.0, None);
                mk.x = lx;
                mk.w = lw;
                mk.h = 20.0;
                p.rrect(mk.x, mk.y, mk.w, mk.h, 6.0, Some(if is_hov { c(0xeab308) } else { ca(0xeab308, 0.12 * al) }), Some((col, 1.0)));
                let t = format!("{} +{} дБ{}", fmt_hz(mk.f), mk.prom.round(), if given { " ✓" } else { "" });
                p.text(mk.x + 7.0, mk.y + 10.5, &t, if is_hov { c(0) } else { col }, Al::L);
            }
            geo.borrow_mut().marks = marks;
        },
    )
    .size_full();
    let gk: SharedString = "wf".into();
    let (k1, k2) = (gk.clone(), gk.clone());
    let hit = |ui: &Ui, x: f64, y: f64| -> i32 {
        let g = ui.viz_geo.borrow();
        g.marks.iter().position(|mk| mk.on && x >= mk.x && x <= mk.x + mk.w && y >= mk.y - 2.0 && y <= mk.y + mk.h + 2.0).map(|k| k as i32).unwrap_or(-1)
    };
    div()
        .id("wfCv")
        .size_full()
        .when(ui.viz.wf_hov >= 0, |d| d.cursor_pointer())
        .child(cv)
        .child(super::geo_probe(&ui.geo, gk))
        .on_mouse_move(cx.listener(move |ui, e: &MouseMoveEvent, _, cx| {
            let Some(b) = ui.geo.borrow().get(&k1).copied() else { return };
            let (ox, oy) = origin_of(b);
            let (x, y) = pt_of(e.position);
            let k = hit(ui, x - ox, y - oy);
            if k != ui.viz.wf_hov {
                ui.viz.wf_hov = k;
                cx.notify();
            }
        }))
        .on_hover(cx.listener(|ui, h: &bool, _, cx| {
            if !*h && ui.viz.wf_hov >= 0 {
                ui.viz.wf_hov = -1;
                cx.notify();
            }
        }))
        .on_mouse_down(MouseButton::Left, cx.listener(move |ui, e: &gpui::MouseDownEvent, _, cx| {
            let Some(b) = ui.geo.borrow().get(&k2).copied() else { return };
            let (ox, oy) = origin_of(b);
            let (x, y) = pt_of(e.position);
            let k = hit(ui, x - ox, y - oy);
            if k >= 0 {
                let mk = ui.viz_geo.borrow().marks[k as usize];
                viz::send_to_res(ui, mk.f, mk.prom);
                cx.notify();
            }
        }))
}

fn starts(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let mut groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for p in ui.chain_presets.iter().filter(|p| p.builtin) {
        let g = p.group.unwrap_or(OTHER_GROUP).to_string();
        match groups.iter_mut().find(|(n, _)| *n == g) {
            Some((_, v)) => v.push((p.name.clone(), p.description.clone())),
            None => groups.push((g, vec![(p.name.clone(), p.description.clone())])),
        }
    }
    if ui.preset != ui.chip_for {
        ui.chip_for = ui.preset.clone();
        if let Some(g) = ui.preset.as_ref().and_then(|n| ui.chain_presets.iter().find(|p| p.builtin && &p.name == n)).map(|p| p.group.unwrap_or(OTHER_GROUP).to_string()) {
            ui.chip_group = Some(g);
        }
    }
    if !ui.chip_group.as_ref().is_some_and(|g| groups.iter().any(|(n, _)| n == g)) {
        ui.chip_group = groups.first().map(|(n, _)| n.clone());
    }
    let cur = ui.chip_group.clone();
    let items = groups
        .iter()
        .map(|(g, _)| {
            let g2 = g.clone();
            seg_item(g.clone(), Some(g) == cur.as_ref(), act(move |ui, _, cx| {
                ui.chip_group = Some(g2.clone());
                cx.notify();
            }))
        })
        .collect();
    let mut chips = div().flex().flex_wrap().gap(px(8.0));
    let list = groups.into_iter().find(|(g, _)| Some(g) == cur.as_ref()).map(|(_, v)| v).unwrap_or_default();
    for (i, (name, desc)) in list.into_iter().enumerate() {
        let on = ui.preset.as_deref() == Some(name.as_str()) && !ui.dirty;
        let n2 = name.clone();
        chips = chips.child(with_tip(
            div()
                .id(gpui::ElementId::NamedInteger("chip".into(), i as u64))
                .h(px(28.0))
                .px(px(12.0))
                .flex()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(c(if on { T0 } else { LN2 }))
                .bg(c(if on { T0 } else { BG1 }))
                .text_size(px(12.5))
                .text_color(c(if on { 0 } else { T1 }))
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(move |s| if on { s } else { s.border_color(c(LN3)).text_color(c(T0)) })
                .child(name)
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.load_chain_preset(&n2);
                    cx.notify();
                })),
            desc,
        ));
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(10.0))
        .gap_y(px(8.0))
        .mx(px(2.0))
        .text_size(px(12.5))
        .text_color(c(T2))
        .child("Начать с:")
        .child(seg("chipGroups", items, false, false, cx))
        .child(chips)
}

fn tone_label(v: f64) -> String {
    if v.abs() < 3.0 {
        "Нейтрально".into()
    } else {
        format!("{} {}", if v > 0.0 { "Ярче" } else { "Темнее" }, v.abs().round())
    }
}

/// What a macro's module is doing right now: bar fraction and text.
fn macro_act(ui: &Ui, i: usize) -> (f64, String) {
    let mc = &MACROS[i];
    let l = ui.live.borrow();
    let lv = !ui.bypass && l.seq > 0;
    let m = &ui.m;
    match mc.module {
        "eq" => {
            let g = if lv && m.on("eq") { m.bv("eq", 2, "g") } else { 0.0 };
            let f = band_spec("eq").iter().find(|s| s.key == "f").map(|s| fmt_num(s, m.bv("eq", 2, "f"))).unwrap_or_default();
            ((g.abs() / 6.0).clamp(0.0, 1.0), format!("{}{:.1} дБ на {f}", if g < 0.0 { "−" } else { "+" }, g.abs()))
        }
        "sat" => {
            let a = if lv && m.on("sat") { m.v("sat", "drive") / 100.0 * m.v("sat", "mix") / 100.0 * 6.0 } else { 0.0 };
            ((a / 6.0).clamp(0.0, 1.0), if a < 0.05 { "выключена".into() } else { format!("+{a:.1} дБ гармоник") })
        }
        id => {
            let a = if lv { l.gs(id) } else { 0.0 };
            ((a.abs() / 24.0).clamp(0.0, 1.0), if a.abs() < 0.1 { "сейчас не вмешивается".into() } else { format!("сейчас −{:.1} дБ", a.abs()) })
        }
    }
}

fn macros(ui: &mut Ui, narrow: bool, cx: &mut Context<Ui>) -> Div {
    let mut g = div().grid().grid_cols(if narrow { 2 } else { 3 }).gap(px(12.0));
    for (i, mc) in MACROS.iter().enumerate() {
        let col = spec(mc.module).color;
        let t = Target::Macro(i);
        let info = ui.tinfo(t);
        let v = info.v;
        let off = !mc.bipolar && v < 0.5;
        let vt = if mc.bipolar { tone_label(v) } else if v < 0.5 { "Выкл".into() } else { format!("{} %", v.round()) };
        let (a, at) = macro_act(ui, i);
        let drag = matches!(ui.drag, Some(super::Drag::Knob { t: d, .. }) if d == t);
        let k = knob(format!("mk:{i}"), t, info, col, 84.0, None, None, drag, cx);
        let module = mc.module;
        g = g.child(
            div()
                .flex()
                .items_center()
                .gap(px(14.0))
                .p(px(14.0))
                .bg(c(BG1))
                .border_1()
                .border_color(c(LN))
                .rounded(px(12.0))
                .hover(|s| s.border_color(c(LN2)))
                .child(div().w(px(88.0)).flex_none().flex().justify_center().child(k))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().flex().items_center().gap(px(7.0)).text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(div().size(px(7.0)).rounded_full().bg(c(if off { T3 } else { col }))).child(mc.name))
                        .child(div().mt(px(2.0)).text_size(px(12.0)).line_height(px(17.0)).text_color(c(T2)).child(mc.desc))
                        .child(div().mt(px(8.0)).text_size(px(19.0)).font_weight(FontWeight::SEMIBOLD).font_family(MONO_FONT).text_color(c(if off { T3 } else { T0 })).child(vt))
                        .child(
                            div()
                                .mt(px(5.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .text_color(c(T2))
                                .child(div().w(px(44.0)).h(px(3.0)).flex_none().rounded(px(2.0)).bg(c(BG3)).overflow_hidden().child(div().h_full().w(gpui::relative(a as f32)).bg(c(col))))
                                .child(div().min_w_0().truncate().child(at)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("mcmore:{i}")))
                                .mt(px(8.0))
                                .text_size(px(11.5))
                                .text_color(c(T2))
                                .cursor_pointer()
                                .hover(|s| s.text_color(c(T0)))
                                .child("Тонко настроить →")
                                .on_click(cx.listener(move |ui, _, _, cx| {
                                    ui.select_module(module);
                                    cx.notify();
                                })),
                        ),
                ),
        );
    }
    g
}
