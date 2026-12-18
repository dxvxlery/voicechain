//! The meters' spectrum grid, shared by the engine side (analysis) and the UI (drawing).

/// The meters' spectrum: this many log-spaced bins from `SPECTRUM_F_MIN` to `SPECTRUM_F_MAX` Hz.
pub const SPECTRUM_BINS: usize = 140;
pub const SPECTRUM_F_MIN: f32 = 25.0;
pub const SPECTRUM_F_MAX: f32 = 19_000.0;
