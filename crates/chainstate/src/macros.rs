//! The six «quick setup» sliders: each one moves a few knobs of one module at once. The
//! window's sliders and the built-in macro presets both go through here.

use crate::chain::ChainState;

/// One slider, in the window's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Macro {
    Nr,
    Gate,
    Tone,
    Comp,
    Deess,
    Sat,
}

impl Macro {
    pub const ALL: [Macro; 6] = [Macro::Nr, Macro::Gate, Macro::Tone, Macro::Comp, Macro::Deess, Macro::Sat];

    /// The module the slider drives.
    pub const fn module(self) -> &'static str {
        match self {
            Macro::Nr => "nr",
            Macro::Gate => "gate",
            Macro::Tone => "eq",
            Macro::Comp => "comp",
            Macro::Deess => "deess",
            Macro::Sat => "sat",
        }
    }

    /// (min, max) of the slider: the tone goes both ways, the rest start at «off».
    pub const fn range(self) -> (f32, f32) {
        match self {
            Macro::Tone => (-100.0, 100.0),
            _ => (0.0, 100.0),
        }
    }

    /// Moves the slider to `v`: the module's knobs follow, and it is on whenever `v` is above 0
    /// (the tone keeps the EQ on either way).
    pub fn apply(self, c: &mut ChainState, v: f32) {
        let (lo, hi) = self.range();
        let v = if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        let on = v > 0.0;
        match self {
            Macro::Nr => {
                c.nr.enabled = on;
                c.nr.amt = v;
            }
            Macro::Gate => {
                c.gate.enabled = on;
                c.gate.thr = -80.0 + v * 0.5;
                c.gate.range = -(10.0 + v * 0.4);
            }
            Macro::Tone => {
                c.eq.enabled = true;
                c.eq.bands[0].g = -v * 0.03;
                c.eq.bands[2].g = v * 0.06;
                c.eq.bands[3].g = v * 0.05;
            }
            Macro::Comp => {
                c.comp.enabled = on;
                c.comp.thr = -6.0 - v * 0.3;
                c.comp.ratio = 1.2 + v * 0.06;
                c.comp.makeup = ((-c.comp.thr * (1.0 - 1.0 / c.comp.ratio) * 0.5) * 10.0).round() / 10.0;
            }
            Macro::Deess => {
                c.deess.enabled = on;
                c.deess.range = -v * 0.15;
                c.deess.thr = -12.0 - v * 0.25;
            }
            Macro::Sat => {
                c.sat.enabled = on;
                c.sat.drive = v;
                c.sat.mix = 30.0 + v * 0.5;
            }
        }
    }

    /// Where the slider sits for the chain as it is: 0 while its module is off.
    pub fn read(self, c: &ChainState) -> f32 {
        let (lo, hi) = self.range();
        let v = match self {
            Macro::Nr if c.nr.enabled => c.nr.amt,
            Macro::Gate if c.gate.enabled => (c.gate.thr + 80.0) / 0.5,
            Macro::Tone => c.eq.bands[2].g / 0.06,
            Macro::Comp if c.comp.enabled => (-6.0 - c.comp.thr) / 0.3,
            Macro::Deess if c.deess.enabled => -c.deess.range / 0.15,
            Macro::Sat if c.sat.enabled => c.sat.drive,
            _ => 0.0,
        };
        v.clamp(lo, hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_reads_back_where_it_was_set() {
        for m in Macro::ALL {
            let (lo, hi) = m.range();
            for v in [lo, lo * 0.5 + hi * 0.5, hi, 37.0] {
                let mut c = ChainState::default();
                m.apply(&mut c, v);
                assert!((m.read(&c) - v).abs() < 1e-3, "{m:?} at {v} reads {}", m.read(&c));
                let (clean, rejected) = c.sanitize();
                assert!(rejected.is_empty(), "{m:?} at {v}: {rejected:?}");
                assert_eq!(clean, c, "{m:?} at {v} leaves a value out of range");
            }
        }
    }
}
