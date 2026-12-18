//! The module editor: header, the module's graph and the column of its knobs.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, Context, ExternalPaths, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    PathPromptOptions, ScrollEvent, SharedString, Stateful, Div,
};
use serde_json::{json, Value};
use voicechain_chainstate::ChainState;

use super::live::fin;
use super::model::*;
use super::paint::Painter;
use super::theme::*;
use super::viz;
use super::widgets::*;
use super::{geo_probe, Drag, Ui};
use crate::core::voice::{self, MatchStatus};
use crate::core::Core;

type Job = Arc<Mutex<Option<Result<MatchStatus, String>>>>;

const REF_SPEECH: f32 = 20.0;

/// «EQ как у образца»: loading the sample, recording the own voice, their status.
#[derive(Default)]
pub struct RefState {
    pub busy: Option<&'static str>,
    pub err: String,
    pub rec: bool,
    pub speech: f32,
    pub own: bool,
    pub reff: bool,
    asked: bool,
    job: Option<Job>,
    name: Option<String>,
    last: Option<Instant>,
    dirty: bool,
}

impl RefState {
    pub fn stop_rec(&mut self, core: &Core) {
        if self.rec {
            self.rec = false;
            voice::capture_cancel(core);
        }
    }

    fn run(&mut self, core: &Arc<Core>, kind: &'static str, f: impl FnOnce(&Core) -> Result<MatchStatus, String> + Send + 'static) {
        let job: Job = Arc::default();
        let (j, core) = (job.clone(), core.clone());
        std::thread::spawn(move || {
            let r = f(&core);
            *j.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        });
        self.job = Some(job);
        self.busy = Some(kind);
        self.err.clear();
    }

    pub fn load(&mut self, core: &Arc<Core>, path: PathBuf) {
        if self.busy.is_some() || self.rec {
            return;
        }
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) {
            self.err = "Нужен WAV-файл".into();
            return;
        }
        self.name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        self.run(core, "ref", move |c| voice::match_reference_file(c, &path));
    }

    pub fn rec_start(&mut self, core: &Core) {
        self.err.clear();
        match voice::capture_start(core) {
            Ok(()) => {
                self.rec = true;
                self.speech = 0.0;
                self.last = None;
            }
            Err(e) => self.err = e,
        }
    }

    pub fn rec_done(&mut self, core: &Arc<Core>) {
        if !self.rec {
            return;
        }
        self.rec = false;
        self.name = None;
        self.run(core, "own", voice::match_own_finish);
    }

    pub fn poll(&mut self, core: &Arc<Core>, now: Instant) {
        if !self.asked {
            self.asked = true;
            let st = voice::match_status(core);
            self.own = st.own_ready;
            self.reff = st.reference_ready;
        }
        if self.rec && self.last.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(300)) {
            self.last = Some(now);
            if let Ok(s) = voice::capture_status(core) {
                self.speech = s.speech_seconds;
                if self.speech >= REF_SPEECH + 10.0 {
                    self.rec_done(core);
                }
            }
        }
        let done = self.job.as_ref().and_then(|j| j.lock().ok().and_then(|mut g| g.take()));
        if let Some(r) = done {
            self.job = None;
            self.busy = None;
            match r {
                Ok(st) => {
                    self.own = st.own_ready;
                    self.reff = st.reference_ready;
                    if st.gains_db.is_some() {
                        self.dirty = true;
                    }
                    if let Some(n) = self.name.take() {
                        let _ = core.set_param("refeq", "name", &json!(n));
                        self.dirty = true;
                    }
                }
                Err(e) => {
                    self.name = None;
                    self.err = e;
                }
            }
        }
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    fn status(&self, m: &Model) -> (String, u32) {
        match self.busy {
            Some("ref") => return ("Анализируем образец…".into(), T1),
            Some(_) => return ("Анализируем твой голос…".into(), T1),
            None => {}
        }
        if !self.err.is_empty() {
            return (self.err.clone(), ERR);
        }
        if self.rec {
            return (format!("Говори: почитай вслух любой текст. Речи записано {} из {} с", self.speech.floor(), REF_SPEECH), WARN);
        }
        let curve = m.ref_has_curve();
        if curve && self.own && self.reff {
            ("Готово: тембр подстроен под образец".into(), OK)
        } else if self.reff && !self.own {
            ("Теперь запиши свой голос — почитай вслух около 20 секунд".into(), T1)
        } else if curve {
            ("Кривая сохранена. Чтобы сделать новую — загрузи образец заново".into(), T1)
        } else {
            ("Возьми WAV с голосом, который тебе нравится (стрим, подкаст): 20–60 секунд чистой речи без музыки".into(), T1)
        }
    }
}

