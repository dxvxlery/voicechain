//! Small building blocks: buttons, segmented switches, toggles, sliders, knobs, meters,
//! drop-down lists, a one-line text field, tooltips and line icons.

use std::f64::consts::PI;
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, prelude::*, px, AnyView, App, Context, Div, ElementId, FontWeight,
    Hsla, MouseButton, MouseDownEvent, Pixels, Render, ScrollEvent, SharedString, Stateful, Window,
};

use super::paint::Painter;
use super::theme::*;
use super::Ui;

pub type Act = Rc<dyn Fn(&mut Ui, &mut Window, &mut Context<Ui>)>;

pub fn act(f: impl Fn(&mut Ui, &mut Window, &mut Context<Ui>) + 'static) -> Act {
    Rc::new(f)
}

pub fn id(s: impl Into<SharedString>) -> ElementId {
    ElementId::Name(s.into())
}

// ---------- tooltip ----------

pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(360.0))
            .px(px(8.0))
            .py(px(5.0))
            .bg(c(BG3))
            .border_1()
            .border_color(c(LN3))
            .rounded(px(6.0))
            .text_size(px(12.0))
            .text_color(c(T0))
            .font_family(UI_FONT)
            .child(self.0.clone())
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let t: SharedString = text.into();
    move |_, cx| cx.new(|_| Tip(t.clone())).into()
}

/// Adds a tooltip when the text is not empty.
pub fn with_tip(el: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let t: SharedString = text.into();
    if t.is_empty() { el } else { el.tooltip(tip(t)) }
}

// ---------- buttons ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Normal,
    Primary,
    Small,
    SmallPrimary,
}

pub fn btn(key: impl Into<SharedString>, kind: Kind, cx: &mut Context<Ui>, on: impl Fn(&mut Ui, &mut Window, &mut Context<Ui>) + 'static) -> Stateful<Div> {
    let primary = matches!(kind, Kind::Primary | Kind::SmallPrimary);
    let small = matches!(kind, Kind::Small | Kind::SmallPrimary);
    let (bg, bd, fg) = if primary { (T0, T0, 0x000000) } else { (BG1, LN2, T1) };
    div()
        .id(id(key))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .h(px(if small { 26.0 } else { 28.0 }))
        .px(px(if small { 9.0 } else { 11.0 }))
        .border_1()
        .border_color(c(bd))
        .bg(c(bg))
        .rounded(px(6.0))
        .text_color(c(fg))
        .text_size(px(if small { 12.0 } else { 12.5 }))
        .when(primary, |d| d.font_weight(FontWeight::MEDIUM))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| if primary { s.bg(c(0xffffff)) } else { s.border_color(c(LN3)).text_color(c(T0)) })
        .on_click(cx.listener(move |ui, _, w, cx| on(ui, w, cx)))
}

/// A disabled-looking button that does nothing.
pub fn btn_off(key: impl Into<SharedString>, kind: Kind) -> Stateful<Div> {
    let small = matches!(kind, Kind::Small | Kind::SmallPrimary);
    let primary = matches!(kind, Kind::Primary | Kind::SmallPrimary);
    div()
        .id(id(key))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .h(px(if small { 26.0 } else { 28.0 }))
        .px(px(if small { 9.0 } else { 11.0 }))
        .border_1()
        .border_color(c(if primary { T0 } else { LN2 }))
        .bg(c(if primary { T0 } else { BG1 }))
        .text_color(c(if primary { 0 } else { T1 }))
        .rounded(px(6.0))
        .text_size(px(if small { 12.0 } else { 12.5 }))
        .opacity(0.4)
        .whitespace_nowrap()
}

/// Underlined text button.
pub fn link(key: impl Into<SharedString>, label: impl Into<SharedString>, cx: &mut Context<Ui>, on: impl Fn(&mut Ui, &mut Window, &mut Context<Ui>) + 'static) -> Stateful<Div> {
    div()
        .id(id(key))
        .text_size(px(12.0))
        .text_color(c(T2))
        .underline()
        .cursor_pointer()
        .hover(|s| s.text_color(c(T0)))
        .child(label.into())
        .on_click(cx.listener(move |ui, _, w, cx| on(ui, w, cx)))
}

