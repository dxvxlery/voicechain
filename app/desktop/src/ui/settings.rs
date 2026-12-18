//! Settings: devices, latency and driver, start-up and keys, preset files.

use gpui::{div, prelude::*, px, Context, Div, FontWeight, PathPromptOptions, SharedString};

use super::live::fin;
use super::theme::*;
use super::widgets::*;
use super::{Modal, SetTab, Ui};
use crate::core::settings::Mode;
use crate::core::AudioConfig;

const NOTE_EXCL: &str = "Монопольный режим — короткий путь до наушников. Пока программа работает, наушники заняты только VoiceChain: звук игр и браузера в них пропадёт.";
const NOTE_SHARED: &str = "Работает с любым устройством и не мешает другим программам. Задержка зависит от драйвера: для созвонов и записи это не важно, для пения лучше монопольный.";
const NOTE_ASIO: &str = "ASIO — самая маленькая задержка: микрофон и наушники идут напрямую через драйвер звуковой карты, минуя Windows. В виртуальный кабель звук по-прежнему уходит через Windows. Пока VoiceChain работает, другие ASIO-программы (DAW) могут не получить карту.";

fn srow(label: &str, small: &str, body: impl IntoElement) -> Div {
    div()
        .flex()
        .gap(px(16.0))
        .py(px(12.0))
        .border_b_1()
        .border_color(c(LN))
        .child(
            div()
                .w(px(180.0))
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(div().text_size(px(13.0)).text_color(c(T0)).child(label.to_string()))
                .child(div().text_size(px(11.5)).text_color(c(T2)).child(small.to_string())),
        )
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.0)).child(body))
}

fn with_cfg(ui: &mut Ui, f: impl FnOnce(&mut AudioConfig)) {
    let mut cfg = ui.audio_cfg();
    f(&mut cfg);
    ui.apply_audio(cfg);
}

pub fn input_items(ui: &Ui) -> (String, Vec<DdItem>) {
    let st = &ui.st;
    let mut items = Vec::new();
    let mut cur = String::new();
    if ui.is_asio() {
        let live = ui.asio.as_ref().filter(|a| Some(&a.driver) == st.asio_driver.as_ref());
        let names: Vec<String> = live.map(|a| a.inputs.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| (1..=2).map(|i| format!("Вход {i}")).collect());
        for (i, nm) in names.iter().enumerate() {
            let base = format!("Вход {}", i + 1);
            let label = if *nm != base { format!("{base} — {nm}") } else { base };
            let on = st.asio_input as usize == i;
            if on {
                cur = label.clone();
            }
            let ch = i as u16;
            items.push(dd_item(label, on, act(move |ui, _, cx| {
                with_cfg(ui, |c| c.asio_input = ch);
                cx.notify();
            })));
        }
        return (cur, items);
    }
    let def = ui.devs.inputs.iter().find(|d| d.is_default);
    let label = format!("По умолчанию в Windows{}", def.map(|d| format!(" — {}", d.name)).unwrap_or_default());
    if st.input_id.is_none() {
        cur = def.map(|d| d.name.clone()).unwrap_or_else(|| label.clone());
    }
    items.push(dd_item(label, st.input_id.is_none(), act(|ui, _, cx| {
        with_cfg(ui, |c| {
            c.input_id = None;
            c.input_channel = None;
        });
        cx.notify();
    })));
    for d in &ui.devs.inputs {
        let on = st.input_id.as_ref() == Some(&d.id) && st.input_channel.is_none();
        if on {
            cur = d.name.clone();
        }
        let id = d.id.clone();
        items.push(dd_item(d.name.clone(), on, act(move |ui, _, cx| {
            let id = id.clone();
            with_cfg(ui, |c| {
                c.input_id = Some(id);
                c.input_channel = None;
            });
            cx.notify();
        })));
        if d.channels > 1 {
            for ch in 0..d.channels.min(8) {
                let on = st.input_id.as_ref() == Some(&d.id) && st.input_channel == Some(ch);
                let label = format!("{} · Вход {}", d.name, ch + 1);
                if on {
                    cur = label.clone();
                }
                let id = d.id.clone();
                items.push(dd_item(label, on, act(move |ui, _, cx| {
                    let id = id.clone();
                    with_cfg(ui, |c| {
                        c.input_id = Some(id);
                        c.input_channel = Some(ch);
                    });
                    cx.notify();
                })));
            }
        }
    }
    if let Some(id) = &st.input_id
        && !ui.devs.inputs.iter().any(|d| &d.id == id)
    {
        cur = "Отключено: выбранный микрофон".into();
    }
    (cur, items)
}