// ---------- helpers ----------

fn dragging(ui: &Ui, t: Target) -> bool {
    matches!(ui.drag, Some(Drag::Knob { t: d, .. }) if d == t)
}

pub fn pknob(ui: &Ui, id: &'static str, key: &'static str, color: u32, size: f32, cx: &mut Context<Ui>) -> Stateful<Div> {
    let t = Target::Param(id, key);
    let info = ui.tinfo(t);
    let ps = pspec(id, key);
    let value = ps.map(|p| fmt_num(p, info.v));
    knob(format!("k:{id}:{key}"), t, info, color, size, value, ps.map(|p| p.label), dragging(ui, t), cx)
}

fn bknob(ui: &Ui, id: &'static str, i: usize, key: &'static str, color: u32, size: f32, cx: &mut Context<Ui>) -> Stateful<Div> {
    let t = Target::Band(id, i, key);
    let info = ui.tinfo(t);
    let ps = band_spec(id).iter().find(|s| s.key == key);
    let value = ps.map(|p| fmt_num(p, info.v));
    knob(format!("b:{id}:{i}:{key}"), t, info, color, size, value, ps.map(|p| p.label), dragging(ui, t), cx)
}

fn pseg(ui: &Ui, id: &'static str, key: &'static str, cx: &mut Context<Ui>) -> Div {
    let Some(ps) = pspec(id, key) else { return div() };
    let cur = ui.m.val(id, key).clone();
    let items = ps
        .choices
        .unwrap_or(&[])
        .iter()
        .map(|ch| {
            let v = ch.v;
            seg_item(ch.label, v.matches(&cur), act(move |ui, _, cx| {
                ui.set_param(id, key, v.json());
                cx.notify();
            }))
        })
        .collect();
    div().flex().flex_col().gap(px(6.0)).child(klabel(ps.label)).child(seg(&format!("s:{id}:{key}"), items, true, false, cx))
}

fn klabel(t: &str) -> Div {
    div().text_size(px(11.0)).text_color(c(T2)).child(t.to_string())
}

fn kgrid(cols: u16) -> Div {
    div().grid().grid_cols(cols).gap_y(px(14.0)).gap_x(px(6.0)).justify_center()
}

fn pnum(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .justify_between()
        .items_center()
        .text_size(px(12.0))
        .child(div().text_color(c(T2)).child(label.into()))
        .child(div().font_family(MONO_FONT).text_color(c(T0)).child(value.into()))
}

fn band_tabs(key: &str, n: usize, sel: usize, name: impl Fn(usize) -> String, col: Option<&'static [u32]>, on: impl Fn(usize) -> bool, pick: impl Fn(&mut Ui, usize) + 'static, cx: &mut Context<Ui>) -> Div {
    let pick = std::rc::Rc::new(pick);
    let items = (0..n)
        .map(|i| {
            let p = pick.clone();
            let mut it = seg_item(name(i), i == sel, act(move |ui, _, cx| {
                p(ui, i);
                cx.notify();
            }));
            it.dim = !on(i);
            it.dot = col.map(|c| c[i % c.len()]);
            it
        })
        .collect();
    seg(key, items, true, false, cx)
}

fn bb(key: impl Into<SharedString>, on: bool, col: u32, text: String, cx: &mut Context<Ui>, f: impl Fn(&mut Ui, &mut gpui::Window, &mut Context<Ui>) + 'static) -> Stateful<Div> {
    div()
        .id(id(key))
        .flex()
        .flex_1()
        .items_center()
        .gap(px(7.0))
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(c(if on { col } else { LN2 }))
        .bg(if on { ca(col, 0.12) } else { c(BG1) })
        .text_size(px(12.0))
        .text_color(c(if on { T0 } else { T2 }))
        .cursor_pointer()
        .hover(|s| s.border_color(c(LN3)))
        .child(div().size(px(8.0)).rounded_full().bg(c(if on { col } else { T3 })))
        .child(text)
        .on_click(cx.listener(move |ui, _, w, cx| {
            f(ui, w, cx);
            cx.notify();
        }))
}