/// The ✕ in a dialog or a banner.
pub fn close_x(key: impl Into<SharedString>, title: &str, cx: &mut Context<Ui>, on: impl Fn(&mut Ui, &mut Window, &mut Context<Ui>) + 'static) -> Stateful<Div> {
    with_tip(
        div()
            .id(id(key))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.0))
            .rounded(px(5.0))
            .text_color(c(T2))
            .text_size(px(13.0))
            .cursor_pointer()
            .hover(|s| s.bg(c(BG3)).text_color(c(T0)))
            .child("✕")
            .on_click(cx.listener(move |ui, _, w, cx| on(ui, w, cx))),
        title.to_string(),
    )
}

// ---------- segmented switch ----------

pub struct SegItem {
    pub label: SharedString,
    pub on: bool,
    pub dim: bool,
    pub dot: Option<u32>,
    pub act: Act,
}

pub fn seg_item(label: impl Into<SharedString>, on: bool, a: Act) -> SegItem {
    SegItem { label: label.into(), on, dim: false, dot: None, act: a }
}

pub fn seg(key: &str, items: Vec<SegItem>, full: bool, disabled: bool, cx: &mut Context<Ui>) -> Div {
    let mut d = div()
        .flex()
        .flex_none()
        .bg(c(BG1))
        .border_1()
        .border_color(c(LN2))
        .rounded(px(7.0))
        .p(px(2.0))
        .gap(px(2.0))
        .when(full, |d| d.w_full())
        .when(disabled, |d| d.opacity(0.35));
    for (i, it) in items.into_iter().enumerate() {
        let a = it.act.clone();
        let mut b = div()
            .id(ElementId::NamedInteger(SharedString::from(key.to_string()), i as u64))
            .flex()
            .items_center()
            .justify_center()
            .h(px(22.0))
            .px(px(if full { 4.0 } else { 10.0 }))
            .rounded(px(5.0))
            .text_size(px(12.0))
            .whitespace_nowrap()
            .text_color(c(if it.on { T0 } else if it.dim { T3 } else { T2 }))
            .when(it.dim, |d| d.line_through())
            .when(full, |d| d.flex_1())
            .when(it.on, |d| d.bg(c(BG4)).border_1().border_color(c(0x333333)))
            .when(!it.on && !disabled, |d| d.cursor_pointer().hover(|s| s.text_color(c(T0))));
        if let Some(col) = it.dot {
            b = b.child(div().size(px(6.0)).rounded_full().bg(c(col)).mr(px(5.0)));
        }
        b = b.child(it.label);
        if !disabled {
            b = b.on_click(cx.listener(move |ui, _, w, cx| a(ui, w, cx)));
        }
        d = d.child(b);
    }
    d
}

// ---------- toggle switch ----------

pub fn switch(key: impl Into<SharedString>, on: bool, disabled: bool, cx: &mut Context<Ui>, a: impl Fn(&mut Ui, &mut Window, &mut Context<Ui>) + 'static) -> Stateful<Div> {
    let mut d = div()
        .id(id(key))
        .relative()
        .flex_none()
        .w(px(30.0))
        .h(px(18.0))
        .rounded(px(9.0))
        .bg(c(if on { OK } else { LN2 }))
        .child(div().absolute().top(px(2.0)).left(px(if on { 14.0 } else { 2.0 })).size(px(14.0)).rounded_full().bg(c(if on { 0xffffff } else { 0x8a8a8a })))
        .when(disabled, |d| d.opacity(0.35));
    if !disabled {
        d = d.cursor_pointer().on_click(cx.listener(move |ui, _, w, cx| a(ui, w, cx)));
    }
    d
}

// ---------- values the knobs and sliders change ----------

/// What a knob or a slider edits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Param(&'static str, &'static str),
    Band(&'static str, usize, &'static str),
    Macro(usize),
    InGain,
    HpVol,
    CbVol,
    /// The wizard's «Насколько заметно менять звук».
    Wz,
}