pub fn output_items(ui: &Ui) -> (String, Vec<DdItem>) {
    let st = &ui.st;
    let mut items = Vec::new();
    let mut cur = String::new();
    if ui.is_asio() {
        let live = ui.asio.as_ref().filter(|a| Some(&a.driver) == st.asio_driver.as_ref());
        let on: Vec<String> = live.map(|a| a.outputs.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| (1..=2).map(|i| format!("Выход {i}")).collect());
        let mut i = 0;
        while i < on.len() {
            let label = match on.get(i + 1) {
                Some(b) => format!("Выходы {}–{} — {} / {}", i + 1, i + 2, on[i], b),
                None => format!("Выход {} — {}", i + 1, on[i]),
            };
            let sel = st.asio_output as usize == i;
            if sel {
                cur = label.clone();
            }
            let ch = i as u16;
            items.push(dd_item(label, sel, act(move |ui, _, cx| {
                with_cfg(ui, |c| c.asio_output = ch);
                cx.notify();
            })));
            i += 2;
        }
        return (cur, items);
    }
    let cable_id = ui.devs.cable.as_ref().map(|d| d.id.clone());
    let def = ui.devs.outputs.iter().find(|d| d.is_default);
    let label = format!("По умолчанию в Windows{}", def.map(|d| format!(" — {}", d.name)).unwrap_or_default());
    if st.monitor_id.is_none() {
        cur = def.map(|d| d.name.clone()).unwrap_or_else(|| label.clone());
    }
    items.push(dd_item(label, st.monitor_id.is_none(), act(|ui, _, cx| {
        with_cfg(ui, |c| c.monitor_id = None);
        cx.notify();
    })));
    for d in ui.devs.outputs.iter().filter(|d| Some(&d.id) != cable_id.as_ref() && Some(&d.id) != st.cable_id.as_ref()) {
        let on = st.monitor_id.as_ref() == Some(&d.id);
        if on {
            cur = d.name.clone();
        }
        let id = d.id.clone();
        items.push(dd_item(d.name.clone(), on, act(move |ui, _, cx| {
            let id = id.clone();
            with_cfg(ui, |c| c.monitor_id = Some(id));
            cx.notify();
        })));
    }
    if let Some(id) = &st.monitor_id
        && !ui.devs.outputs.iter().any(|d| &d.id == id)
    {
        cur = "Отключено: выбранные наушники".into();
    }
    (cur, items)
}

fn cable_items(ui: &Ui) -> (String, Vec<DdItem>) {
    let st = &ui.st;
    let cable = ui.devs.cable.as_ref();
    let label = match cable {
        Some(c) => format!("Найти сам — {}", c.name),
        None => "Найти сам".into(),
    };
    let mut cur = if st.cable_id.is_none() { label.clone() } else { String::new() };
    let mut items = vec![dd_item(label, st.cable_id.is_none(), act(|ui, _, cx| {
        with_cfg(ui, |c| c.cable_id = None);
        cx.notify();
    }))];
    for d in &ui.devs.outputs {
        let on = st.cable_id.as_ref() == Some(&d.id);
        if on {
            cur = d.name.clone();
        }
        let id = d.id.clone();
        items.push(dd_item(d.name.clone(), on, act(move |ui, _, cx| {
            let id = id.clone();
            with_cfg(ui, |c| c.cable_id = Some(id));
            cx.notify();
        })));
    }
    if let Some(id) = &st.cable_id
        && !ui.devs.outputs.iter().any(|d| &d.id == id)
    {
        cur = "Отключено: выбранный кабель".into();
    }
    (cur, items)
}

pub fn cable_steps() -> Div {
    let li = |n: &str, parts: &[(&str, bool)]| div().flex().gap(px(8.0)).child(div().w(px(16.0)).flex_none().text_size(px(12.5)).text_color(c(T2)).child(n.to_string())).child(rich(parts, 12.5, T1));
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(li("1.", &[("Скачай бесплатный", false), ("VB-Audio Virtual Cable", true), ("с сайта vb-audio.com", false)]))
        .child(li("2.", &[("Распакуй и запусти", false), ("VBCABLE_Setup_x64", true), ("от администратора", false)]))
        .child(li("3.", &[("Перезагрузи компьютер и нажми «Проверить снова»", false)]))
}

