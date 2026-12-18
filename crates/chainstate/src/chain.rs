use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use voicechain_dsp::{
    BreathParams, ChainParams, ChestParams, ClarityParams, CompressorOptions, CompressorParams, DeEssDetect, DeEssShape, DeEsserParams, DenoiseParams, DynBand, DynEqParams, MatchEqParams, MultiSatParams, EqBand, EqParams, ExciterMode,
    ExciterParams, GateParams, HighPassParams, LevelerParams, LimiterOptions, LimiterParams, Lookahead, MbBand, MbDetector, MicFixParams, MicModel, NrMode,
    MultibandParams, ParallelParams, ResBand, ResonanceParams, Room, SatMode, SaturationParams, Slope, Stage,
    denoise_latency_samples, stage_order, MB_MAX_BANDS, MB_MIN_BANDS, STAGES,
};

/// Breath control at «Насколько тише» 100 %: breaths this many dB quieter.
pub const BREATH_MAX_DB: f32 = 20.0;

fn nr_mode(kind: NrKind) -> NrMode {
    match kind {
        NrKind::Instant => NrMode::Instant,
        NrKind::Fast => NrMode::Lookahead,
        NrKind::Clean => NrMode::Clean,
        NrKind::Studio => NrMode::Studio,
        NrKind::Neural => NrMode::Neural,
    }
}

/// The delay a denoiser mode adds at `sample_rate`, ms: what the DSP really does, including
/// the neural mode falling back to «studio» away from 48 kHz.
pub fn nr_latency_ms(kind: NrKind, sample_rate: f32) -> f32 {
    let sr = if sample_rate.is_finite() && sample_rate >= 8_000.0 { sample_rate } else { 48_000.0 };
    denoise_latency_samples(nr_mode(kind), sr) as f32 * 1000.0 / sr
}

use crate::modules::*;

/// Listening aid: plays one band of the EQ or the multiband alone. Lives only in memory,
/// never in settings or presets, and reaches the DSP through `ChainState::to_dsp`; the
/// editing session (`session::Session`) decides which band and checks it exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Solo {
    pub eq: Option<usize>,
    pub mb: Option<usize>,
}


fn unknown_module(id: &str) -> String {
    format!("Неизвестный модуль «{id}»")
}

/// Rebuilds one module from its own values through `set`, so whatever a file or the UI sent
/// ends up in range. Keys that do not pass are reported, not dropped silently.
fn restore<T: ModuleState>(src: &T, id: &str, rejected: &mut Vec<String>) -> T {
    let mut out = T::default();
    out.set_enabled(src.enabled());
    let Ok(Value::Object(obj)) = serde_json::to_value(src) else {
        rejected.push(format!("{id}: не удалось прочитать параметры"));
        return out;
    };
    let first = T::FIRST_KEYS.iter().filter_map(|k| obj.get_key_value(*k));
    let rest = obj.iter().filter(|(k, _)| !T::FIRST_KEYS.contains(&k.as_str()));
    for (k, v) in first.chain(rest) {
        if k == "enabled" {
            continue;
        }
        if let Err(e) = out.set(k, v, &format!("{id}.{k}")) {
            rejected.push(e);
        }
    }
    out
}

/// One field of a stored chain: missing → default; one that does not parse (a wrong type, an
/// unknown mode) → default too, and it is reported.
fn lenient<T: Default + serde::de::DeserializeOwned>(obj: &Map<String, Value>, key: &str, rejected: &mut Vec<String>) -> T {
    match obj.get(key) {
        None => T::default(),
        Some(v) => T::deserialize(v).unwrap_or_else(|e| {
            rejected.push(format!("{key}: сброшен к значениям по умолчанию ({e})"));
            T::default()
        }),
    }
}