#[derive(Clone, Copy, Debug)]
pub struct TInfo {
    pub v: f64,
    pub lo: f64,
    pub hi: f64,
    pub log: bool,
    pub def: f64,
    pub bipolar: bool,
    pub step: f64,
}

impl TInfo {
    pub fn norm(&self) -> f64 {
        let n = if self.log && self.lo > 0.0 { (self.v / self.lo).ln() / (self.hi / self.lo).ln() } else { (self.v - self.lo) / (self.hi - self.lo) };
        if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.0 }
    }

    pub fn from_norm(&self, n: f64) -> f64 {
        let n = n.clamp(0.0, 1.0);
        let v = if self.log && self.lo > 0.0 { self.lo * (self.hi / self.lo).powf(n) } else { self.lo + n * (self.hi - self.lo) };
        if self.step > 0.0 { (v / self.step).round() * self.step } else { v }
    }
}

// ---------- knob ----------

pub fn knob_arc(p: &mut Painter, cx0: f64, cy0: f64, r: f64, a0: f64, a1: f64, col: Hsla, lw: f64) {
    // Angles in degrees, 0 at the top, clockwise.
    let (a0, a1) = if a1 < a0 { (a1, a0) } else { (a0, a1) };
    let n = (((a1 - a0) / 6.0).ceil() as usize).max(2);
    let pts: Vec<(f64, f64)> = (0..=n)
        .map(|k| {
            let a = (a0 + (a1 - a0) * k as f64 / n as f64) * PI / 180.0;
            (cx0 + r * a.sin(), cy0 - r * a.cos())
        })
        .collect();
    p.line(&pts, col, lw, None);
}

/// A rotary knob drawn `size` px wide. `value`/`label` under it unless `bare`.
pub fn knob(key: impl Into<SharedString>, t: Target, info: TInfo, color: u32, size: f32, value: Option<String>, label: Option<&str>, dragging: bool, cx: &mut Context<Ui>) -> Stateful<Div> {
    let key: SharedString = key.into();
    let n = info.norm();
    let bip = info.bipolar;
    let dial = canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let mut p = Painter::new(b, win, app);
            let s = p.w.min(p.h);
            let k = s / 100.0;
            let (cx0, cy0) = (p.w / 2.0, p.h / 2.0);
            knob_arc(&mut p, cx0, cy0, 40.0 * k, -135.0, 135.0, c(0x262626), 7.0 * k);
            let a = -135.0 + 270.0 * n;
            let a0 = if bip { 0.0 } else { -135.0 };
            if (a - a0).abs() >= 0.6 {
                knob_arc(&mut p, cx0, cy0, 40.0 * k, a0, a, c(color), 7.0 * k);
            }
            p.dot(cx0, cy0, 28.0 * k, Some(c(0x141414)), Some((c(if dragging { 0x555555 } else { 0x2e2e2e }), 1.5 * k)));
            let ar = a * PI / 180.0;
            let (sx, sy) = (ar.sin(), -ar.cos());
            p.seg(cx0 + sx * 15.0 * k, cy0 + sy * 15.0 * k, cx0 + sx * 25.0 * k, cy0 + sy * 25.0 * k, c(T0), 4.0 * k, None);
        },
    )
    .size(px(size));
    let mut col = div()
        .id(id(key.clone()))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(3.0))
        .min_w_0()
        .child(
            div()
                .id(id(format!("{key}:dial")))
                .cursor_ns_resize()
                .child(dial)
                .on_mouse_down(MouseButton::Left, cx.listener(move |ui, e: &MouseDownEvent, _, cx| ui.knob_down(t, e, cx)))
                .on_scroll(cx.listener(move |ui, e: &ScrollEvent, _, cx| ui.knob_wheel(t, e, cx)))
                .tooltip(tip(format!("{}: тяни вверх-вниз или крути колесом. Shift — точнее, двойной клик — сброс.", label.unwrap_or("Значение")))),
        );
    if let Some(v) = value {
        col = col.child(div().mt(px(2.0)).text_size(px(11.5)).font_family(MONO_FONT).text_color(c(if dragging { color } else { T0 })).whitespace_nowrap().child(v));
    }
    if let Some(l) = label {
        col = col.child(div().text_size(px(11.0)).text_color(c(T2)).whitespace_nowrap().child(l.to_string()));
    }
    col
}