pub fn recheck(ui: &mut Ui) {
    ui.load_devices();
    let t = match &ui.devs.cable {
        Some(c) => format!("Кабель найден: {}", c.name),
        None => "Кабель пока не найден".into(),
    };
    ui.toast(t);
}

fn dev_tab(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let (ic, ii) = input_items(ui);
    let (oc, oi) = output_items(ui);
    let od = ui.open_dd.clone();
    let open = |k: &str| od.as_deref() == Some(k);
    let missing = ui.cable_missing();
    let cable = if missing {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(cable_steps())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(btn("cbRecheck", Kind::Small, cx, |ui, _, cx| {
                        recheck(ui);
                        cx.notify();
                    }).child("Проверить снова"))
                    .child(link("cbManual", "Выбрать устройство вручную", cx, |ui, _, cx| {
                        ui.cable_manual = true;
                        cx.notify();
                    })),
            )
    } else {
        let (cc, ci) = cable_items(ui);
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(dropdown("cbDev", cc, open("cbDev"), false, ci, cx))
            .child(rich(&[("Как подключить:", true), ("в Discord → Голос и видео → Устройство ввода выбери", false), ("CABLE Output", true)], 12.0, T1))
    };
    div()
        .flex()
        .flex_col()
        .child(srow("Микрофон", "откуда берётся голос", dropdown("inDev", ic, open("inDev"), false, ii, cx)))
        .child(srow("Наушники", "чтобы слышать себя", dropdown("hpDev", oc, open("hpDev"), false, oi, cx)))
        .child(srow("Виртуальный кабель", "для Discord, OBS, Zoom, Telegram", cable))
}

