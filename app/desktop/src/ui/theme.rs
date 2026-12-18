//! Colours, fonts and sizes of the dark theme.

use gpui::{font, Font, FontFallbacks, Hsla, Rgba};

pub const BG: u32 = 0x000000;
pub const BG1: u32 = 0x0a0a0a;
pub const BG2: u32 = 0x111111;
pub const BG3: u32 = 0x1a1a1a;
pub const BG4: u32 = 0x232323;
pub const LN: u32 = 0x1f1f1f;
pub const LN2: u32 = 0x2b2b2b;
pub const LN3: u32 = 0x3d3d3d;
pub const T0: u32 = 0xededed;
pub const T1: u32 = 0xa1a1a1;
pub const T2: u32 = 0x707070;
pub const T3: u32 = 0x4a4a4a;
pub const OK: u32 = 0x22c55e;
pub const WARN: u32 = 0xf59e0b;
pub const ERR: u32 = 0xef4444;

pub const UI_FONT: &str = "Segoe UI";
pub const MONO_FONT: &str = "Cascadia Mono";
pub const MONO_SIZE: f32 = 11.0;

/// A colour with alpha, from 0xRRGGBB.
pub fn ca(hex: u32, a: f32) -> Hsla {
    let mut c: Hsla = Rgba { r: ((hex >> 16) & 0xff) as f32 / 255.0, g: ((hex >> 8) & 0xff) as f32 / 255.0, b: (hex & 0xff) as f32 / 255.0, a: 1.0 }.into();
    c.a = a;
    c
}

pub fn c(hex: u32) -> Hsla {
    ca(hex, 1.0)
}

pub fn mono() -> Font {
    let mut f = font(MONO_FONT);
    f.fallbacks = Some(FontFallbacks::from_fonts(vec!["Consolas".into(), "Segoe UI".into()]));
    f
}