// ---------- horizontal slider ----------

pub fn slider(key: impl Into<SharedString>, t: Target, info: TInfo, ui: &Ui, cx: &mut Context<Ui>) -> Stateful<Div> {
    let key: SharedString = key.into();
    let n = info.norm() as f32;
    let k2 = key.clone();
    div()
        .id(id(key.clone()))
        .child(super::geo_probe(&ui.geo, key))
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(16.0))
        .cursor_pointer()
        .child(div().absolute().left_0().right_0().top(px(6.0)).h(px(4.0)).rounded(px(2.0)).bg(c(LN2)))
        .child(div().absolute().left_0().top(px(6.0)).h(px(4.0)).rounded(px(2.0)).bg(c(T1)).w(gpui::relative(n)))
        .child(
            div()
                .absolute()
                .top(px(1.0))
                .left(gpui::relative(n))
                .ml(px(-7.0))
                .size(px(14.0))
                .rounded_full()
                .bg(c(0xffffff))
                .border(px(3.0))
                .border_color(c(BG1)),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(move |ui, e: &MouseDownEvent, _, cx| ui.slider_down(t, k2.clone(), e, cx)))
        .on_scroll(cx.listener(move |ui, e: &ScrollEvent, _, cx| ui.knob_wheel(t, e, cx)))
}

// ---------- meter ----------

/// Level meter: `n` the level (0..1), `pk` the held peak.
pub fn meter(n: f64, pk: f64, h: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let mut p = Painter::new(b, win, app);
            let (w, hh) = (p.w, p.h);
            let r = hh / 2.0;
            p.rrect(0.0, 0.0, w, hh, r, Some(c(BG3)), None);
            let lw = (w * n).max(0.0);
            if lw > 0.5 {
                // The gradient is the full meter; only the lit part is shown.
                let stops = [(0.0, 0x15803d), (0.66, 0x22c55e), (0.84, 0xeab308), (0.96, 0xef4444)];
                let mut x = 0.0;
                for k in 0..stops.len() {
                    let x1 = if k + 1 < stops.len() { stops[k + 1].0 * w } else { w };
                    let seg_end = x1.min(lw);
                    if seg_end > x {
                        p.rect(x, 0.0, seg_end - x, hh, c(stops[k].1));
                    }
                    x = x1;
                    if x >= lw {
                        break;
                    }
                }
            }
            if pk > 0.005 {
                p.rect((w * pk - 2.0).max(0.0), 0.0, 2.0, hh, c(0xffffff));
            }
        },
    )
    .w_full()
    .h(px(h))
    .rounded(px(h / 2.0))
    .overflow_hidden()
}

// ---------- drop-down list ----------

pub struct DdItem {
    pub label: SharedString,
    pub enabled: bool,
    pub on: bool,
    pub act: Act,
}

pub fn dd_item(label: impl Into<SharedString>, on: bool, a: Act) -> DdItem {
    DdItem { label: label.into(), enabled: true, on, act: a }
}