fn band_btns(ui: &Ui, id: &'static str, i: usize, col: u32, cx: &mut Context<Ui>) -> Div {
    let on = ui.m.bon(id, i);
    let solo = ui.solo == Some((id, i));
    div()
        .flex()
        .gap(px(6.0))
        .child(with_tip(
            bb(format!("bbon:{id}"), on, col, if on { "Полоса включена".into() } else { "Полоса выключена".into() }, cx, move |ui, _, _| viz::toggle_band(ui, id, i)),
            "Двойной клик по точке на графике делает то же самое",
        ))
        .child(with_tip(
            bb(format!("bbsolo:{id}"), solo, col, "Соло".into(), cx, move |ui, _, _| {
                let cur = ui.solo == Some((id, i));
                ui.set_solo(id, if cur { None } else { Some(i) });
            }),
            "Слышно только эту полосу. Alt + зажать точку на графике — соло, пока держишь",
        ))
}

// ---------- reset ----------

fn reset_module(ui: &mut Ui, id: &'static str) {
    let Some(def) = tables().defaults.get(id).cloned() else { return };
    ui.unsolo(id);
    let mut cj = match serde_json::to_value(ui.core.chain()) {
        Ok(v) => v,
        Err(e) => return ui.toast(e.to_string()),
    };
    if let Some(o) = cj.as_object_mut() {
        let mut d = def;
        if let Some(m) = d.as_object_mut() {
            m.insert("enabled".into(), json!(true));
        }
        o.insert(id.into(), d);
    }
    match serde_json::from_value::<ChainState>(cj) {
        Ok(ch) => {
            ui.edit(Some(id), move |c| {
                *c = ch;
                Ok(())
            });
            match id {
                "eq" => ui.viz.eq_sel = 2,
                "mb" => ui.viz.mb_sel = 0,
                "res" => ui.viz.res_sel = 0,
                "deq" => ui.viz.deq_sel = 0,
                _ => {}
            }
            ui.toast(format!("{}: заводские настройки", spec(id).name));
        }
        Err(e) => ui.toast(e.to_string()),
    }
}

// ---------- the editor ----------

pub fn render(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    let id = ui.sel;
    let sp = spec(id);
    let on = ui.m.on(id);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(12.0))
        .child(header(ui, id, sp, on, cx))
        .child(div().text_size(px(12.5)).line_height(px(19.0)).text_color(c(T1)).child(sp.desc))
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(px(16.0))
                .child(graph(ui, id, cx))
                .child(
                    div()
                        .id("edP")
                        .w(px(300.0))
                        .flex_none()
                        .overflow_y_scroll()
                        .bg(c(BG1))
                        .border_1()
                        .border_color(c(LN))
                        .rounded(px(12.0))
                        .p(px(14.0))
                        .child(params(ui, id, cx)),
                ),
        )
}

fn header(ui: &mut Ui, id: &'static str, sp: &'static ModSpec, on: bool, cx: &mut Context<Ui>) -> Div {
    let lat = mod_latency(&ui.m, id);
    let mut left = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .min_w_0()
        .child(div().size(px(10.0)).rounded_full().bg(c(if on { sp.color } else { T3 })))
        .child(div().text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(sp.name))
        .child(
            div()
                .text_size(px(11.0))
                .font_family(MONO_FONT)
                .text_color(c(T2))
                .px(px(7.0))
                .py(px(2.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(c(LN2))
                .child(format!("{} мс задержки", trim_num(lat, 1))),
        );
    if let Some((sid, i)) = ui.solo.filter(|(s, _)| *s == id) {
        let col = if sid == "eq" { EQC[i % 4] } else { MBC[i % 6] };
        let nm = if sid == "eq" { EQ_NAMES[i % 4].to_string() } else { mb_name(i, ui.m.mb_count()) };
        left = left.child(with_tip(
            div()
                .id("edSolo")
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(0))
                .bg(c(col))
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(10.0))
                .cursor_pointer()
                .child(format!("СОЛО · {nm}  ✕"))
                .on_click(cx.listener(|ui, _, _, cx| {
                    ui.clear_solo();
                    cx.notify();
                })),
            "Выключить соло",
        ));
    }
    let mut right = div().flex().items_center().gap(px(8.0)).flex_none();
    if id == "eq" || id == "deess" {
        let post = ui.m.post_tone();
        right = right.child(with_tip(
            div().id("edOrd").child(seg(
                "edOrd",
                vec![
                    seg_item("до сжатия", !post, act(|ui, _, cx| {
                        ui.set_post_tone(false);
                        cx.notify();
                    })),
                    seg_item("после сжатия", post, act(|ui, _, cx| {
                        ui.set_post_tone(true);
                        cx.notify();
                    })),
                ],
                false,
                false,
                cx,
            )),
            "После компрессии — как в эфирной стойке: подъём низа и воздух не выравниваются мультибендом, де-эссер ловит то, что добавили EQ и сжатие. Меняет место эквалайзера и де-эссера вместе",
        ));
    }
    right = right.child(btn("edReset", Kind::Small, cx, move |ui, _, cx| {
        reset_module(ui, id);
        cx.notify();
    }).child("Сбросить"));
    if ui.in_rack(id) {
        right = right.child(with_tip(
            btn("edRm", Kind::Small, cx, move |ui, _, cx| {
                ui.remove_module(id);
                cx.notify();
            })
            .child("Убрать"),
            "Выключить и убрать из списка слева",
        ));
    }
    right = right.child(with_tip(
        switch("edOn", on, false, cx, move |ui, _, cx| {
            let on = ui.m.on(id);
            ui.set_on(id, !on);
            cx.notify();
        }),
        "Включить / в обход",
    ));
    div().flex().items_center().justify_between().gap(px(12.0)).child(left).child(right)
}