/// The chain registry: every module listed once with its id and DSP stage.
/// Field name = module id = what the UI, presets and settings.json use.
macro_rules! registry {
    ($($id:ident: $t:ty => $stage:ident),* $(,)?) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct ChainState {
            $(pub $id: $t,)*
            /// EQ и де-эссер после компрессии (как в эфирных стойках), а не до неё.
            pub post_tone: bool,
        }

        /// Every module id with the DSP stage it drives.
        pub const MODULES: &[(&str, Stage)] = &[$((stringify!($id), Stage::$stage)),*];

        /// (module id, ranges of its plain numeric parameters).
        pub fn module_ranges() -> Vec<(&'static str, Vec<(&'static str, f32, f32)>)> {
            vec![$((stringify!($id), <$t as ModuleState>::ranges())),*]
        }

        impl ChainState {
            pub fn enabled(&self, id: &str) -> Result<bool, String> {
                $(if id == stringify!($id) { return Ok(self.$id.enabled()); })*
                Err(unknown_module(id))
            }

            pub fn set_enabled(&mut self, id: &str, on: bool) -> Result<(), String> {
                $(if id == stringify!($id) { self.$id.set_enabled(on); return Ok(()); })*
                Err(unknown_module(id))
            }

            /// One validated parameter. Errors leave the module as it was.
            pub fn set_param(&mut self, id: &str, key: &str, v: &Value) -> Result<(), String> {
                $(if id == stringify!($id) { return self.$id.set(key, v, &format!("{id}.{key}")); })*
                Err(unknown_module(id))
            }

            /// A module's parameters without `enabled` (what a module preset stores).
            pub fn module_values(&self, id: &str) -> Result<Value, String> {
                let v = None
                    $(.or_else(|| (id == stringify!($id)).then(|| serde_json::to_value(&self.$id))))*
                    .ok_or_else(|| unknown_module(id))?;
                let mut v = v.map_err(|e| e.to_string())?;
                if let Some(obj) = v.as_object_mut() {
                    obj.remove("enabled");
                }
                Ok(v)
            }

            /// Reads a stored chain module by module: a module that does not parse falls back to
            /// its defaults and is reported, the others are kept. Values are not validated here:
            /// run [`Self::sanitize`] next.
            pub fn from_map_lenient(obj: &Map<String, Value>) -> (Self, Vec<String>) {
                let mut rejected = Vec::new();
                let out = Self {
                    $($id: lenient(obj, stringify!($id), &mut rejected),)*
                    post_tone: lenient(obj, "post_tone", &mut rejected),
                };
                (out, rejected)
            }

            /// The same chain with every value validated and clamped, plus what did not pass
            /// (those keys fall back to defaults). Key order inside a module does not matter.
            pub fn sanitize(&self) -> (Self, Vec<String>) {
                let mut rejected = Vec::new();
                let out = Self {
                    $($id: restore(&self.$id, stringify!($id), &mut rejected),)*
                    post_tone: self.post_tone,
                };
                (out, rejected)
            }

            fn bypass(&self) -> [bool; STAGES] {
                let mut b = [true; STAGES];
                $(b[Stage::$stage as usize] = !self.$id.enabled();)*
                b
            }
        }
    };
}

registry! {
    gate: Gate => Gate,
    nr: Nr => Denoise,
    hpf: Hpf => HighPass,
    mic: MicState => Mic,
    breath: BreathState => Breath,
    lev: Lev => Leveler,
    res: Res => Resonance,
    refeq: RefEqState => Match,
    deess: Deess => DeEsser,
    eq: Eq => Eq,
    deq: DeqState => DynEq,
    comp: Comp => Compressor,
    mb: Mb => Multiband,
    ny: NyState => Parallel,
    chest: ChestState => Chest,
    clar: ClarState => Clarity,
    exc: Exc => Exciter,
    msat: MSatState => MultiSat,
    sat: Sat => Saturation,
    lim: Lim => Limiter,
}

/// Module ids in registry order (how settings and presets list them; the sound runs in
/// [`ChainState::processing_order`]).
pub fn module_ids() -> impl Iterator<Item = &'static str> {
    MODULES.iter().map(|(id, _)| *id)
}

pub fn is_module(id: &str) -> bool {
    MODULES.iter().any(|(m, _)| *m == id)
}