/// A select-like button; the list opens below it while `open`.
pub fn dropdown(key: &str, current: impl Into<SharedString>, open: bool, disabled: bool, items: Vec<DdItem>, cx: &mut Context<Ui>) -> Div {
    let k = key.to_string();
    let mut btn = div()
        .id(id(format!("dd:{key}")))
        .flex()
        .items_center()
        .h(px(30.0))
        .w_full()
        .pl(px(10.0))
        .pr(px(10.0))
        .bg(c(BG2))
        .border_1()
        .border_color(c(if open { LN3 } else { LN2 }))
        .rounded(px(6.0))
        .text_size(px(12.5))
        .text_color(c(T0))
        .child(div().flex_1().min_w_0().truncate().child(current.into()))
        .child(icon(Icon::Chevron, 10.0, 0x888888))
        .when(disabled, |d| d.opacity(0.5));
    if !disabled {
        btn = btn.cursor_pointer().hover(|s| s.border_color(c(LN3))).on_click(cx.listener(move |ui, _, _, cx| {
            ui.open_dd = if ui.open_dd.as_deref() == Some(k.as_str()) { None } else { Some(k.clone()) };
            cx.notify();
        }));
    }
    let mut wrap = div().relative().w_full().flex().flex_col().child(btn);
    if open {
        let mut list = div()
            .id(id(format!("ddl:{key}")))
            .flex()
            .flex_col()
            .min_w(px(220.0))
            .max_h(px(320.0))
            .overflow_y_scroll()
            .mt(px(4.0))
            .p(px(4.0))
            .bg(c(BG1))
            .border_1()
            .border_color(c(LN2))
            .rounded(px(8.0))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|ui, _, _, cx| {
                ui.open_dd = None;
                cx.notify();
            }));
        for (i, it) in items.into_iter().enumerate() {
            let a = it.act.clone();
            let mut row = div()
                .id(ElementId::NamedInteger(SharedString::from(format!("ddi:{key}")), i as u64))
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(5.0))
                .text_size(px(12.5))
                .text_color(c(if it.enabled { T0 } else { 0x555555 }))
                .when(it.on, |d| d.bg(c(BG3)))
                .child(it.label);
            if it.enabled {
                row = row.cursor_pointer().hover(|s| s.bg(c(BG3))).on_click(cx.listener(move |ui, _, w, cx| {
                    ui.open_dd = None;
                    a(ui, w, cx);
                    cx.notify();
                }));
            }
            list = list.child(row);
        }
        wrap = wrap.child(deferred(anchored().snap_to_window_with_margin(px(8.0)).child(list)).with_priority(2));
    }
    wrap
}

// ---------- one-line text field (preset names) ----------

pub struct NameEdit {
    pub key: &'static str,
    pub text: String,
    /// Freshly opened: the first key replaces the suggested name, like a selected input.
    pub fresh: bool,
    pub focus: gpui::FocusHandle,
}

pub fn name_field(ne: &NameEdit, color: u32, round: bool, cx: &mut Context<Ui>) -> impl IntoElement {
    let caret = div().w(px(1.0)).h(px(14.0)).bg(c(T0));
    let text = div().child(ne.text.clone()).when(ne.fresh, |d| d.bg(c(0x264f78)));
    div()
        .id(id(format!("name:{}", ne.key)))
        .track_focus(&ne.focus)
        .flex()
        .items_center()
        .h(px(if round { 26.0 } else { 28.0 }))
        .min_w(px(140.0))
        .flex_1()
        .px(px(10.0))
        .rounded(px(if round { 13.0 } else { 6.0 }))
        .border_1()
        .border_color(c(color))
        .bg(c(BG))
        .text_size(px(12.0))
        .text_color(c(T0))
        .overflow_hidden()
        .child(text)
        .child(caret)
        .on_key_down(cx.listener(|ui, e: &gpui::KeyDownEvent, w, cx| {
            cx.stop_propagation();
            ui.name_key(e, w, cx);
        }))
        .on_mouse_down_out(cx.listener(|ui, _, w, cx| ui.name_finish(false, w, cx)))
}

// ---------- line icons ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Power,
    X,
    Plus,
    Gear,
    Undo,
    Redo,
    Mic,
    Headphones,
    Cable,
    Sparkle,
    Err,
    Mute,
    Chevron,
    Logo,
}