fn graph(ui: &mut Ui, id: &'static str, cx: &mut Context<Ui>) -> Div {
    let m = ui.m.clone();
    let live = ui.live.clone();
    let vs = ui.viz;
    let solo = ui.solo;
    let bypass = ui.bypass;
    let geo = ui.viz_geo.clone();
    let cv = canvas(
        |_, _, _| {},
        move |b, _, win, app| {
            let l = live.borrow();
            let sr = if l.sr > 1000.0 { l.sr } else { 48000.0 };
            let vctx = viz::Ctx { m: &m, l: &l, v: vs, solo, live: !bypass && l.seq > 0, sr, geo: &geo };
            let mut p = Painter::new(b, win, app);
            p.clipped(|p| viz::draw(id, p, &vctx));
        },
    )
    .size_full();
    let gkey: SharedString = "viz".into();
    let (k1, k2, k3) = (gkey.clone(), gkey.clone(), gkey.clone());
    let mut area = div()
        .id("edCv")
        .relative()
        .flex_1()
        .min_h(px(240.0))
        .cursor(ui.viz.cursor)
        .child(cv)
        .child(geo_probe(&ui.geo, gkey))
        .on_mouse_down(MouseButton::Left, cx.listener(move |ui, e: &MouseDownEvent, _, cx| {
            let Some(b) = ui.geo.borrow().get(&k1).copied() else { return };
            let (ox, oy) = origin_of(b);
            let (w, h) = (px_of(b.size.width), px_of(b.size.height));
            let (x, y) = pt_of(e.position);
            viz::down(ui, id, ox, oy, x - ox, y - oy, w, h, e.modifiers.alt, e.click_count);
            cx.notify();
        }))
        .on_mouse_move(cx.listener(move |ui, e: &MouseMoveEvent, _, cx| {
            if ui.drag.is_some() {
                return;
            }
            let Some(b) = ui.geo.borrow().get(&k2).copied() else { return };
            let (ox, oy) = origin_of(b);
            let (x, y) = pt_of(e.position);
            viz::hover(ui, id, x - ox, y - oy, px_of(b.size.width), px_of(b.size.height));
            cx.notify();
        }))
        .on_hover(cx.listener(|ui, h: &bool, _, cx| {
            if !*h && ui.drag.is_none() {
                viz::leave(ui);
                cx.notify();
            }
        }))
        .on_scroll(cx.listener(move |ui, e: &ScrollEvent, _, cx| {
            let dy = px_of(e.delta.pixel_delta(px(20.0)).y);
            if dy == 0.0 {
                return;
            }
            let Some(b) = ui.geo.borrow().get(&k3).copied() else { return };
            let (ox, _) = origin_of(b);
            viz::wheel(ui, id, pt_of(e.position).0 - ox, px_of(b.size.width), dy > 0.0);
            cx.notify();
        }));
    if id == "refeq" {
        area = area.on_drop(cx.listener(|ui, paths: &ExternalPaths, _, cx| {
            if let Some(p) = paths.paths().first() {
                let core = ui.core.clone();
                ui.refm.load(&core, p.clone());
                cx.notify();
            }
        }));
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(8.0))
        .bg(c(BG1))
        .border_1()
        .border_color(c(LN))
        .rounded(px(12.0))
        .p(px(12.0))
        .child(area)
        .child(div().text_size(px(11.5)).line_height(px(17.0)).text_color(c(T2)).child(viz::hint(id)))
}

fn tip_p(t: &'static str) -> Div {
    note(t, true)
}