impl ChainState {
    /// Module ids in the order the sound goes through them for this chain's order switches.
    pub fn processing_order(&self) -> Vec<&'static str> {
        stage_order(self.post_tone, self.nr.post)
            .iter()
            .filter_map(|st| MODULES.iter().find(|(_, s)| s == st).map(|(id, _)| *id))
            .collect()
    }

    /// The delay module `id` adds at `sample_rate`, ms; 0 while it is off.
    pub fn latency_ms(&self, id: &str, sample_rate: f32) -> f32 {
        if !self.enabled(id).unwrap_or(false) {
            return 0.0;
        }
        match id {
            "nr" => nr_latency_ms(self.nr.mode, sample_rate),
            "lim" => Lookahead::nearest(self.lim.look).ms(),
            _ => 0.0,
        }
    }

    pub fn set_eq_band(&mut self, index: usize, f: f32, g: f32, q: f32) -> Result<(), String> {
        self.eq.set_band(index, f, g, q)
    }

    /// Applies a module preset (all its keys) and turns the module on. All or nothing.
    pub fn apply_values(&mut self, id: &str, values: &Value) -> Result<(), String> {
        let obj = values.as_object().ok_or_else(|| format!("{id}: ожидается объект с параметрами"))?;
        let mut next = self.clone();
        let count = obj.get_key_value("count");
        for (k, v) in count.into_iter().chain(obj.iter().filter(|(k, _)| *k != "count")) {
            if k != "enabled" {
                next.set_param(id, k, v)?;
            }
        }
        next.set_enabled(id, true)?;
        *self = next;
        Ok(())
    }

    /// What the audio thread runs: UI units become DSP units here and only here.
    pub fn to_dsp(&self, solo: Solo) -> ChainParams {
        let base = ChainParams::default();
        let b = &self.eq.bands;
        let band = |i: usize| EqBand { freq_hz: b[i].f, gain_db: b[i].g, q: b[i].q };
        let mb_band = |s: &MbBandState| MbBand {
            enabled: s.on,
            threshold_db: s.thr,
            ratio: s.ratio,
            attack_ms: s.att,
            release_ms: s.rel,
            makeup_db: s.makeup,
        };
        ChainParams {
            input_gain_db: 0.0,
            output_gain_db: 0.0,
            gate: GateParams {
                threshold_db: self.gate.thr,
                range_db: -self.gate.range,
                attack_ms: self.gate.att,
                hold_ms: self.gate.hold,
                release_ms: self.gate.rel,
                hysteresis_db: base.gate.hysteresis_db,
                auto_threshold: self.gate.auto,
                auto_margin_db: self.gate.margin,
            },
            denoise: DenoiseParams {
                amount: self.nr.amt,
                sensitivity_db: 3.0 + self.nr.sens / 100.0 * 21.0,
                mode: nr_mode(self.nr.mode),
            },
            denoise_ai: self.nr.ai,
            high_pass: HighPassParams {
                freq_hz: self.hpf.freq,
                slope: match self.hpf.slope {
                    12 => Slope::Db12,
                    24 => Slope::Db24,
                    _ => Slope::Db18,
                },
            },
            de_esser: DeEsserParams {
                freq_hz: self.deess.freq,
                threshold_db: self.deess.thr,
                range_db: -self.deess.range,
                width_oct: self.deess.width,
                shape: DeEssShape::Bell,
                attack_ms: self.deess.att,
                release_ms: self.deess.rel,
                detect: match self.deess.det {
                    DeessDet::Level => DeEssDetect::Level,
                    DeessDet::Ratio => DeEssDetect::Ratio,
                },
                ratio_db: self.deess.share,
                auto_freq: self.deess.auto,
            },
            eq: EqParams {
                bands: [band(0), band(1), band(2), band(3)],
                enabled: [b[0].on, b[1].on, b[2].on, b[3].on],
                solo: solo.eq,
            },
            multiband: MultibandParams {
                bands: (self.mb.count as usize).clamp(MB_MIN_BANDS, MB_MAX_BANDS),
                crossovers_hz: self.mb.xo,
                band: std::array::from_fn(|i| mb_band(&self.mb.bands[i])),
                mix: self.mb.mix / 100.0,
                output_db: self.mb.out,
                detector: match self.mb.det {
                    MbDet::Peak => MbDetector::Peak,
                    MbDet::Rms => MbDetector::Rms,
                },
                solo: solo.mb,
                link: self.mb.link,
                upward_db: self.mb.up,
                upward_threshold_db: self.mb.upthr,
                upward_gate_db: self.mb.upgate,
            },
            compressor: CompressorParams {
                threshold_db: self.comp.thr,
                ratio: self.comp.ratio,
                knee_db: self.comp.knee,
                attack_ms: self.comp.att,
                release_ms: self.comp.rel,
                makeup_db: self.comp.makeup,
                mix: self.comp.mix / 100.0,
            },
            compressor_options: CompressorOptions {
                auto_release: self.comp.autorel,
                sidechain_hpf_hz: if self.comp.schpf < 20.0 { 0.0 } else { self.comp.schpf },
            },
            saturation: SaturationParams {
                mode: sat_mode(self.sat.mode),
                drive: self.sat.drive,
                tone: self.sat.tone / 100.0,
                mix: self.sat.mix / 100.0,
            },
            limiter: LimiterParams {
                ceiling_db: self.lim.ceil,
                release_ms: self.lim.rel,
                lookahead: Lookahead::nearest(self.lim.look),
            },
            limiter_options: LimiterOptions { true_peak: self.lim.tp, hold_ms: self.lim.hold, soft_clip: self.lim.clip },
            breath: BreathParams { amount_db: self.breath.amt / 100.0 * BREATH_MAX_DB, sensitivity: self.breath.sens / 100.0 },
            leveler: LevelerParams {
                target_db: self.lev.target,
                range_db: self.lev.range,
                speed: self.lev.speed / 100.0,
                floor_db: self.lev.floor,
            },
            resonance: ResonanceParams {
                depth_db: self.res.depth,
                sensitivity: self.res.sens / 100.0,
                speed: self.res.speed / 100.0,
                bands: std::array::from_fn(|i| {
                    let s = &self.res.bands[i];
                    ResBand { enabled: s.on, freq_hz: s.f, q: s.q }
                }),
                auto: self.res.auto,
            },
            exciter: ExciterParams {
                freq_hz: self.exc.freq,
                drive: self.exc.drive / 100.0,
                mix: self.exc.mix / 100.0,
                mode: match self.exc.mode {
                    ExcKind::Tube => ExciterMode::Tube,
                    ExcKind::Tape => ExciterMode::Tape,
                },
            },
            mic: MicFixParams {
                model: MicModel::from_id(&self.mic.model).unwrap_or_default(),
                room: Room::from_id(&self.mic.room).unwrap_or_default(),
                strength: self.mic.strength,
                proximity: self.mic.proximity,
            },
            parallel: ParallelParams { drive: self.ny.drive, blend: self.ny.blend, tone: self.ny.tone, speed: self.ny.speed },
            clarity: ClarityParams { amount: self.clar.amt, focus_hz: self.clar.focus },
            chest: ChestParams { amount: self.chest.amt, freq_hz: self.chest.freq, tighten: self.chest.tight },
            dyn_eq: DynEqParams {
                bands: std::array::from_fn(|i| {
                    let s = &self.deq.bands[i];
                    DynBand { on: s.on, freq_hz: s.f, q: s.q, thr_db: s.thr, range_db: s.range, att_ms: s.att, rel_ms: s.rel }
                }),
            },
            match_eq: MatchEqParams { gains_db: self.refeq.gains, amount: self.refeq.amt },
            multi_sat: MultiSatParams {
                mode: sat_mode(self.msat.mode),
                lo_xo_hz: self.msat.lo,
                hi_xo_hz: self.msat.hi,
                drive_lo: self.msat.dlo,
                drive_mid: self.msat.dmid,
                drive_hi: self.msat.dhi,
                mix: self.msat.mix,
            },
            tone_after_dynamics: self.post_tone,
            denoise_after_dynamics: self.nr.post,
            bypass: self.bypass(),
        }
    }
}

fn sat_mode(k: SatKind) -> SatMode {
    match k {
        SatKind::Tape => SatMode::Tape,
        SatKind::Tube => SatMode::Tube,
        SatKind::Hard => SatMode::Hard,
    }
}
