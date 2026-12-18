//! GPUI probe for VoiceChain: one knob, a level meter at 30 Hz, Cyrillic text and the
//! process's own memory use, to check that GPUI builds for Windows and how much RAM it takes.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::f32::consts::PI;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point, Window,
    WindowBounds, WindowOptions, canvas, div, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;

const BG: u32 = 0x0f1115;
const PANEL: u32 = 0x171a21;
const LINE: u32 = 0x2a2f3a;
const TEXT: u32 = 0xe6e8ee;
const DIM: u32 = 0x8b91a1;
const ACCENT: u32 = 0x06b6d4;

struct Probe {
    amount: f32,
    drag: Option<(Pixels, f32)>,
    level: f32,
    started: Instant,
    frames: u32,
    mem: Mem,
    mem_at: Instant,
}

#[derive(Default, Clone, Copy)]
struct Mem {
    working_mb: f32,
    private_mb: f32,
}

#[cfg(windows)]
fn memory() -> Mem {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged_pool: usize,
        quota_paged_pool: usize,
        quota_peak_non_paged_pool: usize,
        quota_non_paged_pool: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: the pseudo-handle is always valid and `c` is a correctly sized, writable struct.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok == 0 {
        return Mem::default();
    }
    let mb = |b: usize| b as f32 / (1024.0 * 1024.0);
    Mem { working_mb: mb(c.working_set), private_mb: mb(c.private_usage) }
}

#[cfg(not(windows))]
fn memory() -> Mem {
    Mem::default()
}

impl Probe {
    fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                if this.update(cx, |p, cx| p.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            amount: 40.0,
            drag: None,
            level: 0.0,
            started: Instant::now(),
            frames: 0,
            mem: memory(),
            mem_at: Instant::now(),
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let t = self.started.elapsed().as_secs_f32();
        // A fake voice: syllables at ~4 Hz under a slow phrase envelope.
        let syllable = (t * 4.0 * 2.0 * PI).sin().max(0.0);
        let phrase = ((t * 0.4 * 2.0 * PI).sin() * 0.5 + 0.5).powf(0.5);
        let target = syllable * phrase;
        self.level += (target - self.level) * if target > self.level { 0.6 } else { 0.15 };
        self.frames += 1;
        if self.mem_at.elapsed() > Duration::from_secs(1) {
            self.mem = memory();
            self.mem_at = Instant::now();
        }
        cx.notify();
    }
}

fn arc(center: Point<Pixels>, r: f32, from: f32, to: f32, width: f32) -> Option<gpui::Path> {
    let mut b = PathBuilder::stroke(px(width));
    let steps = 48;
    for i in 0..=steps {
        let a = from + (to - from) * i as f32 / steps as f32;
        let p = center + point(px(r * a.cos()), px(r * a.sin()));
        if i == 0 {
            b.move_to(p);
        } else {
            b.line_to(p);
        }
    }
    b.build().ok()
}

impl Render for Probe {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let amount = self.amount;
        let level = self.level;
        let knob = div()
            .id("knob")
            .size(px(96.0))
            .cursor_ns_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|p, e: &MouseDownEvent, _, cx| {
                    p.drag = Some((e.position.y, p.amount));
                    cx.notify();
                }),
            )
            .child(canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let c = bounds.center();
                    let r = 38.0;
                    let start = 0.75 * PI;
                    let sweep = 1.5 * PI;
                    if let Some(p) = arc(c, r, start, start + sweep, 6.0) {
                        window.paint_path(p, rgb(LINE));
                    }
                    if amount > 0.0
                        && let Some(p) = arc(c, r, start, start + sweep * amount / 100.0, 6.0)
                    {
                        window.paint_path(p, rgb(ACCENT));
                    }
                },
            ).size_full());

        let meter = div().w(px(14.0)).h(px(120.0)).bg(rgb(LINE)).rounded_sm().flex().flex_col().justify_end().child(
            div().w_full().h(px(120.0 * level)).bg(rgb(0x22c55e)).rounded_sm(),
        );

        let fps = self.frames as f32 / self.started.elapsed().as_secs_f32().max(0.001);

        let root = div()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_xl().child("VoiceChain на GPUI — проба"))
            .child(
                div().text_sm().text_color(rgb(DIM)).child("Тяни ручку вверх-вниз. Индикатор обновляется 30 раз в секунду."),
            )
            .child(
                div()
                    .flex()
                    .gap_6()
                    .items_center()
                    .p_4()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded_lg()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(knob)
                            .child(div().text_sm().child(format!("Шумодав · {amount:.0} %"))),
                    )
                    .child(meter)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_sm()
                            .child(format!("Рабочий набор: {:.1} МБ", self.mem.working_mb))
                            .child(format!("Частная память: {:.1} МБ", self.mem.private_mb))
                            .child(div().text_color(rgb(DIM)).child(format!("Кадров в секунду: {fps:.0}"))),
                    ),
            );

        // While dragging, an overlay follows the mouse anywhere in the window.
        root.when(self.drag.is_some(), |el| {
            el.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor_ns_resize()
                    .on_mouse_move(cx.listener(|p, e: &MouseMoveEvent, _, cx| {
                        if let Some((y0, v0)) = p.drag {
                            let dy: f32 = (y0 - e.position.y).into();
                            p.amount = (v0 + dy * 0.5).clamp(0.0, 100.0);
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|p, _, _, cx| {
                            p.drag = None;
                            cx.notify();
                        }),
                    ),
            )
        })
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(560.0), px(300.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions { title: Some("VoiceChain · GPUI".into()), ..Default::default() }),
                ..Default::default()
            },
            |_, cx| cx.new(Probe::new),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