fn presets_block(ui: &mut Ui, id: &'static str, cx: &mut Context<Ui>) -> Div {
    let sp = spec(id);
    let on = ui.m.on(id);
    let list = ui.mpl.get(id).cloned().unwrap_or_default();
    let active = ui.mp_active.get(id).cloned();
    let mut chips = div().flex().flex_wrap().gap(px(6.0));
    for (i, p) in list.iter().enumerate() {
        let name = p.name.clone();
        let builtin = p.builtin;
        let lit = on && (active.as_deref() == Some(name.as_str()) || (active.is_none() && builtin && mp_match(&ui.m, id, &name)));
        let n2 = name.clone();
        chips = chips.child(with_tip(
            div()
                .id(gpui::ElementId::NamedInteger(format!("mpc:{id}").into(), i as u64))
                .h(px(26.0))
                .px(px(11.0))
                .flex()
                .items_center()
                .rounded(px(13.0))
                .border_1()
                .border_color(c(if lit { sp.color } else { LN2 }))
                .bg(if lit { ca(sp.color, 0.14) } else { c(BG) })
                .text_size(px(12.0))
                .text_color(c(if lit { T0 } else { T1 }))
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.border_color(c(LN3)).text_color(c(T0)))
                .child(name.clone())
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.load_module_preset(id, &n2, builtin);
                    cx.notify();
                })),
            p.description.clone(),
        ));
    }
    let editing = ui.name_edit.as_ref().filter(|n| n.key == id);
    if let Some(ne) = editing {
        chips = chips.child(name_field(ne, sp.color, true, cx));
    } else {
        let base = Ui::free_name(&list, "Мой");
        chips = chips.child(with_tip(
            div()
                .id(SharedString::from(format!("mpadd:{id}")))
                .h(px(26.0))
                .px(px(11.0))
                .flex()
                .items_center()
                .rounded(px(13.0))
                .border_1()
                .border_dashed()
                .border_color(c(LN3))
                .text_size(px(12.0))
                .text_color(c(T2))
                .cursor_pointer()
                .hover(|s| s.text_color(c(T0)))
                .child("+ Сохранить")
                .on_click(cx.listener(move |ui, _, w, cx| {
                    let key = spec(id).id;
                    ui.start_name(key, base.clone(), w, cx);
                    cx.notify();
                })),
            "Запомнить текущие ручки как пресет",
        ));
    }
    div().flex().flex_col().gap(px(8.0)).child(klabel("Готовые настройки модуля")).child(chips)
}