pub fn icon(kind: Icon, size: f32, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let mut p = Painter::new(b, win, app);
            let k = p.w / 16.0;
            let col = c(color);
            let lw = 1.5 * k;
            let pt = |x: f64, y: f64| (x * k, y * k);
            let circ = |p: &mut Painter, x: f64, y: f64, r: f64, a0: f64, a1: f64| {
                let n = 24;
                let pts: Vec<(f64, f64)> = (0..=n)
                    .map(|i| {
                        let a = (a0 + (a1 - a0) * i as f64 / n as f64) * PI / 180.0;
                        ((x + r * a.sin()) * k, (y - r * a.cos()) * k)
                    })
                    .collect();
                p.line(&pts, col, lw, None);
            };
            match kind {
                Icon::Power => {
                    p.seg(8.0 * k, 2.0 * k, 8.0 * k, 8.0 * k, col, 1.7 * k, None);
                    circ(&mut p, 8.0, 8.6, 5.0, 45.0, 315.0);
                }
                Icon::X => {
                    p.seg(3.5 * k, 3.5 * k, 12.5 * k, 12.5 * k, col, lw, None);
                    p.seg(12.5 * k, 3.5 * k, 3.5 * k, 12.5 * k, col, lw, None);
                }
                Icon::Plus => {
                    p.seg(8.0 * k, 2.0 * k, 8.0 * k, 14.0 * k, col, lw, None);
                    p.seg(2.0 * k, 8.0 * k, 14.0 * k, 8.0 * k, col, lw, None);
                }
                Icon::Chevron => p.line(&[pt(4.0, 6.0), pt(8.0, 10.0), pt(12.0, 6.0)], col, 1.6 * k, None),
                Icon::Gear => {
                    circ(&mut p, 8.0, 8.0, 2.2, 0.0, 360.0);
                    for (a, b) in [((8.0, 1.5), (8.0, 3.5)), ((8.0, 12.5), (8.0, 14.5)), ((1.5, 8.0), (3.5, 8.0)), ((12.5, 8.0), (14.5, 8.0)), ((3.4, 3.4), (4.8, 4.8)), ((11.2, 11.2), (12.6, 12.6)), ((3.4, 12.6), (4.8, 11.2)), ((11.2, 4.8), (12.6, 3.4))] {
                        p.seg(a.0 * k, a.1 * k, b.0 * k, b.1 * k, col, 1.4 * k, None);
                    }
                }
                Icon::Undo | Icon::Redo => {
                    let m = |x: f64| if kind == Icon::Undo { x } else { 16.0 - x };
                    p.line(&[pt(m(5.5), 3.5), pt(m(2.5), 6.5), pt(m(5.5), 9.5)], col, lw, None);
                    let mut pts = vec![pt(m(2.5), 6.5), pt(m(9.5), 6.5)];
                    for i in 0..=12 {
                        let a = -PI / 2.0 + PI * i as f64 / 12.0;
                        let x = 9.5 + 4.0 * a.cos();
                        pts.push(pt(m(x), 10.5 + 4.0 * a.sin()));
                    }
                    pts.push(pt(m(7.0), 14.5));
                    p.line(&pts, col, lw, None);
                }
                Icon::Mic | Icon::Mute => {
                    p.rrect(5.5 * k, 1.5 * k, 5.0 * k, 8.0 * k, 2.5 * k, None, Some((col, 1.4 * k)));
                    circ(&mut p, 8.0, 7.5, 5.0, 90.0, 270.0);
                    p.seg(8.0 * k, 12.5 * k, 8.0 * k, 14.5 * k, col, 1.4 * k, None);
                    if kind == Icon::Mute {
                        p.seg(2.0 * k, 2.0 * k, 14.0 * k, 14.0 * k, col, 1.5 * k, None);
                    }
                }
                Icon::Headphones => {
                    circ(&mut p, 8.0, 8.0, 5.5, -90.0, 90.0);
                    p.seg(2.5 * k, 8.0 * k, 2.5 * k, 11.0 * k, col, 1.4 * k, None);
                    p.seg(13.5 * k, 8.0 * k, 13.5 * k, 11.0 * k, col, 1.4 * k, None);
                    p.rrect(2.0 * k, 10.0 * k, 3.0 * k, 4.5 * k, k, None, Some((col, 1.4 * k)));
                    p.rrect(11.0 * k, 10.0 * k, 3.0 * k, 4.5 * k, k, None, Some((col, 1.4 * k)));
                }
                Icon::Cable => {
                    p.seg(1.5 * k, 8.0 * k, 4.5 * k, 8.0 * k, col, 1.4 * k, None);
                    p.seg(11.5 * k, 8.0 * k, 14.5 * k, 8.0 * k, col, 1.4 * k, None);
                    p.rrect(4.5 * k, 5.5 * k, 7.0 * k, 5.0 * k, 0.0, None, Some((col, 1.4 * k)));
                }
                Icon::Sparkle => {
                    let star = |cx0: f64, cy0: f64, r: f64, ri: f64| -> Vec<(f64, f64)> {
                        (0..=8)
                            .map(|i| {
                                let a = PI / 4.0 * i as f64;
                                let rr = if i % 2 == 0 { r } else { ri };
                                ((cx0 + rr * a.sin()) * k, (cy0 - rr * a.cos()) * k)
                            })
                            .collect()
                    };
                    p.line(&star(8.0, 6.9, 5.4, 1.6), col, 1.4 * k, None);
                    p.line(&star(13.0, 13.5, 2.0, 0.6), col, 1.2 * k, None);
                }
                Icon::Err => {
                    circ(&mut p, 8.0, 8.0, 6.5, 0.0, 360.0);
                    p.seg(8.0 * k, 4.5 * k, 8.0 * k, 8.5 * k, col, 1.6 * k, None);
                    p.dot(8.0 * k, 11.0 * k, 0.9 * k, Some(col), None);
                }
                Icon::Logo => {
                    p.rrect(0.0, 0.0, 16.0 * k, 16.0 * k, 4.0 * k, Some(c(T0)), None);
                    for (x, y0, y1) in [(4.4, 6.7, 9.3), (6.8, 4.4, 11.6), (9.2, 5.8, 10.2), (11.6, 7.1, 8.9)] {
                        p.seg(x * k, y0 * k, x * k, y1 * k, c(0), 1.5 * k, None);
                    }
                }
            }
        },
    )
    .flex_none()
    .size(px(size))
}