fn lat_tab(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let st = ui.st.clone();
    let asio = ui.is_asio();
    let live = ui.asio_live().cloned();
    let fixed = live.as_ref().is_some_and(|a| a.min_buffer == a.max_buffer);
    let buf = live.as_ref().map(|a| a.buffer_frames).unwrap_or(st.buffer_frames);
    let lat = ui.latency();
    let cable_ms = fin(ui.live.borrow().m.cable_latency_ms as f64, 0.0);
    let (tot, i, pr, o) = lat.map(|(i, p, o)| (i + p + o, i, p, o)).unwrap_or((0.0, 0.0, 0.0, 0.0));
    let speed_col = if lat.is_none() { T2 } else if tot < 10.0 { OK } else if tot < 20.0 { WARN } else { ERR };
    let sc = |v: f64| (v / 25.0).clamp(0.0, 1.0) as f32;
    let part = |col: u32, v: f64| div().h_full().w(gpui::relative(sc(v))).bg(c(col));
    let leg = |col: u32, n: &str, v: f64| {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(12.0))
            .text_color(c(T2))
            .child(div().size(px(8.0)).rounded(px(2.0)).bg(c(col)))
            .child(n.to_string())
            .child(div().font_family(MONO_FONT).text_color(c(T0)).child(if lat.is_some() { format!("{v:.1} мс") } else { "—".into() }))
    };
    let lat_box = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(14.0))
        .bg(c(BG))
        .border_1()
        .border_color(c(LN))
        .rounded(px(10.0))
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(12.0))
                .child(div().flex().items_end().gap(px(4.0)).child(div().text_size(px(32.0)).font_weight(FontWeight::SEMIBOLD).font_family(MONO_FONT).text_color(c(speed_col)).child(if lat.is_some() { format!("{tot:.1}") } else { "—".into() })).child(div().text_size(px(13.0)).text_color(c(T2)).pb(px(5.0)).child("мс")))
                .child(div().text_size(px(12.0)).line_height(px(16.0)).text_color(c(T2)).pb(px(4.0)).child("от микрофона до наушников")),
        )
        .child(div().flex().h(px(6.0)).rounded(px(3.0)).bg(c(BG3)).overflow_hidden().child(part(0x60a5fa, i)).child(part(0xa78bfa, if pr > 0.0 { pr } else { 0.0 })).child(part(0x34d399, o)))
        .child(div().flex().gap(px(16.0)).child(leg(0x60a5fa, "Вход", i)).child(leg(0xa78bfa, "Обработка", pr)).child(leg(0x34d399, "Выход", o)));

    let cur = if asio { format!("ASIO — {}", st.asio_driver.clone().unwrap_or_default()) } else if st.mode == Mode::Exclusive { "WASAPI монопольный".into() } else { "WASAPI общий (совместимость)".into() };
    let mut items = vec![
        dd_item("WASAPI монопольный", st.mode == Mode::Exclusive, act(|ui, _, cx| {
            ui.asio = None;
            with_cfg(ui, |c| c.mode = Mode::Exclusive);
            cx.notify();
        })),
        dd_item("WASAPI общий (совместимость)", st.mode == Mode::Shared || (st.mode == Mode::Asio && !asio), act(|ui, _, cx| {
            ui.asio = None;
            with_cfg(ui, |c| c.mode = Mode::Shared);
            cx.notify();
        })),
    ];
    for d in ui.devs.asio.clone() {
        let on = asio && st.asio_driver.as_ref() == Some(&d);
        let d2 = d.clone();
        items.push(dd_item(format!("ASIO — {d}"), on, act(move |ui, _, cx| {
            let d = d2.clone();
            ui.asio = None;
            with_cfg(ui, |c| {
                if c.asio_driver.as_ref() != Some(&d) {
                    c.asio_input = 0;
                    c.asio_output = 0;
                }
                c.mode = Mode::Asio;
                c.asio_driver = Some(d);
            });
            cx.notify();
        })));
    }
    if ui.devs.asio.is_empty() {
        items.push(DdItem { label: "ASIO — драйверов не найдено".into(), enabled: false, on: false, act: act(|_, _, _| {}) });
    }
    let open = ui.open_dd.as_deref() == Some("drv");
    let mut drv = div().flex().flex_col().gap(px(8.0)).child(dropdown("drv", cur, open, false, items, cx)).child(note(if asio { NOTE_ASIO } else if st.mode == Mode::Exclusive { NOTE_EXCL } else { NOTE_SHARED }, false));
    if let Some(a) = &live {
        let khz = format!("{} кГц", trim_khz(a.sample_rate));
        let fmt = if fixed { format!("буфер {buf} задаётся в панели драйвера · {khz}") } else if buf != st.buffer_frames { format!("драйвер выбрал буфер {buf} · {khz}") } else { khz };
        drv = drv.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(btn("asioPanel", Kind::Small, cx, |ui, _, cx| {
                    match ui.core.open_asio_panel() {
                        Ok(()) => ui.toast("Панель драйвера открыта. Если сменишь там буфер, звук перезапустится сам"),
                        Err(e) => ui.toast(e),
                    }
                    cx.notify();
                }).child("Панель драйвера"))
                .child(note(fmt, true)),
        );
    }
    let buf_dis = st.mode == Mode::Shared || fixed;
    let bufs = [32u32, 64, 128, 256]
        .into_iter()
        .map(|b| {
            seg_item(b.to_string(), b == buf, act(move |ui, _, cx| {
                with_cfg(ui, |c| c.buffer_frames = b);
                cx.notify();
            }))
        })
        .collect();
    let cb_note = if cable_ms > 0.0 {
        format!("В виртуальный кабель звук уходит с запасом ~{} мс, чтобы Discord не ловил треск. На то, как ты слышишь себя, это не влияет.", cable_ms.round())
    } else {
        "В виртуальный кабель звук уходит с небольшим запасом, чтобы Discord не ловил треск. На то, как ты слышишь себя, это не влияет.".into()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(lat_box)
        .child(srow("Драйвер", "ASIO — быстрее всего", drv))
        .child(srow("Буфер, сэмплов", "меньше — быстрее, больше — надёжнее", seg("bufSeg", bufs, true, buf_dis, cx)))
        .child(div().pt(px(10.0)).child(note(cb_note, true)))
}

fn trim_khz(sr: u32) -> String {
    let k = sr as f64 / 1000.0;
    if (k - k.round()).abs() < 0.05 { format!("{}", k.round()) } else { format!("{k:.1}") }
}