fn params(ui: &mut Ui, id: &'static str, cx: &mut Context<Ui>) -> Div {
    let sp = spec(id);
    let col = sp.color;
    let mut box_ = div().flex().flex_col().gap(px(14.0)).child(presets_block(ui, id, cx));
    match id {
        "eq" => {
            let sel = ui.viz.eq_sel.min(3);
            let m = ui.m.clone();
            box_ = box_
                .child(band_tabs("eqTabs", 4, sel, |i| EQ_NAMES[i].to_string(), None, |i| m.bon("eq", i), |ui, i| ui.viz.eq_sel = i, cx))
                .child(band_btns(ui, "eq", sel, EQC[sel], cx))
                .child(kgrid(3).child(bknob(ui, "eq", sel, "f", EQC[sel], 64.0, cx)).child(bknob(ui, "eq", sel, "g", EQC[sel], 64.0, cx)).child(bknob(ui, "eq", sel, "q", EQC[sel], 64.0, cx)))
                .child(tip_p("На графике: тяни точку — частота и усиление, колесо мыши — ширина. Над точкой — кнопки ⏻ и соло. Двойной клик по точке — выключить полосу, Alt + зажать точку — слушать только её."));
        }
        "mb" => {
            let n = ui.m.mb_count();
            let sel = ui.viz.mb_sel.min(n - 1);
            let m = ui.m.clone();
            let (lo, hi) = m.mb_edges(sel);
            let count_items = [4usize, 5, 6]
                .into_iter()
                .map(|k| {
                    seg_item(k.to_string(), n == k, act(move |ui, _, cx| {
                        if ui.viz.mb_sel >= k {
                            ui.viz.mb_sel = 0;
                        }
                        if ui.solo.is_some_and(|(s, b)| s == "mb" && b >= k) {
                            ui.clear_solo();
                        }
                        ui.set_param("mb", "count", json!(k));
                        cx.notify();
                    }))
                })
                .collect();
            let mut g = kgrid(3);
            for k in ["mix", "out", "link", "up", "upthr", "upgate"] {
                g = g.child(pknob(ui, "mb", k, col, 56.0, cx));
            }
            let mut gb = kgrid(3);
            for k in ["thr", "ratio", "att", "rel", "makeup"] {
                gb = gb.child(bknob(ui, "mb", sel, k, MBC[sel], 56.0, cx));
            }
            box_ = box_
                .child(div().flex().flex_col().gap(px(6.0)).child(klabel("Полос")).child(seg("mbCount", count_items, true, false, cx)))
                .child(with_tip(div().id("mbDet").child(pseg(ui, "mb", "det", cx)), "По пикам — жмёт на каждый всплеск. По среднему (RMS) — следит за общей громкостью полосы, как эфирные мультибенды; короткие пики оставляет лимитеру."))
                .child(g)
                .child(band_tabs("mbTabs", n, sel, |i| (i + 1).to_string(), Some(&MBC), |i| m.bon("mb", i), |ui, i| ui.viz.mb_sel = i, cx))
                .child(pnum(mb_name(sel, n), format!("{} – {}", fmt_hz(lo), fmt_hz(hi))))
                .child(band_btns(ui, "mb", sel, MBC[sel], cx))
                .child(gb)
                .child(tip_p("На графике: тяни вертикальные линии — границы полос, тяни полосу вверх-вниз — порог, колесо мыши — степень. Двойной клик — выключить полосу, Alt + зажать — слушать только её."));
        }
        "mic" => {
            let cur = ui.m.s("mic", "model").to_string();
            let open = ui.open_dd.as_deref() == Some("micModel");
            let items = mic_models()
                .iter()
                .map(|mm| {
                    let mid = mm.id;
                    dd_item(mm.name, mid == cur, act(move |ui, _, cx| {
                        ui.set_param("mic", "model", json!(mid));
                        cx.notify();
                    }))
                })
                .collect();
            let room = mic_room(ui.m.s("mic", "room"));
            box_ = box_
                .child(div().flex().flex_col().gap(px(6.0)).child(klabel("Микрофон")).child(dropdown("micModel", mic_model(&cur).name, open, false, items, cx)))
                .child(pseg(ui, "mic", "room", cx))
                .child(pnum("Комната", room.name))
                .child(kgrid(3).child(pknob(ui, "mic", "strength", col, 64.0, cx)).child(pknob(ui, "mic", "proximity", col, 64.0, cx)))
                .child(tip_p("Кривые примерные: это типичный характер модели, а не замер именно твоего микрофона. «Близость» убирает лишний низ, когда говоришь вплотную. Если стало хуже — убавь «Силу»."));
        }
        "deq" => {
            let nb = ui.m.bands("deq").len().max(1);
            let sel = ui.viz.deq_sel.min(nb - 1);
            let m = ui.m.clone();
            let on = m.bon("deq", sel);
            let rng = m.bv("deq", sel, "range");
            let txt = format!("Полоса {}{}", sel + 1, if !on { " выключена" } else if rng < 0.0 { " срезает, когда выпирает" } else { " подтягивает, когда проседает" });
            let mut g = kgrid(3);
            for k in ["f", "q", "thr", "range", "att", "rel"] {
                g = g.child(bknob(ui, "deq", sel, k, DEQC[sel % 4], 56.0, cx));
            }
            box_ = box_
                .child(band_tabs("deqTabs", nb, sel, |i| (i + 1).to_string(), Some(&DEQC), |i| m.bon("deq", i), |ui, i| ui.viz.deq_sel = i, cx))
                .child(with_tip(bb("deqOn", on, DEQC[sel % 4], txt, cx, move |ui, _, _| viz::toggle_band(ui, "deq", sel)), "Двойной клик по точке на графике делает то же самое"))
                .child(g)
                .child(tip_p("Глубина ниже нуля — полоса срезает, когда частота громче порога. Выше нуля — подтягивает, когда она тише порога. Атака и релиз — как быстро полоса реагирует. В остальное время звук не тронут."));
        }
        "refeq" => {
            box_ = box_
                .child(ref_panel(ui, cx))
                .child(kgrid(3).child(pknob(ui, "refeq", "amt", col, 64.0, cx)))
                .child(tip_p("Кривая сравнивает весь тембр, поэтому разница самих голосов (низкий и высокий, мужской и женский) тоже попадает в неё. Если стало непохоже на тебя — убавь «Силу подстройки». Поправка ограничена ±9 дБ."));
        }
        "res" => {
            let nb = ui.m.bands("res").len().max(1);
            let sel = ui.viz.res_sel.min(nb - 1);
            let m = ui.m.clone();
            let on = m.bon("res", sel);
            let txt = if on { format!("Полоса {} следит за резонансом", sel + 1) } else { format!("Полоса {} выключена", sel + 1) };
            let mut g = kgrid(3);
            for k in ["depth", "sens", "speed"] {
                g = g.child(pknob(ui, "res", k, col, 56.0, cx));
            }
            box_ = box_
                .child(with_tip(div().id("resAuto").child(pseg(ui, "res", "auto", cx)), "Сам ищет, где звенит, и ведёт полосы туда. Номера полос ниже тогда только стартовые точки"))
                .child(g)
                .child(band_tabs("resTabs", nb, sel, |i| (i + 1).to_string(), Some(&MBC), |i| m.bon("res", i), |ui, i| ui.viz.res_sel = i, cx))
                .child(with_tip(bb("resOn", on, MBC[sel % 6], txt, cx, move |ui, _, _| viz::toggle_band(ui, "res", sel)), "Двойной клик по точке на графике делает то же самое"))
                .child(kgrid(3).child(bknob(ui, "res", sel, "f", MBC[sel % 6], 56.0, cx)).child(bknob(ui, "res", sel, "q", MBC[sel % 6], 56.0, cx)))
                .child(tip_p("Полоса режет только когда её частота громче соседних. Узкая (большой Q) — точечный «звон», широкая — гул и «коробка»."))
                .child(with_tip(
                    btn("toWf", Kind::Small, cx, |ui, _, cx| {
                        ui.detail = false;
                        ui.spec_wf = true;
                        cx.notify();
                    })
                    .child("Найти звон на спектрограмме →"),
                    "Спектрограмма сама отмечает частоты, которые звенят постоянно. Клик по метке — отдать её сюда",
                ));
        }
        _ => {
            let mut g = kgrid(3);
            let mut segs = Vec::new();
            for ps in sp.params {
                if ps.choices.is_some() {
                    segs.push(ps.key);
                } else {
                    g = g.child(pknob(ui, id, ps.key, col, 64.0, cx));
                }
            }
            box_ = box_.child(g);
            for k in segs {
                box_ = box_.child(pseg(ui, id, k, cx));
            }
            let t = match id {
                "nr" => Some("«Задержка»: 0 мс — для пения и мониторинга в наушниках; 5 мс — то же, но начало слов не срезается; 11 мс — убирает шум и между гармониками голоса, низ баритона не трогает; 21 мс — самый чистый из обычных, для записи и подкастов; «ИИ 55 мс» — нейросеть DeepFilterNet3 сама чистит голос: убирает клавиатуру, щелчки, гул и эхо комнаты, «Сила» ограничивает, насколько глубоко (100 % — без ограничения). Слышать себя с ней в наушниках неудобно, проверяй по записи или в Discord. Работает только при 48 кГц, иначе включается режим 21 мс. «ИИ-подавление» — подсказка от маленькой нейросети для обычных режимов, в режиме ИИ не нужна."),
                "clar" => Some("Модуль ловит начало каждой согласной в полосе около «Частоты» и на миг поднимает её. Гласные и тянущиеся «с» не трогает, поэтому голос не становится резким. Ниже частота — разборчивее «т», «к», «п», выше — чётче «с», «ц»."),
                "chest" => Some("«Плотность» — сколько обертонов низких нот добавить. «Частота» — до какой ноты они добавляются: низкому голосу 90–120 Гц, высокому 150–200 Гц. «Подтянуть низ» убирает настоящий бас под этой частотой до −6 дБ — глубина остаётся, гул уходит."),
                "msat" => Some("Голос делится на три полосы, и каждую насыщаешь отдельно: низ — тепло, середина — плотность и «вперёд», верх — блеск согласных. Громкость при этом сохраняется."),
                "ny" => Some("«Сила сжатия» — как сильно давят копию, «Подмес» — сколько её слышно под голосом, «Улыбка» — подъём низа (120 Гц) и верха (6 кГц) у копии до +6 дБ, «Скорость» — как быстро копия реагирует на слова."),
                _ => None,
            };
            if let Some(t) = t {
                box_ = box_.child(tip_p(t));
            }
        }
    }
    box_
}

