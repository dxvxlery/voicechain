//! First-run setup: microphone, headphones, the cable, a starting sound.

use gpui::{div, prelude::*, px, Context, Div, FontWeight, SharedString};

use super::theme::*;
use super::widgets::*;
use super::{settings, wizard, Target, Ui};
use crate::core::Control;

const STEPS: [&str; 4] = ["Микрофон", "Наушники", "Discord и OBS", "Звучание"];
const APPS: [(&str, &str); 4] = [
    ("Discord", "Настройки → Голос и видео → Устройство ввода"),
    ("OBS", "Источники → Захват входного аудио"),
    ("Zoom", "Настройки → Звук → Микрофон"),
    ("Telegram", "Настройки → Звук и камера → Микрофон"),
];

fn close(ui: &mut Ui, done: bool) {
    ui.modal = None;
    ui.core.finish_setup();
    ui.st.setup_done = true;
    if !done {
        ui.toast("Пройти настройку заново: Настройки → Запуск и клавиши");
    }
}

fn q(t: &str, sub: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(t.to_string()))
        .child(div().text_size(px(12.5)).line_height(px(18.0)).text_color(c(T2)).child(sub.to_string()))
}

fn line(sw: impl IntoElement, t: &str) -> Div {
    div().flex().items_center().gap(px(10.0)).text_size(px(13.0)).text_color(c(T1)).child(sw).child(t.to_string())
}

fn body(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let d = div().flex().flex_col().gap(px(14.0));
    let open = |ui: &Ui, k: &str| ui.open_dd.as_deref() == Some(k);
    match ui.fs_step {
        0 => {
            let (cur, items) = settings::input_items(ui);
            let (n, pk) = ui.mtr[3];
            let info = ui.tinfo(Target::InGain);
            d.child(q("Какой микрофон?", "Скажи что-нибудь — полоска должна двигаться. Если едва шевелится, прибавь усиление; если доходит до красного — убавь."))
                .child(dropdown("fsIn", cur, open(ui, "fsIn"), false, items, cx))
                .child(meter(n, pk, 8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().w(px(80.0)).text_size(px(12.0)).text_color(c(T2)).child("Усиление"))
                        .child(slider("fsGain", Target::InGain, info, ui, cx))
                        .child(div().w(px(60.0)).text_size(px(11.5)).font_family(MONO_FONT).text_color(c(T1)).text_right().child(super::model::fmt_db(info.v))),
                )
        }
        1 => {
            let (cur, items) = settings::output_items(ui);
            let (n, pk) = ui.mtr[4];
            let on = ui.st.monitor_enabled;
            d.child(q("Где слушать себя?", "Лучше в наушниках: из колонок микрофон услышит сам себя, и в Discord пойдёт эхо."))
                .child(dropdown("fsHp", cur, open(ui, "fsHp"), false, items, cx))
                .child(meter(n, pk, 8.0))
                .child(line(
                    switch("fsMon", on, false, cx, |ui, _, cx| {
                        let v = !ui.st.monitor_enabled;
                        ui.set_ctl(Control::MonitorEnabled(v));
                        cx.notify();
                    }),
                    "Слышать себя в наушниках",
                ))
        }
        2 => {
            let cb = ui.devs.cable.clone().or_else(|| ui.devs.outputs.iter().find(|d| Some(&d.id) == ui.st.cable_id.as_ref()).cloned());
            let d = d.child(q("Discord, OBS и другие программы", ""));
            match cb {
                Some(cb) => {
                    let mut apps = div().flex().flex_col().gap(px(6.0));
                    for (n, p) in APPS {
                        apps = apps.child(
                            div()
                                .flex()
                                .gap(px(10.0))
                                .text_size(px(12.5))
                                .child(div().w(px(70.0)).flex_none().font_weight(FontWeight::SEMIBOLD).text_color(c(T0)).child(n))
                                .child(rich(&[(p, false), ("→", false), ("CABLE Output", true)], 12.5, T1)),
                        );
                    }
                    d.child(rich(&[("Обработанный голос уходит в виртуальный кабель. В нужной программе выбери его как микрофон —", false), ("CABLE Output.", true)], 12.5, T2))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .p(px(12.0))
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(ca(OK, 0.4))
                                .bg(ca(OK, 0.08))
                                .child(div().size(px(8.0)).rounded_full().bg(c(OK)))
                                .child(rich(&[("Кабель найден:", true), (&cb.name, false)], 12.5, T1)),
                        )
                        .child(apps)
                }
                None => d
                    .child(note("Чтобы Discord и OBS слышали обработанный голос, нужен бесплатный виртуальный кабель. Без него голос будет только в наушниках.", false))
                    .child(settings::cable_steps())
                    .child(div().flex().child(btn("fsRecheck", Kind::Small, cx, |ui, _, cx| {
                        settings::recheck(ui);
                        cx.notify();
                    }).child("Проверить снова")))
                    .child(note("Можно пропустить и поставить позже: Настройки → Устройства.", true)),
            }
        }
        _ => {
            let mut g = div().grid().grid_cols(2).gap(px(8.0));
            let presets: Vec<_> = ui.chain_presets.iter().filter(|p| p.builtin).cloned().collect();
            for (i, p) in presets.into_iter().enumerate() {
                let on = ui.preset.as_deref() == Some(p.name.as_str()) && !ui.dirty;
                let name = p.name.clone();
                g = g.child(
                    div()
                        .id(gpui::ElementId::NamedInteger(SharedString::from("fsP"), i as u64))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .border_1()
                        .border_color(c(if on { T0 } else { LN2 }))
                        .bg(c(if on { BG3 } else { BG }))
                        .cursor_pointer()
                        .hover(|s| s.border_color(c(LN3)))
                        .child(div().text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(c(T0)).child(p.name.clone()))
                        .child(div().text_size(px(12.0)).line_height(px(17.0)).text_color(c(T2)).child(p.description.clone()))
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            ui.load_chain_preset(&name);
                            cx.notify();
                        })),
                );
            }
            let auto = ui.st.autostart;
            d.child(q("С чего начать?", "Готовая настройка включается сразу — слушай в наушниках. Потом её можно подправить или подобрать под свой голос."))
                .child(g)
                .child(line(
                    switch("fsAuto", auto, false, cx, |ui, _, cx| {
                        let v = !ui.st.autostart;
                        settings::set_autostart(ui, v, Some(true));
                        cx.notify();
                    }),
                    "Запускать вместе с Windows и сразу прятаться в трей",
                ))
        }
    }
}

