//! What the user can set on each module, in UI units, and the one place where every range lives.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use voicechain_dsp::{default_crossovers, DynEqParams, Lookahead, MicModel, Room, DEFAULT_RES_FREQS, DYNEQ_BANDS, MATCH_BANDS, MATCH_MAX_DB, MB_MAX_BANDS, MB_MIN_BANDS, RES_BANDS};

/// One module of the chain as the user sees it.
pub trait ModuleState: Serialize + DeserializeOwned + Default + Clone {
    /// Keys a whole-module restore applies first, because setting them resets other keys.
    const FIRST_KEYS: &'static [&'static str] = &[];

    fn enabled(&self) -> bool;
    fn set_enabled(&mut self, on: bool);
    /// Sets one parameter, clamped to its range. `w` names it in error messages ("gate.thr").
    fn set(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String>;
    /// (key, min, max) of the plain numeric parameters, for the UI's sliders.
    fn ranges() -> Vec<(&'static str, f32, f32)>;
}

/// Allowed range of a band parameter: (key, min, max). Validation and the UI both read these.
pub type Range = (&'static str, f32, f32);
pub const EQ_BAND_RANGES: [Range; 3] = [("f", 20.0, 20000.0), ("g", -18.0, 18.0), ("q", 0.3, 10.0)];
pub const MB_BAND_RANGES: [Range; 5] =
    [("thr", -60.0, 0.0), ("ratio", 1.0, 20.0), ("att", 0.1, 200.0), ("rel", 10.0, 2000.0), ("makeup", -12.0, 24.0)];
pub const RES_BAND_RANGES: [Range; 2] = [("f", 40.0, 18000.0), ("q", 1.0, 20.0)];
pub const MB_XO_RANGE: (f32, f32) = (30.0, 16000.0);
pub const DEQ_BAND_RANGES: [Range; 6] =
    [("f", 40.0, 16000.0), ("q", 0.3, 8.0), ("thr", -70.0, 0.0), ("range", -18.0, 12.0), ("att", 0.5, 200.0), ("rel", 10.0, 2000.0)];

fn clamp_to(v: f32, r: Range) -> f32 {
    v.clamp(r.1, r.2)
}

pub(crate) fn num(v: &Value, what: &str) -> Result<f32, String> {
    v.as_f64()
        .map(|x| x as f32)
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{what}: ожидается число"))
}

fn unknown(w: &str) -> String {
    format!("Неизвестный параметр {w}")
}

fn parse<T: DeserializeOwned>(v: &Value, err: impl FnOnce() -> String) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|_| err())
}

fn yes() -> bool {
    true
}

fn flag(v: &Value, w: &str) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{w}: true или false"))
}

macro_rules! has_enabled {
    ($($t:ty),*) => {$(
        impl $t {
            fn on(&self) -> bool { self.enabled }
            fn turn(&mut self, on: bool) { self.enabled = on; }
        }
    )*};
}

has_enabled!(Gate, Nr, Hpf, Deess, Eq, Mb, Comp, Sat, Lim, BreathState, Lev, Res, Exc, MicState, NyState, ClarState, ChestState, DeqState, RefEqState, MSatState);

/// The `set` body as a key table: `"key" => field in lo..hi`, plus free-form arms.
macro_rules! module {
    ($t:ty { $($key:literal => $field:ident in $lo:literal .. $hi:literal),* $(,)? } $(first: [$($first:literal),*])?) => {
        impl ModuleState for $t {
            $(const FIRST_KEYS: &'static [&'static str] = &[$($first),*];)?
            fn enabled(&self) -> bool { self.on() }
            fn set_enabled(&mut self, on: bool) { self.turn(on) }
            #[allow(unused_variables, unreachable_code)]
            fn set(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
                match key {
                    $($key => self.$field = num(v, w)?.clamp($lo, $hi),)*
                    _ => return self.set_extra(key, v, w),
                }
                Ok(())
            }
            fn ranges() -> Vec<(&'static str, f32, f32)> {
                vec![$(($key, $lo, $hi)),*]
            }
        }
    };
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub enabled: bool,
    pub thr: f32,
    pub range: f32,
    pub att: f32,
    pub hold: f32,
    pub rel: f32,
    /// The threshold follows the noise floor: floor + `margin` dB (`thr` is then ignored).
    pub auto: bool,
    pub margin: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Self { enabled: true, thr: -50.0, range: -24.0, att: 0.5, hold: 60.0, rel: 150.0, auto: false, margin: 10.0 }
    }
}