fn set_app(ui: &mut Ui, autostart: Option<bool>, minimized: Option<bool>) {
    if let Some(a) = autostart {
        if let Err(e) = crate::system::autostart::set(a) {
            ui.toast(e);
            return;
        }
    }
    let s = ui.core.settings.update(|s| {
        if let Some(a) = autostart {
            s.autostart = a;
        }
        if let Some(m) = minimized {
            s.start_minimized = m;
        }
        s.clone()
    });
    ui.st.autostart = s.autostart;
    ui.st.start_minimized = s.start_minimized;
    if autostart.is_some() {
        ui.toast(if s.autostart {
            format!("VoiceChain будет запускаться вместе с Windows{}", if s.start_minimized { " и сразу уходить в трей" } else { "" })
        } else {
            "Автозапуск выключен".into()
        });
    }
}

pub fn set_autostart(ui: &mut Ui, on: bool, minimized: Option<bool>) {
    set_app(ui, Some(on), minimized);
}

fn gen_tab(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let st = ui.st.clone();
    let hk_row = |keys: Vec<String>, t: &str| {
        let mut r = div().flex().items_center().gap(px(8.0));
        for k in keys {
            r = r.child(kbd(k));
        }
        r.child(div().text_size(px(12.5)).text_color(c(T1)).child(t.to_string()))
    };
    div()
        .flex()
        .flex_col()
        .child(srow(
            "Запускать вместе с Windows",
            "голос обработан сразу после входа",
            div().flex().child(switch("optAuto", st.autostart, false, cx, |ui, _, cx| {
                let v = !ui.st.autostart;
                set_app(ui, Some(v), None);
                cx.notify();
            })),
        ))
        .child(srow(
            "Сразу прятаться в трей",
            "когда запускается вместе с Windows",
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(div().flex().child(switch("optMin", st.start_minimized, false, cx, |ui, _, cx| {
                    let v = !ui.st.start_minimized;
                    set_app(ui, None, Some(v));
                    cx.notify();
                })))
                .child(note("Окно открывается кликом по значку у часов. Закрытое окно тоже уходит в трей — звук продолжает идти, пока не выберешь «Выход» в меню значка.", true)),
        ))
        .child(srow(
            "Горячие клавиши",
            "работают, даже когда окно скрыто",
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(hk_row(vec![st.hotkeys.mute_cable.clone()], "заглушить для Discord и вернуть звук"))
                .child(hk_row(vec![st.hotkeys.bypass.clone()], "выключить или включить всю обработку"))
                .child(hk_row(vec!["Ctrl+Z".into(), "Ctrl+Y".into()], "отменить и повторить в окне")),
        ))
        .child(srow(
            "Первая настройка",
            "микрофон, наушники, кабель",
            div().flex().child(btn("setupAgain", Kind::Small, cx, |ui, _, cx| {
                ui.fs_step = 0;
                ui.load_devices();
                ui.modal = Some(Modal::FirstRun);
                cx.notify();
            }).child("Пройти заново")),
        ))
}

fn export(ui: &mut Ui, current: Option<String>) {
    match ui.core.export_presets(current) {
        Ok(path) => {
            let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(path);
            ui.toast(format!("Сохранено в «Загрузки»: {name}"));
        }
        Err(e) => ui.toast(e),
    }
}