pub fn render(ui: &mut Ui, cx: &mut Context<Ui>) -> impl IntoElement {
    let s = ui.fs_step.min(STEPS.len() - 1);
    let head = Ui::dialog_head("Первая настройка", Some(format!("Шаг {} из {} · {}", s + 1, STEPS.len(), STEPS[s])), Some(Icon::Mic))
        .child(Ui::steps_bar(STEPS.len(), s))
        .child(div().w(px(8.0)))
        .child(close_x("fsX", "Пропустить настройку", cx, |ui, _, cx| {
            close(ui, false);
            cx.notify();
        }));
    let content = body(ui, cx);
    let mut foot = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.0))
        .px(px(16.0))
        .py(px(12.0))
        .border_t_1()
        .border_color(c(LN))
        .child(link("fsSkip", "Пропустить настройку", cx, |ui, _, cx| {
            close(ui, false);
            cx.notify();
        }))
        .child(div().flex_1());
    if s > 0 {
        foot = foot.child(btn("fsBack", Kind::Normal, cx, |ui, _, cx| {
            ui.fs_step = ui.fs_step.saturating_sub(1);
            ui.open_dd = None;
            cx.notify();
        }).child("Назад"));
    }
    if s < STEPS.len() - 1 {
        foot = foot.child(btn("fsNext", Kind::Primary, cx, |ui, _, cx| {
            ui.fs_step += 1;
            ui.open_dd = None;
            cx.notify();
        }).child("Дальше"));
    } else {
        foot = foot
            .child(btn("fsMatch", Kind::Normal, cx, |ui, _, cx| {
                close(ui, true);
                wizard::open(ui);
                cx.notify();
            }).child("Подобрать под мой голос"))
            .child(btn("fsDone", Kind::Primary, cx, |ui, _, cx| {
                close(ui, true);
                ui.toast("Готово! Голос обрабатывается — проверь себя в наушниках");
                cx.notify();
            }).child("Готово"));
    }
    let content = div()
        .flex()
        .flex_col()
        .min_h_0()
        .flex_1()
        .child(head)
        .child(div().id("fsBody").flex_1().min_h_0().overflow_y_scroll().p(px(20.0)).child(content))
        .child(foot);
    ui.dialog("fs", 640.0, None, content, cx, |_, _, _| {})
}