module!(Gate {
    "thr" => thr in -80.0 .. -20.0,
    "range" => range in -60.0 .. 0.0,
    "att" => att in 0.1 .. 20.0,
    "hold" => hold in 0.0 .. 300.0,
    "rel" => rel in 10.0 .. 1000.0,
    "margin" => margin in 3.0 .. 30.0,
});

impl Gate {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "auto" => self.auto = flag(v, w)?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

/// Delay the denoiser may add: none, 5 ms of look-ahead, a short-time spectrum (~11/~21 ms) or
/// the DeepFilterNet3 model (~55 ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NrKind {
    #[default]
    Instant,
    Fast,
    Clean,
    Studio,
    Neural,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Nr {
    pub enabled: bool,
    pub amt: f32,
    pub sens: f32,
    /// Runs after the compressors (as in an Audition rack) instead of at the start.
    pub post: bool,
    /// How much deeper the neural hint may cut, %. 0: the classic denoiser alone.
    pub ai: f32,
    pub mode: NrKind,
}

impl Default for Nr {
    fn default() -> Self {
        Self { enabled: true, amt: 40.0, sens: 50.0, post: false, ai: 0.0, mode: NrKind::Instant }
    }
}

module!(Nr { "amt" => amt in 0.0 .. 100.0, "sens" => sens in 0.0 .. 100.0, "ai" => ai in 0.0 .. 100.0 });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hpf {
    pub enabled: bool,
    pub freq: f32,
    pub slope: u8,
}

impl Default for Hpf {
    fn default() -> Self {
        Self { enabled: true, freq: 80.0, slope: 18 }
    }
}

module!(Hpf { "freq" => freq in 20.0 .. 300.0 });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Deess {
    pub enabled: bool,
    pub thr: f32,
    pub freq: f32,
    pub range: f32,
    /// Width of the cut in octaves.
    pub width: f32,
    pub att: f32,
    pub rel: f32,
    /// What triggers it: the band's level (`thr`) or its share of the whole voice (`share`),
    /// which does not depend on how loud the speaker is.
    pub det: DeessDet,
    pub share: f32,
    /// The centre follows the sibilance peak between 4 and 10 kHz.
    pub auto: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeessDet {
    #[default]
    Level,
    Ratio,
}

impl Default for Deess {
    fn default() -> Self {
        Self { enabled: true, thr: -24.0, freq: 6500.0, range: -6.0, width: 1.0, att: 0.5, rel: 60.0, det: DeessDet::Level, share: -10.0, auto: false }
    }
}

module!(Deess {
    "thr" => thr in -50.0 .. 0.0,
    "freq" => freq in 3000.0 .. 12000.0,
    "range" => range in -24.0 .. 0.0,
    "width" => width in 0.3 .. 3.0,
    "att" => att in 0.1 .. 300.0,
    "rel" => rel in 5.0 .. 500.0,
    "share" => share in -30.0 .. 0.0,
});

impl Deess {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "det" => self.det = parse(v, || format!("{w}: level или ratio"))?,
            "auto" => self.auto = flag(v, w)?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub f: f32,
    pub g: f32,
    pub q: f32,
    #[serde(default = "yes")]
    pub on: bool,
}

pub const EQ_BANDS: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub enabled: bool,
    pub bands: [Band; EQ_BANDS],
}

impl Default for Eq {
    fn default() -> Self {
        Self {
            enabled: true,
            bands: [
                Band { f: 120.0, g: 0.0, q: 0.7, on: true },
                Band { f: 300.0, g: -2.0, q: 1.2, on: true },
                Band { f: 3500.0, g: 2.0, q: 1.0, on: true },
                Band { f: 10000.0, g: 1.5, q: 0.7, on: true },
            ],
        }
    }
}

impl Eq {
    pub fn set_band(&mut self, index: usize, f: f32, g: f32, q: f32) -> Result<(), String> {
        if !(f.is_finite() && g.is_finite() && q.is_finite()) {
            return Err("Полоса эквалайзера: ожидаются числа".into());
        }
        let b = self.bands.get_mut(index).ok_or_else(|| format!("У эквалайзера {EQ_BANDS} полосы, а не {}", index + 1))?;
        let [rf, rg, rq] = EQ_BAND_RANGES;
        *b = Band { f: clamp_to(f, rf), g: clamp_to(g, rg), q: clamp_to(q, rq), on: b.on };
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MbBandState {
    pub on: bool,
    pub thr: f32,
    pub ratio: f32,
    pub att: f32,
    pub rel: f32,
    pub makeup: f32,
}

impl Default for MbBandState {
    fn default() -> Self {
        Self { on: true, thr: -20.0, ratio: 2.5, att: 10.0, rel: 150.0, makeup: 0.0 }
    }
}

impl MbBandState {
    fn clamped(self) -> Result<Self, String> {
        let ok = [self.thr, self.ratio, self.att, self.rel, self.makeup].iter().all(|v| v.is_finite());
        if !ok {
            return Err("Полоса мультибенда: ожидаются числа".into());
        }
        let [thr, ratio, att, rel, makeup] = MB_BAND_RANGES;
        Ok(Self {
            on: self.on,
            thr: clamp_to(self.thr, thr),
            ratio: clamp_to(self.ratio, ratio),
            att: clamp_to(self.att, att),
            rel: clamp_to(self.rel, rel),
            makeup: clamp_to(self.makeup, makeup),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MbDet {
    #[default]
    Peak,
    Rms,
}

/// Multiband compressor. `xo` holds 5 crossovers, only the first `count - 1` are heard.
/// Changing `count` resets `xo` to that count's defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mb {
    pub enabled: bool,
    pub count: u8,
    pub xo: [f32; 5],
    pub bands: [MbBandState; MB_MAX_BANDS],
    pub mix: f32,
    pub out: f32,
    pub det: MbDet,
    /// A band is pulled down by at least this share of its most compressed neighbour, %.
    pub link: f32,
    /// Upward compression of quiet passages: at most this many dB, below `upthr`; nothing is
    /// raised while the input is under `upgate` (pauses).
    pub up: f32,
    pub upthr: f32,
    pub upgate: f32,
}

impl Default for Mb {
    fn default() -> Self {
        Self {
            enabled: false,
            count: 4,
            xo: default_crossovers(4),
            bands: [MbBandState::default(); MB_MAX_BANDS],
            mix: 100.0,
            out: 0.0,
            det: MbDet::Peak,
            link: 0.0,
            up: 0.0,
            upthr: -40.0,
            upgate: -60.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comp {
    pub enabled: bool,
    pub thr: f32,
    pub ratio: f32,
    pub att: f32,
    pub rel: f32,
    pub knee: f32,
    pub makeup: f32,
    pub mix: f32,
    /// Program-dependent release, %: 0 plain, 50 two-stage, 100 strongest.
    pub autorel: f32,
    /// High-pass in front of the detector, Hz; below 20 it is off.
    pub schpf: f32,
}

impl Default for Comp {
    fn default() -> Self {
        Self { enabled: true, thr: -22.0, ratio: 3.0, att: 5.0, rel: 120.0, knee: 6.0, makeup: 4.0, mix: 100.0, autorel: 50.0, schpf: 100.0 }
    }
}

module!(Comp {
    "thr" => thr in -50.0 .. 0.0,
    "ratio" => ratio in 1.0 .. 20.0,
    "att" => att in 0.1 .. 50.0,
    "rel" => rel in 20.0 .. 1000.0,
    "knee" => knee in 0.0 .. 18.0,
    "makeup" => makeup in 0.0 .. 24.0,
    "mix" => mix in 0.0 .. 100.0,
    "autorel" => autorel in 0.0 .. 100.0,
    "schpf" => schpf in 0.0 .. 300.0,
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SatKind {
    #[default]
    Tape,
    Tube,
    Hard,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sat {
    pub enabled: bool,
    pub mode: SatKind,
    pub drive: f32,
    pub tone: f32,
    pub mix: f32,
}

impl Default for Sat {
    fn default() -> Self {
        Self { enabled: true, mode: SatKind::Tape, drive: 20.0, tone: 0.0, mix: 50.0 }
    }
}

module!(Sat {
    "drive" => drive in 0.0 .. 100.0,
    "tone" => tone in -100.0 .. 100.0,
    "mix" => mix in 0.0 .. 100.0,
});

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lim {
    pub enabled: bool,
    pub ceil: f32,
    pub rel: f32,
    pub look: f32,
    /// Also catch the peaks between samples.
    pub tp: bool,
    /// The gain stays down this long after a peak, ms: no ripple on low voices.
    pub hold: f32,
    /// Without look-ahead: a soft anti-aliased clipper instead of a hard gain snap.
    pub clip: bool,
}

impl Default for Lim {
    fn default() -> Self {
        Self { enabled: true, ceil: -1.0, rel: 50.0, look: 0.0, tp: true, hold: 10.0, clip: false }
    }
}

module!(Lim { "ceil" => ceil in -12.0 .. 0.0, "rel" => rel in 5.0 .. 500.0, "hold" => hold in 0.0 .. 20.0 });

/// Breath control. `amt` 100 turns a breath down by 20 dB.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreathState {
    pub enabled: bool,
    pub amt: f32,
    pub sens: f32,
}

impl Default for BreathState {
    fn default() -> Self {
        Self { enabled: false, amt: 50.0, sens: 50.0 }
    }
}

module!(BreathState { "amt" => amt in 0.0 .. 100.0, "sens" => sens in 0.0 .. 100.0 });

/// Leveler: `speed` 0 is about 3 s to settle, 100 about 0.3 s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lev {
    pub enabled: bool,
    pub target: f32,
    pub range: f32,
    pub speed: f32,
    pub floor: f32,
}

impl Default for Lev {
    fn default() -> Self {
        Self { enabled: false, target: -20.0, range: 9.0, speed: 40.0, floor: -50.0 }
    }
}

module!(Lev {
    "target" => target in -30.0 .. -10.0,
    "range" => range in 0.0 .. 18.0,
    "speed" => speed in 0.0 .. 100.0,
    "floor" => floor in -70.0 .. -30.0,
});

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResBandState {
    pub f: f32,
    pub q: f32,
    pub on: bool,
}

impl Default for ResBandState {
    fn default() -> Self {
        Self { f: 1000.0, q: 6.0, on: false }
    }
}

impl ResBandState {
    fn clamped(self) -> Result<Self, String> {
        if !(self.f.is_finite() && self.q.is_finite()) {
            return Err("Полоса антирезонанса: ожидаются числа".into());
        }
        let [f, q] = RES_BAND_RANGES;
        Ok(Self { f: clamp_to(self.f, f), q: clamp_to(self.q, q), on: self.on })
    }
}

/// Resonance suppressor: up to 6 dynamic narrow cuts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Res {
    pub enabled: bool,
    pub depth: f32,
    pub sens: f32,
    pub speed: f32,
    pub bands: [ResBandState; RES_BANDS],
    /// Bands that are off follow the steady rings found automatically.
    pub auto: bool,
}

impl Default for Res {
    fn default() -> Self {
        Self {
            enabled: false,
            depth: 6.0,
            sens: 50.0,
            speed: 50.0,
            bands: std::array::from_fn(|i| ResBandState { f: DEFAULT_RES_FREQS[i], q: 6.0, on: false }),
            auto: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExcKind {
    #[default]
    Tube,
    Tape,
}

/// Exciter («Воздух»): harmonics added above `freq`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Exc {
    pub enabled: bool,
    pub freq: f32,
    pub drive: f32,
    pub mix: f32,
    pub mode: ExcKind,
}

impl Default for Exc {
    fn default() -> Self {
        Self { enabled: false, freq: 5000.0, drive: 30.0, mix: 25.0, mode: ExcKind::Tube }
    }
}

module!(Exc {
    "freq" => freq in 1500.0 .. 12000.0,
    "drive" => drive in 0.0 .. 100.0,
    "mix" => mix in 0.0 .. 100.0,
});

/// Mic and room compensation («Микрофон и комната»).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MicState {
    pub enabled: bool,
    pub model: String,
    pub room: String,
    pub strength: f32,
    pub proximity: f32,
}

impl Default for MicState {
    fn default() -> Self {
        Self { enabled: false, model: "none".into(), room: "neutral".into(), strength: 100.0, proximity: 0.0 }
    }
}

module!(MicState { "strength" => strength in 0.0 .. 100.0, "proximity" => proximity in 0.0 .. 100.0 });

/// Parallel (New York) compression («Параллельная компрессия»).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NyState {
    pub enabled: bool,
    pub drive: f32,
    pub blend: f32,
    pub tone: f32,
    pub speed: f32,
}

impl Default for NyState {
    fn default() -> Self {
        Self { enabled: false, drive: 50.0, blend: 30.0, tone: 40.0, speed: 50.0 }
    }
}

module!(NyState {
    "drive" => drive in 0.0 .. 100.0,
    "blend" => blend in 0.0 .. 100.0,
    "tone" => tone in 0.0 .. 100.0,
    "speed" => speed in 0.0 .. 100.0,
});

// Keys that are not a plain number in a range.

macro_rules! no_extra {
    ($($t:ty),*) => {$(
        impl $t {
            fn set_extra(&mut self, _key: &str, _v: &Value, w: &str) -> Result<(), String> {
                Err(unknown(w))
            }
        }
    )*};
}

no_extra!(Comp, BreathState, Lev, NyState, ClarState, ChestState);

impl Nr {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "post" => self.post = v.as_bool().ok_or_else(|| format!("{w}: true или false"))?,
            "mode" => self.mode = parse(v, || format!("{w}: instant, fast, clean, studio или neural"))?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

impl Hpf {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "slope" => {
                self.slope = match num(v, w)?.round() as i32 {
                    12 => 12,
                    18 => 18,
                    24 => 24,
                    _ => return Err(format!("{w}: 12, 18 или 24")),
                }
            }
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

module!(Eq {});

impl Eq {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "bands" => {
                let bands: Vec<Band> = parse(v, || format!("{w}: ожидается {EQ_BANDS} полосы {{f, g, q}}"))?;
                if bands.len() != EQ_BANDS {
                    return Err(format!("{w}: ожидается {EQ_BANDS} полосы"));
                }
                let mut next = self.clone();
                for (i, b) in bands.iter().enumerate() {
                    next.set_band(i, b.f, b.g, b.q)?;
                    next.bands[i].on = b.on;
                }
                *self = next;
                Ok(())
            }
            _ => Err(unknown(w)),
        }
    }
}

module!(Mb {
    "mix" => mix in 0.0 .. 100.0,
    "out" => out in -24.0 .. 24.0,
    "link" => link in 0.0 .. 100.0,
    "up" => up in 0.0 .. 18.0,
    "upthr" => upthr in -70.0 .. -10.0,
    "upgate" => upgate in -90.0 .. -30.0,
} first: ["count"]);

impl Mb {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "count" => {
                let n = num(v, w)?.round();
                if !(MB_MIN_BANDS as f32..=MB_MAX_BANDS as f32).contains(&n) {
                    return Err(format!("{w}: от {MB_MIN_BANDS} до {MB_MAX_BANDS} полос"));
                }
                if n as u8 != self.count {
                    self.count = n as u8;
                    self.xo = default_crossovers(n as usize);
                }
            }
            "xo" => {
                let xs: Vec<f32> = parse(v, || format!("{w}: ожидается список частот"))?;
                if xs.is_empty() || xs.len() > 5 || xs.iter().any(|x| !x.is_finite()) {
                    return Err(format!("{w}: от 1 до 5 частот"));
                }
                for (slot, x) in self.xo.iter_mut().zip(xs) {
                    *slot = x.clamp(MB_XO_RANGE.0, MB_XO_RANGE.1);
                }
            }
            "bands" => {
                let bands: Vec<MbBandState> = parse(v, || format!("{w}: ожидается список полос"))?;
                if bands.is_empty() || bands.len() > MB_MAX_BANDS {
                    return Err(format!("{w}: от 1 до {MB_MAX_BANDS} полос"));
                }
                let clamped = bands.into_iter().map(MbBandState::clamped).collect::<Result<Vec<_>, _>>()?;
                for (slot, b) in self.bands.iter_mut().zip(clamped) {
                    *slot = b;
                }
            }
            "det" => self.det = parse(v, || format!("{w}: peak или rms"))?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

impl Sat {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "mode" => self.mode = parse(v, || format!("{w}: tape, tube или hard"))?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

impl Lim {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            // Look-ahead snaps to the lengths the limiter has: off, 0.5, 1, 3, 5, 7 ms.
            "look" => self.look = Lookahead::nearest(num(v, w)?).ms(),
            "tp" => self.tp = flag(v, w)?,
            "clip" => self.clip = flag(v, w)?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

module!(Res {
    "depth" => depth in 0.0 .. 18.0,
    "sens" => sens in 0.0 .. 100.0,
    "speed" => speed in 0.0 .. 100.0,
});

impl Res {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "bands" => {
                let bands: Vec<ResBandState> = parse(v, || format!("{w}: ожидается список полос {{f, q, on}}"))?;
                if bands.is_empty() || bands.len() > RES_BANDS {
                    return Err(format!("{w}: от 1 до {RES_BANDS} полос"));
                }
                let clamped = bands.into_iter().map(ResBandState::clamped).collect::<Result<Vec<_>, _>>()?;
                for (slot, b) in self.bands.iter_mut().zip(clamped) {
                    *slot = b;
                }
            }
            "auto" => self.auto = flag(v, w)?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

impl Exc {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "mode" => self.mode = parse(v, || format!("{w}: tube или tape"))?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

impl MicState {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        let id = v.as_str().unwrap_or_default();
        match key {
            "model" => {
                MicModel::from_id(id).ok_or_else(|| format!("{w}: неизвестная модель микрофона"))?;
                self.model = id.to_string();
            }
            "room" => {
                Room::from_id(id).ok_or_else(|| format!("{w}: neutral, small или large"))?;
                self.room = id.to_string();
            }
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

/// Consonant clarity («Чёткость согласных»): lifts the onsets of consonants in a band around `focus`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClarState {
    pub enabled: bool,
    /// %: 100 lifts an onset by up to 8 dB.
    pub amt: f32,
    pub focus: f32,
}

impl Default for ClarState {
    fn default() -> Self {
        Self { enabled: false, amt: 40.0, focus: 3500.0 }
    }
}

module!(ClarState { "amt" => amt in 0.0 .. 100.0, "focus" => focus in 2000.0 .. 8000.0 });

/// Psychoacoustic bass («Грудь»): harmonics of the low notes instead of a bass boost.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChestState {
    pub enabled: bool,
    pub amt: f32,
    /// Upper edge of the band whose notes get harmonics, Hz.
    pub freq: f32,
    /// %: 100 turns the real lows below `freq` down by 6 dB.
    pub tight: f32,
}

impl Default for ChestState {
    fn default() -> Self {
        Self { enabled: false, amt: 40.0, freq: 120.0, tight: 0.0 }
    }
}

module!(ChestState { "amt" => amt in 0.0 .. 100.0, "freq" => freq in 60.0 .. 250.0, "tight" => tight in 0.0 .. 100.0 });

/// One band of the dynamic EQ. `range` below 0 cuts when the band is above `thr`, above 0 lifts
/// when it is below.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeqBandState {
    pub on: bool,
    pub f: f32,
    pub q: f32,
    pub thr: f32,
    pub range: f32,
    pub att: f32,
    pub rel: f32,
}

impl Default for DeqBandState {
    fn default() -> Self {
        Self { on: false, f: 1000.0, q: 1.0, thr: -30.0, range: 0.0, att: 10.0, rel: 150.0 }
    }
}

impl DeqBandState {
    fn clamped(self) -> Result<Self, String> {
        let nums = [self.f, self.q, self.thr, self.range, self.att, self.rel];
        if !nums.iter().all(|x| x.is_finite()) {
            return Err("Полоса динамического EQ: ожидаются числа".into());
        }
        let [f, q, thr, range, att, rel] = DEQ_BAND_RANGES;
        Ok(Self {
            on: self.on,
            f: clamp_to(self.f, f),
            q: clamp_to(self.q, q),
            thr: clamp_to(self.thr, thr),
            range: clamp_to(self.range, range),
            att: clamp_to(self.att, att),
            rel: clamp_to(self.rel, rel),
        })
    }
}

/// Dynamic EQ («Динамический EQ»): bands that act only above or below their threshold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeqState {
    pub enabled: bool,
    pub bands: [DeqBandState; DYNEQ_BANDS],
}

impl Default for DeqState {
    fn default() -> Self {
        let d = DynEqParams::default();
        Self {
            enabled: false,
            bands: std::array::from_fn(|i| {
                let b = d.bands[i];
                DeqBandState { on: b.on, f: b.freq_hz, q: b.q, thr: b.thr_db, range: b.range_db, att: b.att_ms, rel: b.rel_ms }
            }),
        }
    }
}

module!(DeqState {});

impl DeqState {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "bands" => {
                let bands: Vec<DeqBandState> = parse(v, || format!("{w}: ожидается список полос {{on, f, q, thr, range, att, rel}}"))?;
                if bands.is_empty() || bands.len() > DYNEQ_BANDS {
                    return Err(format!("{w}: от 1 до {DYNEQ_BANDS} полос"));
                }
                let clamped = bands.into_iter().map(DeqBandState::clamped).collect::<Result<Vec<_>, _>>()?;
                for (slot, b) in self.bands.iter_mut().zip(clamped) {
                    *slot = b;
                }
            }
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

/// EQ from a reference recording («EQ как у образца»): the curve comes from the analysis of a
/// WAV against the user's own voice profile; the user only sets how much of it to apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefEqState {
    pub enabled: bool,
    /// % of the curve, in dB.
    pub amt: f32,
    /// dB per third-octave band, from `voicechain_dsp::match_centres()`.
    pub gains: [f32; MATCH_BANDS],
    /// File name of the reference the curve was made from (shown in the UI only).
    pub name: String,
}

impl Default for RefEqState {
    fn default() -> Self {
        Self { enabled: false, amt: 100.0, gains: [0.0; MATCH_BANDS], name: String::new() }
    }
}

module!(RefEqState { "amt" => amt in 0.0 .. 100.0 });

impl RefEqState {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "gains" => {
                let gains: Vec<f32> = parse(v, || format!("{w}: ожидается {MATCH_BANDS} чисел в дБ"))?;
                if gains.len() != MATCH_BANDS || !gains.iter().all(|g| g.is_finite()) {
                    return Err(format!("{w}: ожидается {MATCH_BANDS} чисел в дБ"));
                }
                for (slot, g) in self.gains.iter_mut().zip(gains) {
                    *slot = g.clamp(-MATCH_MAX_DB, MATCH_MAX_DB);
                }
            }
            "name" => {
                let name: String = parse(v, || format!("{w}: ожидается строка"))?;
                self.name = name.chars().take(120).collect();
            }
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}

/// Multiband saturation («Многополосная сатурация»): its own drive for the lows, mids and highs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MSatState {
    pub enabled: bool,
    pub mode: SatKind,
    /// Low/mid crossover, Hz.
    pub lo: f32,
    /// Mid/high crossover, Hz (the DSP keeps it at least an octave above `lo`).
    pub hi: f32,
    pub dlo: f32,
    pub dmid: f32,
    pub dhi: f32,
    pub mix: f32,
}

impl Default for MSatState {
    fn default() -> Self {
        Self { enabled: false, mode: SatKind::Tape, lo: 300.0, hi: 4000.0, dlo: 40.0, dmid: 20.0, dhi: 15.0, mix: 100.0 }
    }
}

module!(MSatState {
    "lo" => lo in 100.0 .. 1000.0,
    "hi" => hi in 1500.0 .. 8000.0,
    "dlo" => dlo in 0.0 .. 100.0,
    "dmid" => dmid in 0.0 .. 100.0,
    "dhi" => dhi in 0.0 .. 100.0,
    "mix" => mix in 0.0 .. 100.0,
});

impl MSatState {
    fn set_extra(&mut self, key: &str, v: &Value, w: &str) -> Result<(), String> {
        match key {
            "mode" => self.mode = parse(v, || format!("{w}: tape, tube или hard"))?,
            _ => return Err(unknown(w)),
        }
        Ok(())
    }
}