fn import_file(ui: &mut Ui, path: std::path::PathBuf) {
    let r = (|| {
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if meta.len() > 2_000_000 {
            return Err("Файл слишком большой — это не пресеты".to_string());
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
        ui.core.import_presets(&text)
    })();
    match &r {
        Ok(rep) => {
            for sc in &rep.scopes {
                let list = crate::core::presets::list(sc).unwrap_or_default();
                if sc == "chain" {
                    ui.chain_presets = list;
                } else if let Some(m) = super::model::MODS.iter().find(|m| m.id == sc) {
                    ui.mpl.insert(m.id, list);
                }
            }
            let n = rep.added.len();
            ui.toast(if n > 0 {
                format!("Импортировано пресетов: {n}{}", if rep.scopes.iter().any(|s| s == "chain") { ". Цепочки — в меню «Пресет»" } else { "" })
            } else if rep.same > 0 {
                "Эти пресеты уже есть".into()
            } else {
                "Ничего не импортировано".into()
            });
        }
        Err(e) => ui.toast(e.clone()),
    }
    ui.imp_report = Some(r);
}

fn pre_tab(ui: &mut Ui, cx: &mut Context<Ui>) -> Div {
    let mut imp = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().flex().child(btn("impBtn", Kind::SmallPrimary, cx, |_, _, cx| {
            let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Файл пресетов".into()) });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(paths))) = rx.await
                    && let Some(p) = paths.into_iter().next()
                {
                    let _ = this.update(cx, |ui, cx| {
                        import_file(ui, p);
                        cx.notify();
                    });
                }
            })
            .detach();
        }).child("Выбрать файл…")));
    if let Some(r) = &ui.imp_report {
        let body = match r {
            Err(e) => rich(&[("Не получилось.", true), (e, false)], 12.5, T1),
            Ok(rep) => {
                let mut d = div().flex().flex_col().gap(px(4.0)).text_size(px(12.5)).text_color(c(T1));
                d = d.child(if rep.added.is_empty() {
                    div().font_weight(FontWeight::SEMIBOLD).child("Новых пресетов нет")
                } else {
                    div().child(format!("Добавлено: {} — {}", rep.added.len(), rep.added.join(", ")))
                });
                if rep.same > 0 {
                    d = d.child(format!("Уже были: {}", rep.same));
                }
                if !rep.rejected.is_empty() {
                    d = d.child(format!("Пропущено: {}", rep.rejected.len()));
                    for x in &rep.rejected {
                        d = d.child(div().pl(px(12.0)).child(format!("• {x}")));
                    }
                }
                d
            }
        };
        imp = imp.child(div().p(px(10.0)).rounded(px(8.0)).bg(c(BG)).border_1().border_color(c(LN)).child(body));
    }
    imp = imp.child(note("Встроенные и твои пресеты не перезапишутся: при совпадении имени новому добавится номер.", true));
    div()
        .flex()
        .flex_col()
        .child(srow(
            "Текущие настройки",
            "вся цепочка одним файлом",
            div().flex().child(btn("expCur", Kind::Small, cx, |ui, _, cx| {
                let n = ui.s.preset().map(String::from).unwrap_or_else(|| "Мои настройки".into());
                export(ui, Some(n));
                cx.notify();
            }).child("Экспорт в файл")),
        ))
        .child(srow(
            "Все мои пресеты",
            "цепочки и отдельных модулей",
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(div().flex().child(btn("expAll", Kind::Small, cx, |ui, _, cx| {
                    export(ui, None);
                    cx.notify();
                }).child("Экспорт в файл")))
                .child(note("Файл появится в папке «Загрузки», проводник сразу покажет его. Отправь другу или перенеси на другой компьютер.", true)),
        ))
        .child(srow("Импорт", "файл .vcpreset.json", imp))
}

pub fn render(ui: &mut Ui, tab: SetTab, cx: &mut Context<Ui>) -> impl IntoElement {
    let tabs = [(SetTab::Dev, "Устройства"), (SetTab::Lat, "Задержка и драйвер"), (SetTab::Gen, "Запуск и клавиши"), (SetTab::Pre, "Импорт и экспорт")];
    let mut nav = div().flex().flex_col().gap(px(2.0)).w(px(190.0)).flex_none().p(px(10.0)).border_r_1().border_color(c(LN));
    for (t, name) in tabs {
        let on = t == tab;
        nav = nav.child(
            div()
                .id(SharedString::from(format!("stNav:{name}")))
                .h(px(32.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .rounded(px(6.0))
                .text_size(px(13.0))
                .text_color(c(if on { T0 } else { T1 }))
                .when(on, |d| d.bg(c(BG3)))
                .cursor_pointer()
                .hover(|s| s.bg(c(BG2)).text_color(c(T0)))
                .child(name)
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.open_dd = None;
                    ui.modal = Some(Modal::Settings(t));
                    cx.notify();
                })),
        );
    }
    let page = match tab {
        SetTab::Dev => dev_tab(ui, cx),
        SetTab::Lat => lat_tab(ui, cx),
        SetTab::Gen => gen_tab(ui, cx),
        SetTab::Pre => pre_tab(ui, cx),
    };
    let head = Ui::dialog_head("Настройки", Some("применяются сразу".into()), Some(Icon::Gear)).child(div().flex_1()).child(close_x("stX", "Закрыть", cx, |ui, _, cx| {
        ui.modal = None;
        cx.notify();
    }));
    let content = div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .child(head)
        .child(div().flex().flex_1().min_h_0().child(nav).child(div().id("stPage").flex_1().min_w_0().overflow_y_scroll().px(px(20.0)).py(px(8.0)).child(page)));
    ui.dialog("st", 860.0, Some(600.0), content, cx, |ui, _, _| ui.modal = None)
}