fn ref_panel(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let (st, st_col) = ui.refm.status(&ui.m);
    let busy = ui.refm.busy.is_some();
    let rec = ui.refm.rec;
    let name = ui.m.s("refeq", "name").to_string();
    let drop = div()
        .id("refDrop")
        .flex()
        .items_center()
        .justify_center()
        .text_center()
        .min_h(px(64.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_dashed()
        .border_color(c(LN3))
        .text_size(px(12.0))
        .text_color(c(T1))
        .child("Перетащи WAV сюда или нажми, чтобы выбрать файл")
        .when(busy || rec, |d| d.opacity(0.4))
        .when(!busy && !rec, |d| {
            d.cursor_pointer()
                .hover(|s| s.border_color(c(T2)).text_color(c(T0)))
                .on_click(cx.listener(|_, _, _, cx| {
                    let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Образец голоса (WAV)".into()) });
                    cx.spawn(async move |this, cx| {
                        if let Ok(Ok(Some(paths))) = rx.await
                            && let Some(p) = paths.into_iter().next()
                        {
                            let _ = this.update(cx, |ui, cx| {
                                let core = ui.core.clone();
                                ui.refm.load(&core, p);
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }))
                .on_drop(cx.listener(|ui, paths: &ExternalPaths, _, cx| {
                    if let Some(p) = paths.paths().first() {
                        let core = ui.core.clone();
                        ui.refm.load(&core, p.clone());
                        cx.notify();
                    }
                }))
        });
    let mut row = div().flex().flex_wrap().gap(px(6.0));
    if rec {
        let ok = ui.refm.speech >= 10.0;
        row = row
            .child(if ok {
                btn("refDone", Kind::SmallPrimary, cx, |ui, _, cx| {
                    let core = ui.core.clone();
                    ui.refm.rec_done(&core);
                    cx.notify();
                })
                .child("Готово")
            } else {
                btn_off("refDone", Kind::SmallPrimary).child("Готово")
            })
            .child(btn("refCancel", Kind::Small, cx, |ui, _, cx| {
                let core = ui.core.clone();
                ui.refm.stop_rec(&core);
                cx.notify();
            }).child("Отмена"));
    } else {
        let label = if ui.refm.own { "Перезаписать мой голос" } else { "Записать мой голос" };
        let primary = ui.refm.reff && !ui.refm.own;
        row = row.child(if busy {
            btn_off("refRec", Kind::Small).child(label)
        } else {
            btn("refRec", if primary { Kind::SmallPrimary } else { Kind::Small }, cx, |ui, _, cx| {
                let core = ui.core.clone();
                ui.refm.rec_start(&core);
                cx.notify();
            })
            .child(label)
        });
        if ui.m.ref_has_curve() {
            row = row.child(if busy {
                btn_off("refClear", Kind::Small).child("Убрать кривую")
            } else {
                btn("refClear", Kind::Small, cx, |ui, _, cx| {
                    let zeros: Vec<f64> = ui.m.gains().iter().map(|_| 0.0).collect();
                    ui.edit(Some("refeq"), move |c| {
                        c.set_param("refeq", "gains", &json!(zeros))?;
                        c.set_param("refeq", "name", &Value::String(String::new()))
                    });
                    cx.notify();
                })
                .child("Убрать кривую")
            });
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(klabel("Образец"))
        .child(div().text_size(px(13.0)).text_color(c(T0)).truncate().child(if name.is_empty() { "не загружен".to_string() } else { name }))
        .child(drop)
        .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(c(st_col)).child(st))
        .child(row)
}

/// Fraction of the activity bar a module shows on its rack tile and macro card.
pub fn activity(ui: &Ui, id: &str) -> f64 {
    let l = ui.live.borrow();
    let m = &ui.m;
    if !m.on(id) || ui.bypass || l.seq == 0 {
        return 0.0;
    }
    let full = match id {
        "breath" => 20.0,
        "lev" | "res" => 12.0,
        "ny" => 18.0,
        "deq" => 9.0,
        _ => 24.0,
    };
    let a = l.gs(id).abs() / full;
    let a = match id {
        "eq" => (0..4).map(|i| if m.bon("eq", i) { m.bv("eq", i, "g").abs() } else { 0.0 }).fold(0.0, f64::max) / 12.0,
        "hpf" => 0.25,
        "sat" => m.v("sat", "drive") / 100.0,
        "exc" => m.v("exc", "mix") / 100.0 * (0.4 + 0.6 * m.v("exc", "drive") / 100.0),
        "mic" => if m.mic_active() { 0.15 + 0.35 * m.v("mic", "strength") / 100.0 } else { 0.0 },
        "ny" => a * m.v("ny", "blend") / 100.0 * 2.0,
        "clar" | "chest" => m.v(id, "amt") / 100.0 * 0.6,
        "msat" => (m.v("msat", "dlo") + m.v("msat", "dmid") + m.v("msat", "dhi")) / 300.0 * m.v("msat", "mix") / 100.0,
        "refeq" => m.gains().iter().fold(0.0f64, |a, g| a.max(g.abs())) * m.v("refeq", "amt") / 100.0 / 9.0,
        _ => a,
    };
    fin(a, 0.0).clamp(0.0, 1.0)
}
