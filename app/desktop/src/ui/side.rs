//! The left column: the microphone, the chain of modules, the headphones and the cable.

use gpui::{div, prelude::*, px, Context, Div, FontWeight, SharedString};

use super::editor::activity;
use super::model::*;
use super::theme::*;
use super::widgets::*;
use super::{Modal, SetTab, Ui};
use crate::core::Control;

fn dev_card(ic: Icon, title: &str, name: Option<String>, extra: Option<gpui::AnyElement>) -> Div {
    let mut h = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(icon(ic, 15.0, T1))
        .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(c(T0)).flex_1().min_w_0().truncate().child(title.to_string()));
    if let Some(n) = name {
        h = h.child(div().text_size(px(11.5)).text_color(c(T2)).max_w(px(120.0)).truncate().child(n));
    }
    if let Some(e) = extra {
        h = h.child(e);
    }
    div().flex().flex_col().gap(px(8.0)).p(px(10.0)).px(px(12.0)).bg(c(BG1)).border_1().border_color(c(LN)).rounded(px(10.0)).child(h)
}

fn row(ui: &Ui, key: &str, label: &str, t: Target, cx: &mut Context<Ui>) -> Div {
    let info = ui.tinfo(t);
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(div().w(px(70.0)).flex_none().text_size(px(12.0)).text_color(c(T2)).child(label.to_string()))
        .child(slider(SharedString::from(key.to_string()), t, info, ui, cx))
        .child(div().w(px(60.0)).flex_none().text_size(px(11.5)).font_family(MONO_FONT).text_color(c(T1)).text_right().child(format!("{} дБ", minus(format!("{:.1}", info.v)))))
}

fn device_name(list: &[voicechain_engine::DeviceInfo], id: Option<&String>) -> Option<String> {
    match id {
        Some(id) => list.iter().find(|d| &d.id == id).map(|d| d.name.clone()),
        None => list.iter().find(|d| d.is_default).map(|d| format!("{} (по умолчанию)", d.name)),
    }
}

pub fn render(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .w(px(300.0))
        .flex_none()
        .border_r_1()
        .border_color(c(LN))
        .overflow_hidden()
        .child(input(ui, cx))
        .child(rack(ui, cx))
        .child(outputs(ui, cx))
}

