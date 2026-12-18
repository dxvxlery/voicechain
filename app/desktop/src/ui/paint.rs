//! Canvas drawing in local coordinates: lines, fills, dots and labels, the way the graphs
//! of the old UI drew them on a 2D canvas.

use gpui::{
    fill, linear_color_stop, linear_gradient, point, px, quad, size, App, Background, BorderStyle, Bounds, ContentMask,
    Font, FontWeight, Hsla, PathBuilder, Pixels, TextAlign, TextRun, Window,
};

use super::theme::{ca, mono, MONO_SIZE};

#[derive(Clone, Copy, PartialEq)]
pub enum Al {
    L,
    C,
    R,
}

pub struct Painter<'a> {
    pub win: &'a mut Window,
    pub cx: &'a mut App,
    pub b: Bounds<Pixels>,
    pub w: f64,
    pub h: f64,
}

pub type Pt = (f64, f64);

impl<'a> Painter<'a> {
    pub fn new(b: Bounds<Pixels>, win: &'a mut Window, cx: &'a mut App) -> Self {
        let w = f32::from(b.size.width) as f64;
        let h = f32::from(b.size.height) as f64;
        Self { win, cx, b, w, h }
    }

    /// Everything drawn inside `f` stays within the canvas.
    pub fn clipped(&mut self, f: impl FnOnce(&mut Painter<'_>)) {
        let mask = ContentMask { bounds: self.b };
        let (b, w, h) = (self.b, self.w, self.h);
        let cx = &mut *self.cx;
        self.win.with_content_mask(Some(mask), |win| {
            let mut p = Painter { win, cx, b, w, h };
            f(&mut p);
        });
    }

    fn p(&self, x: f64, y: f64) -> gpui::Point<Pixels> {
        point(self.b.origin.x + px(x as f32), self.b.origin.y + px(y as f32))
    }

    pub fn line(&mut self, pts: &[Pt], col: Hsla, lw: f64, dash: Option<&[f64]>) {
        let pts: Vec<Pt> = pts.iter().copied().filter(|(x, y)| x.is_finite() && y.is_finite()).collect();
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::stroke(px(lw as f32));
        if let Some(d) = dash {
            let d: Vec<Pixels> = d.iter().map(|v| px(*v as f32)).collect();
            pb = pb.dash_array(&d);
        }
        pb.move_to(self.p(pts[0].0, pts[0].1));
        for &(x, y) in &pts[1..] {
            pb.line_to(self.p(x, y));
        }
        if let Ok(path) = pb.build() {
            self.win.paint_path(path, col);
        }
    }

    pub fn seg(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, col: Hsla, lw: f64, dash: Option<&[f64]>) {
        self.line(&[(x1, y1), (x2, y2)], col, lw, dash);
    }

    pub fn poly(&mut self, pts: &[Pt], bg: impl Into<Background>) {
        let pts: Vec<Pt> = pts.iter().copied().filter(|(x, y)| x.is_finite() && y.is_finite()).collect();
        if pts.len() < 3 {
            return;
        }
        let mut pb = PathBuilder::fill();
        pb.move_to(self.p(pts[0].0, pts[0].1));
        for &(x, y) in &pts[1..] {
            pb.line_to(self.p(x, y));
        }
        pb.close();
        if let Ok(path) = pb.build() {
            self.win.paint_path(path, bg);
        }
    }

    /// The area between a curve and the horizontal line at `base`.
    pub fn fill_under(&mut self, pts: &[Pt], base: f64, bg: impl Into<Background>) {
        if pts.len() < 2 {
            return;
        }
        let mut all = pts.to_vec();
        all.push((pts[pts.len() - 1].0, base));
        all.push((pts[0].0, base));
        self.poly(&all, bg);
    }

    /// Vertical gradient from `top` (at y=0) to `bottom` (at the canvas bottom).
    pub fn vgrad(top: Hsla, bottom: Hsla) -> Background {
        linear_gradient(180.0, linear_color_stop(top, 0.0), linear_color_stop(bottom, 1.0))
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, col: Hsla) {
        if !(w > 0.0 && h > 0.0) || !x.is_finite() || !y.is_finite() {
            return;
        }
        let b = Bounds { origin: self.p(x, y), size: size(px(w as f32), px(h as f32)) };
        self.win.paint_quad(fill(b, col));
    }

    pub fn rrect(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64, bg: Option<Hsla>, border: Option<(Hsla, f64)>) {
        if !(w > 0.0 && h > 0.0) {
            return;
        }
        let b = Bounds { origin: self.p(x, y), size: size(px(w as f32), px(h as f32)) };
        let (bc, bw) = border.unwrap_or((ca(0, 0.0), 0.0));
        self.win.paint_quad(quad(b, px(r as f32), bg.unwrap_or(ca(0, 0.0)), px(bw as f32), bc, BorderStyle::Solid));
    }

    pub fn dot(&mut self, x: f64, y: f64, r: f64, bg: Option<Hsla>, border: Option<(Hsla, f64)>) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        self.rrect(x - r, y - r, 2.0 * r, 2.0 * r, r, bg, border);
    }