// ---------- misc text pieces ----------

pub fn h6(t: impl Into<SharedString>) -> Div {
    div().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(c(T2)).child(t.into().to_uppercase())
}

pub fn note(t: impl Into<SharedString>, dim: bool) -> Div {
    div().text_size(px(12.0)).line_height(px(18.0)).text_color(c(if dim { T2 } else { T1 })).child(t.into())
}

pub fn kbd(t: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(11.5))
        .font_family(MONO_FONT)
        .text_color(c(T0))
        .bg(c(BG3))
        .border_1()
        .border_b(px(2.0))
        .border_color(c(LN2))
        .rounded(px(5.0))
        .px(px(6.0))
        .py(px(1.0))
        .child(t.into())
}

/// Text made of plain and bold pieces.
pub fn rich(parts: &[(&str, bool)], size: f32, col: u32) -> Div {
    let mut d = div().flex().flex_wrap().text_size(px(size)).line_height(px(size * 1.5)).text_color(c(col));
    for (t, bold) in parts {
        // Words wrap one by one so a long sentence breaks like text.
        for (i, w) in t.split(' ').enumerate() {
            if w.is_empty() {
                continue;
            }
            let lead = if i > 0 || t.starts_with(' ') { " " } else { "" };
            let s = format!("{lead}{w}");
            let mut piece = div().whitespace_nowrap().child(s);
            if *bold {
                piece = piece.text_color(c(T0)).font_weight(FontWeight::MEDIUM);
            }
            d = d.child(piece);
        }
    }
    d
}

pub fn px_of(v: Pixels) -> f64 {
    f32::from(v) as f64
}

pub fn pt_of(p: gpui::Point<Pixels>) -> (f64, f64) {
    (px_of(p.x), px_of(p.y))
}

pub fn origin_of(b: gpui::Bounds<Pixels>) -> (f64, f64) {
    pt_of(b.origin)
}