fn input(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let name = if ui.is_asio() { ui.st.asio_driver.clone() } else { device_name(&ui.devs.inputs, ui.st.input_id.as_ref()) };
    let clip = ui.live.borrow().clip_t > 0.0;
    let clip_el = with_tip(
        div()
            .id("clip")
            .text_size(px(9.5))
            .font_weight(FontWeight::SEMIBOLD)
            .font_family(MONO_FONT)
            .px(px(5.0))
            .py(px(1.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(c(if clip { ERR } else { LN2 }))
            .bg(c(if clip { ERR } else { BG1 }))
            .text_color(c(if clip { 0xffffff } else { T3 }))
            .child("CLIP"),
        "Перегруз на входе — убавь усиление",
    );
    let (n, pk) = ui.mtr[0];
    div().p(px(10.0)).px(px(12.0)).border_b_1().border_color(c(LN)).child(
        dev_card(Icon::Mic, "Микрофон", name, Some(clip_el.into_any_element()))
            .child(row(ui, "inGain", "Усиление", Target::InGain, cx))
            .child(meter(n, pk, 6.0)),
    )
}

fn rack(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    let total = MODS.len();
    let rows = chain_rows(&ui.m);
    let shown: Vec<&'static str> = rows.iter().flat_map(|r| r.ids.iter().copied()).filter(|id| ui.in_rack(id)).collect();
    let off = shown.iter().filter(|id| !ui.m.on(id)).count();
    let any_on = MODS.iter().any(|m| ui.m.on(m.id));
    let back = !any_on && ui.all_off.iter().any(|id| MODS.iter().any(|m| m.id == id));
    let all_tip = if back {
        format!("Включить снова: {}", ui.all_off.iter().filter_map(|id| MODS.iter().find(|m| m.id == id)).map(|m| m.name).collect::<Vec<_>>().join(", "))
    } else if any_on {
        "Выключить все модули. Повторное нажатие включит обратно те, что работали".to_string()
    } else {
        "Все модули выключены".to_string()
    };
    let all_btn = div()
        .id("rkAll")
        .ml_auto()
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(7.0))
        .rounded(px(5.0))
        .text_size(px(11.5))
        .text_color(c(if back { OK } else { T2 }))
        .whitespace_nowrap()
        .child(icon(Icon::Power, 11.0, if back { OK } else { T2 }))
        .child(if back { format!("Вернуть {}", ui.all_off.len()) } else { "Выкл. все".to_string() });
    let all_btn = if any_on || back {
        all_btn.cursor_pointer().hover(|s| s.bg(c(BG3)).text_color(c(T0))).on_click(cx.listener(|ui, _, _, cx| {
            ui.all_toggle();
            cx.notify();
        }))
    } else {
        all_btn.opacity(0.4)
    };
    let head = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(6.0))
        .child(h6("Цепочка"))
        .child(div().text_size(px(11.5)).text_color(c(T3)).child(format!("{} из {}{}", shown.len(), total, if off > 0 { format!(" · {off} в обходе") } else { String::new() })))
        .child(with_tip(all_btn, all_tip));
    let mut list = div().id("chain").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(1.0));
    for r in rows {
        let label = r.label;
        list = list.child(
            div()
                .flex()
                .items_center()
                .pt(px(8.0))
                .pb(px(2.0))
                .pl(px(6.0))
                .pr(px(2.0))
                .text_size(px(11.5))
                .text_color(c(T2))
                .child(label)
                .child(with_tip(
                    div()
                        .id(SharedString::from(format!("rkp:{label}")))
                        .ml_auto()
                        .size(px(22.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(c(BG3)))
                        .child(icon(Icon::Plus, 12.0, T2))
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            ui.modal = Some(Modal::Picker(Some(label)));
                            cx.notify();
                        })),
                    format!("Добавить в «{label}»"),
                )),
        );
        let ids: Vec<&'static str> = r.ids.into_iter().filter(|id| ui.in_rack(id)).collect();
        if ids.is_empty() {
            list = list.child(
                div()
                    .id(SharedString::from(format!("rke:{label}")))
                    .h(px(30.0))
                    .mx(px(2.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_dashed()
                    .border_color(c(LN2))
                    .rounded(px(8.0))
                    .text_size(px(12.0))
                    .text_color(c(T3))
                    .cursor_pointer()
                    .hover(|s| s.text_color(c(T0)).border_color(c(LN3)))
                    .child("пусто · добавить")
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        ui.modal = Some(Modal::Picker(Some(label)));
                        cx.notify();
                    })),
            );
        }
        for id in ids {
            list = list.child(tile(ui, id, cx));
        }
    }
    let add = div()
        .id("rkAdd")
        .mt(px(8.0))
        .mx(px(2.0))
        .h(px(32.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(c(LN2))
        .text_size(px(12.5))
        .text_color(c(T1))
        .cursor_pointer()
        .hover(|s| s.text_color(c(T0)).border_color(c(LN3)).bg(c(BG1)))
        .child(icon(Icon::Plus, 12.0, T1))
        .child("Добавить модуль")
        .on_click(cx.listener(|ui, _, _, cx| {
            ui.modal = Some(Modal::Picker(None));
            cx.notify();
        }));
    div().flex().flex_col().flex_1().min_h_0().py(px(10.0)).px(px(8.0)).child(head).child(list).child(add)
}

fn tile(ui: &mut Ui, id: &'static str, cx: &mut Context<Ui>) -> impl IntoElement {
    let sp = spec(id);
    let on = ui.m.on(id);
    let sel = ui.detail && ui.sel == id;
    let a = activity(ui, id) as f32;
    let val = if on { tile_val(&ui.m, id) } else { "в обходе".to_string() };
    let main = with_tip(
        div()
            .id(SharedString::from(format!("rk:{id}")))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(9.0))
            .min_h(px(34.0))
            .py(px(3.0))
            .pl(px(9.0))
            .cursor_pointer()
            .child(
                div()
                    .size(px(8.0))
                    .flex_none()
                    .rounded_full()
                    .bg(c(if on { sp.color } else { T3 }))
                    .when(on, |d| d.border_2().border_color(ca(sp.color, 0.25))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .truncate()
                            .text_color(c(if on { T0 } else { T2 }))
                            .when(sel, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(sp.name),
                    )
                    .child(
                        div()
                            .w_full()
                            .max_w(px(120.0))
                            .h(px(3.0))
                            .rounded(px(2.0))
                            .bg(c(BG3))
                            .overflow_hidden()
                            .when(!on, |d| d.invisible())
                            .child(div().h_full().w(gpui::relative(a)).bg(c(sp.color))),
                    ),
            )
            .child(div().max_w(px(96.0)).flex_none().truncate().text_size(px(11.5)).font_family(MONO_FONT).text_color(c(if on { T1 } else { T3 })).child(val))
            .on_click(cx.listener(move |ui, _, _, cx| {
                ui.select_module(id);
                cx.notify();
            })),
        sp.desc,
    );
    let pw = with_tip(
        div()
            .id(SharedString::from(format!("rkpw:{id}")))
            .size(px(26.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(5.0))
            .cursor_pointer()
            .hover(|s| s.bg(c(BG3)))
            .child(icon(Icon::Power, 12.0, if on { T1 } else { T3 }))
            .on_click(cx.listener(move |ui, _, _, cx| {
                let on = ui.m.on(id);
                ui.set_on(id, !on);
                cx.notify();
            })),
        format!("{}{}", if on { "В обход: " } else { "Вернуть в работу: " }, sp.name),
    );
    let x = with_tip(
        div()
            .id(SharedString::from(format!("rkx:{id}")))
            .size(px(26.0))
            .mr(px(2.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(5.0))
            .cursor_pointer()
            .hover(|s| s.bg(c(BG3)))
            .child(icon(Icon::X, 10.0, T3))
            .on_click(cx.listener(move |ui, _, _, cx| {
                ui.remove_module(id);
                cx.notify();
            })),
        format!("Убрать из цепочки: {}", sp.name),
    );
    div()
        .flex()
        .items_center()
        .rounded(px(8.0))
        .border_1()
        .border_color(if sel { ca(sp.color, 0.5) } else { gpui::transparent_black() })
        .when(sel, |d| d.bg(ca(sp.color, 0.07)))
        .hover(|s| s.bg(c(BG1)))
        .child(main)
        .child(pw)
        .child(x)
}

fn outputs(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    let hp_on = ui.st.monitor_enabled;
    let raw = ui.st.monitor_raw;
    let hp_name = device_name(&ui.devs.outputs, ui.st.monitor_id.as_ref());
    let (hn, hpk) = ui.mtr[1];
    let hp_sw = with_tip(
        switch("hpOn", hp_on, false, cx, |ui, _, cx| {
            let v = !ui.st.monitor_enabled;
            ui.set_ctl(Control::MonitorEnabled(v));
            cx.notify();
        }),
        "Слушать себя",
    );
    let src = with_tip(
        div().id("hpSrc").child(seg(
            "hpSrc",
            vec![
                seg_item("Обработанный", !raw, act(|ui, _, cx| {
                    ui.set_ctl(Control::MonitorRaw(false));
                    cx.notify();
                })),
                seg_item("Без обработки", raw, act(|ui, _, cx| {
                    ui.set_ctl(Control::MonitorRaw(true));
                    cx.notify();
                })),
            ],
            true,
            false,
            cx,
        )),
        "Что слышно в наушниках. В Discord всегда уходит обработанный голос",
    );
    let body = div().flex().flex_col().gap(px(8.0)).when(!hp_on, |d| d.opacity(0.35)).child(src).child(row(ui, "hpVol", "Громкость", Target::HpVol, cx)).child(meter(hn, hpk, 6.0));
    let hp = dev_card(Icon::Headphones, "Наушники", hp_name, Some(hp_sw.into_any_element())).child(body);

    let cb_on = ui.st.cable_enabled;
    let missing = ui.cable_missing();
    let (cn, cpk) = ui.mtr[2];
    let cb_sw = with_tip(
        switch("cbOn", cb_on, missing, cx, |ui, _, cx| {
            let v = !ui.st.cable_enabled;
            ui.set_ctl(Control::CableEnabled(v));
            cx.notify();
        }),
        "Отдавать звук в другие программы",
    );
    let mut cb = dev_card(Icon::Cable, "Виртуальный кабель", Some("Discord, OBS".into()), Some(cb_sw.into_any_element()));
    if missing {
        cb = cb
            .child(note("Без него Discord и OBS не получат обработанный голос.", true))
            .child(div().flex().child(btn("cbHow", Kind::Small, cx, |ui, _, cx| {
                ui.modal = Some(Modal::Settings(SetTab::Dev));
                cx.notify();
            }).child("Как подключить")));
    } else {
        cb = cb.child(div().flex().flex_col().gap(px(8.0)).when(!cb_on, |d| d.opacity(0.35)).child(row(ui, "cbVol", "Уровень", Target::CbVol, cx)).child(meter(cn, cpk, 6.0)));
    }
    div()
        .id("sideOut")
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .px(px(12.0))
        .border_t_1()
        .border_color(c(LN))
        .max_h(gpui::relative(0.48))
        .overflow_y_scroll()
        .child(hp)
        .child(cb)
}