    fn shape(&mut self, t: &str, col: Hsla, size: f32, weight: f32, font: &Font) -> gpui::ShapedLine {
        let mut f = font.clone();
        f.weight = FontWeight(weight);
        let run = TextRun { len: t.len(), font: f, color: col, background_color: None, underline: None, strikethrough: None };
        self.win.text_system().shape_line(t.to_string().into(), px(size), &[run], None)
    }

    /// Text centred vertically on `y`, like canvas `textBaseline = 'middle'`.
    pub fn text(&mut self, x: f64, y: f64, t: &str, col: Hsla, al: Al) {
        self.text_with(x, y, t, col, al, MONO_SIZE, 500.0);
    }

    pub fn text_with(&mut self, x: f64, y: f64, t: &str, col: Hsla, al: Al, size: f32, weight: f32) {
        if t.is_empty() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let line = self.shape(t, col, size, weight, &mono());
        let w = f32::from(line.width) as f64;
        let x = match al {
            Al::L => x,
            Al::C => x - w / 2.0,
            Al::R => x - w,
        };
        let lh = px(size * 1.25);
        let origin = self.p(x, y - (size as f64 * 1.25) / 2.0);
        let _ = line.paint(origin, lh, TextAlign::Left, None, self.win, self.cx);
    }

    pub fn text_width(&mut self, t: &str, size: f32, weight: f32) -> f64 {
        let line = self.shape(t, ca(0, 1.0), size, weight, &mono());
        f32::from(line.width) as f64
    }

    /// Frequency grid with labels at the bottom.
    pub fn grid_f(&mut self, w: f64, h: f64) {
        for (f, l) in [(50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1к"), (2000.0, "2к"), (5000.0, "5к"), (10000.0, "10к")] {
            let x = fx(f, w).round() + 0.5;
            self.seg(x, 0.0, x, h, ca(0x181818, 1.0), 1.0, None);
            self.text_with(x + 4.0, h - 9.0, l, ca(0x4a4a4a, 1.0), Al::L, 10.0, 400.0);
        }
    }

    /// Level grid: a line per value with its label above it.
    pub fn grid_db(&mut self, w: f64, vals: &[f64], map: impl Fn(f64) -> f64, suf: &str) {
        for &v in vals {
            let y = map(v).round() + 0.5;
            let col = if v == 0.0 && suf == " дБ" { 0x262626 } else { 0x181818 };
            self.seg(0.0, y, w, y, ca(col, 1.0), 1.0, None);
            let s = format!("{}{}{}", if v > 0.0 { "+" } else { "" }, fmt_g(v).replace('-', "−"), suf);
            self.text_with(6.0, y - 8.0, &s, ca(0x4a4a4a, 1.0), Al::L, 10.0, 400.0);
        }
    }
}

fn fmt_g(v: f64) -> String {
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
}

pub const FMIN: f64 = super::model::FMIN;
pub const FMAX: f64 = super::model::FMAX;

pub fn fx(f: f64, w: f64) -> f64 {
    w * (f / FMIN).ln() / (FMAX / FMIN).ln()
}

pub fn xf(x: f64, w: f64) -> f64 {
    FMIN * (FMAX / FMIN).powf((x / w).clamp(0.0, 1.0))
}

pub fn spec_y(h: f64) -> impl Fn(f64) -> f64 {
    move |db| ((-10.0 - db) / 90.0 * h).clamp(0.0, h)
}
