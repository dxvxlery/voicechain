use std::sync::Arc;

use crate::breath::{Breath, BreathParams};
use crate::chest::{Chest, ChestParams};
use crate::clarity::{Clarity, ClarityParams};
use crate::compressor::{Compressor, CompressorOptions, CompressorParams};
use crate::deesser::{DeEsser, DeEsserParams};
use crate::denoise::{Denoise, DenoiseParams};
use crate::dyneq::{DynEq, DynEqParams};
use crate::matcheq::{MatchEq, MatchEqParams};
use crate::msat::{MultiSat, MultiSatParams};
use crate::eq::{EqParams, Equalizer};
use crate::exciter::{Exciter, ExciterParams};
use crate::gate::{Gate, GateParams};
use crate::highpass::{HighPass, HighPassParams};
use crate::leveler::{Leveler, LevelerParams};
use crate::limiter::{Limiter, LimiterOptions, LimiterParams};
use crate::meter::Meters;
use crate::micfix::{MicFix, MicFixParams};
use crate::multiband::{Multiband, MultibandParams};
use crate::parallel::{Parallel, ParallelParams};
use crate::resonance::{Resonance, ResonanceParams};
use crate::saturation::{Saturation, SaturationParams};
use crate::util::{clamp_or, db_to_lin, Smoother};
use crate::{Module, STAGES};

const FADE_MS: f32 = 10.0;
const GAIN_GLIDE_MS: f32 = 20.0;
const SLOT_CHUNK: usize = 256;
/// Covers the longest module latency: the denoiser's neural mode (55 ms at 48 kHz); the studio
/// mode is one 1024-sample frame (~23 ms at 44.1 kHz), the limiter's look-ahead 7 ms.
const MAX_COMPENSATION_MS: f32 = 64.0;
const INPUT_CLAMP: f32 = 16.0;
/// Order switch: fade out, swap, fade back in — each half this long.
const ORDER_FADE_MS: f32 = 5.0;
/// Switching a module with latency on or off changes the path length: fade out, switch,
/// fade back in — each half this long.
const LATENCY_FADE_MS: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Gate = 0,
    Denoise = 1,
    HighPass = 2,
    DeEsser = 3,
    Eq = 4,
    Compressor = 5,
    Saturation = 6,
    Limiter = 7,
    Multiband = 8,
    Breath = 9,
    Leveler = 10,
    Resonance = 11,
    Exciter = 12,
    Mic = 13,
    Parallel = 14,
    Clarity = 15,
    Chest = 16,
    DynEq = 17,
    Match = 18,
    MultiSat = 19,
}

impl Stage {
    pub const ALL: [Stage; STAGES] = [
        Stage::Gate,
        Stage::Denoise,
        Stage::HighPass,
        Stage::DeEsser,
        Stage::Eq,
        Stage::Compressor,
        Stage::Saturation,
        Stage::Limiter,
        Stage::Multiband,
        Stage::Breath,
        Stage::Leveler,
        Stage::Resonance,
        Stage::Exciter,
        Stage::Mic,
        Stage::Parallel,
        Stage::Clarity,
        Stage::Chest,
        Stage::DynEq,
        Stage::Match,
        Stage::MultiSat,
    ];
}

/// The order the stages run in, for the two order switches of [`ChainParams`]. The limiter is
/// always last (the output gain sits right before it). The window draws its rack from this
/// same list, so what is shown is what is heard.
pub fn stage_order(tone_after_dynamics: bool, denoise_after_dynamics: bool) -> [Stage; STAGES] {
    use Stage::*;
    let mut out = [Limiter; STAGES];
    let mut n = 0;
    let mut put = |list: &[Stage]| {
        for &s in list {
            out[n] = s;
            n += 1;
        }
    };
    // Denoise must see ungated pauses, otherwise it learns the gated floor as noise.
    put(&[HighPass, Mic]);
    if !denoise_after_dynamics {
        put(&[Denoise]);
    }
    put(&[Gate, Breath, Leveler, Resonance]);
    if !tone_after_dynamics {
        put(&[DeEsser, Match, Eq, DynEq]);
    }
    put(&[Compressor, Multiband, Parallel]);
    if tone_after_dynamics {
        put(&[Match, Eq, DynEq, DeEsser]);
    }
    put(&[Chest, Clarity, Exciter, MultiSat]);
    if denoise_after_dynamics {
        put(&[Denoise]);
    }
    put(&[Saturation, Limiter]);
    debug_assert_eq!(n, STAGES);
    out
}

/// `output_gain_db` sits before the limiter so the ceiling still holds.
/// `tone_after_dynamics` moves the EQ and the de-esser after the compressors (EQ → de-esser
/// right before the exciter), as broadcast racks do, so the compression does not even out
/// the tonal shaping and the de-esser catches what the EQ and compression brightened.
/// `denoise_after_dynamics` moves the noise reduction after the compressors and the exciter
/// (right before saturation and the limiter), as in an Audition rack: it then removes the
/// room noise the compression lifted in the pauses. The gate still runs early, so keep it
/// off in this mode or the denoiser learns the gated floor.
/// The multiband compressor, breath control, leveler, resonance suppressor and exciter
/// as well as mic compensation, parallel compression, consonant clarity, chest, the dynamic EQ
/// the reference match EQ and the multiband saturation are bypassed by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainParams {
    pub input_gain_db: f32,
    pub output_gain_db: f32,
    pub gate: GateParams,
    pub denoise: DenoiseParams,
    /// How much deeper the neural hint may cut, 0–100 % (0: the classic denoiser alone).
    pub denoise_ai: f32,
    pub high_pass: HighPassParams,
    pub de_esser: DeEsserParams,
    pub eq: EqParams,
    pub compressor: CompressorParams,
    /// Detector options of the main compressor (kept apart so `CompressorParams` literals stay valid).
    pub compressor_options: CompressorOptions,
    pub multiband: MultibandParams,
    pub saturation: SaturationParams,
    pub limiter: LimiterParams,
    pub limiter_options: LimiterOptions,
    pub breath: BreathParams,
    pub leveler: LevelerParams,
    pub resonance: ResonanceParams,
    pub exciter: ExciterParams,
    pub mic: MicFixParams,
    pub parallel: ParallelParams,
    pub clarity: ClarityParams,
    pub chest: ChestParams,
    pub dyn_eq: DynEqParams,
    /// Curve from a reference recording (`analysis::match_curve`), applied before the EQ.
    pub match_eq: MatchEqParams,
    pub multi_sat: MultiSatParams,
    pub tone_after_dynamics: bool,
    pub denoise_after_dynamics: bool,
    pub bypass: [bool; STAGES],
}

impl Default for ChainParams {
    fn default() -> Self {
        let mut bypass = [false; STAGES];
        for s in [Stage::Multiband, Stage::Breath, Stage::Leveler, Stage::Resonance, Stage::Exciter, Stage::Mic, Stage::Parallel, Stage::Clarity, Stage::Chest, Stage::DynEq, Stage::Match, Stage::MultiSat] {
            bypass[s as usize] = true;
        }
        Self {
            input_gain_db: 0.0,
            output_gain_db: 0.0,
            gate: GateParams::default(),
            denoise: DenoiseParams::default(),
            denoise_ai: 0.0,
            high_pass: HighPassParams::default(),
            de_esser: DeEsserParams::default(),
            eq: EqParams::default(),
            compressor: CompressorParams::default(),
            compressor_options: CompressorOptions::default(),
            multiband: MultibandParams::default(),
            saturation: SaturationParams::default(),
            limiter: LimiterParams::default(),
            limiter_options: LimiterOptions::default(),
            breath: BreathParams::default(),
            leveler: LevelerParams::default(),
            resonance: ResonanceParams::default(),
            exciter: ExciterParams::default(),
            mic: MicFixParams::default(),
            parallel: ParallelParams::default(),
            clarity: ClarityParams::default(),
            chest: ChestParams::default(),
            dyn_eq: DynEqParams::default(),
            match_eq: MatchEqParams::default(),
            multi_sat: MultiSatParams::default(),
            tone_after_dynamics: false,
            denoise_after_dynamics: false,
            bypass,
        }
    }
}

/// Wraps a module with a click-free bypass.
///
/// A module without latency crossfades between its output and the dry signal. A module with
/// latency (the look-ahead limiter) leaves the path entirely while bypassed, so the delay goes
/// with it: the switch dips the level to silence, changes the path, and fades back in. A ring
/// always keeps the last input, so a module switched back on starts primed with it.
pub struct Slot<M: Module> {
    module: M,
    mix: f32,
    target: f32,
    step: f32,
    /// Level of the dip that hides a path-length change (1.0 = no dip).
    dip: f32,
    dip_step: f32,
    stale: bool,
    scratch: Vec<f32>,
    delay: Vec<f32>,
    delay_len: usize,
    delay_pos: usize,
}

impl<M: Module> Slot<M> {
    fn new(module: M, sample_rate: f32) -> Self {
        let mut s = Self {
            module,
            mix: 1.0,
            target: 1.0,
            step: 1.0,
            dip: 1.0,
            dip_step: 1.0,
            stale: false,
            scratch: vec![0.0; SLOT_CHUNK],
            delay: Vec::new(),
            delay_len: 0,
            delay_pos: 0,
        };
        s.set_sample_rate(sample_rate);
        s
    }

    fn remember(&mut self, chunk: &[f32]) {
        let len = self.delay_len;
        if len == 0 {
            return;
        }
        for &x in chunk {
            self.delay[self.delay_pos] = x;
            self.delay_pos += 1;
            if self.delay_pos == len {
                self.delay_pos = 0;
            }
        }
    }

    fn delay_in_place(&mut self, chunk: &mut [f32]) {
        let len = self.delay_len;
        if len == 0 {
            return;
        }
        for x in chunk.iter_mut() {
            let out = self.delay[self.delay_pos];
            self.delay[self.delay_pos] = *x;
            self.delay_pos += 1;
            if self.delay_pos == len {
                self.delay_pos = 0;
            }
            *x = out;
        }
    }

    fn prime(&mut self) {
        let len = self.delay_len;
        if len == 0 {
            return;
        }
        let mut tmp = std::mem::take(&mut self.scratch);
        let mut done = 0;
        while done < len {
            let n = (len - done).min(tmp.len());
            for (k, v) in tmp[..n].iter_mut().enumerate() {
                *v = self.delay[(self.delay_pos + done + k) % len];
            }
            self.module.process(&mut tmp[..n]);
            done += n;
        }
        self.scratch = tmp;
    }

    fn sync_delay(&mut self) {
        let len = self.module.latency_samples().min(self.delay.len());
        if len != self.delay_len {
            self.delay_len = len;
            self.delay_pos = 0;
            self.delay.iter_mut().for_each(|v| *v = 0.0);
        }
    }

    pub fn module(&self) -> &M {
        &self.module
    }

    pub fn module_mut(&mut self) -> &mut M {
        &mut self.module
    }

    pub fn set_bypass(&mut self, bypass: bool) {
        self.target = if bypass { 0.0 } else { 1.0 };
    }

    pub fn is_bypassed(&self) -> bool {
        self.target == 0.0
    }

    /// The delay this slot adds right now: the module's latency while it is in the path, else 0.
    pub fn latency_samples(&self) -> usize {
        if self.mix == 1.0 {
            self.module.latency_samples()
        } else {
            0
        }
    }

    pub fn gain_reduction_db(&self) -> f32 {
        if self.mix == 0.0 {
            0.0
        } else {
            self.module.gain_reduction_db() * self.mix
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.module.set_sample_rate(sample_rate);
        self.step = 1.0 / (FADE_MS * 0.001 * sample_rate).max(1.0);
        self.dip_step = 1.0 / (LATENCY_FADE_MS * 0.001 * sample_rate).max(1.0);
        self.delay = vec![0.0; (MAX_COMPENSATION_MS * 0.001 * sample_rate).ceil() as usize + 1];
        self.delay_len = usize::MAX;
        self.sync_delay();
    }

    fn reset(&mut self) {
        self.module.reset();
        self.mix = self.target;
        self.dip = 1.0;
        self.stale = self.target == 0.0;
        self.delay_len = usize::MAX;
        self.sync_delay();
    }

    fn process(&mut self, buf: &mut [f32]) {
        self.sync_delay();
        if self.delay_len > 0 || self.dip < 1.0 {
            self.process_with_latency(buf);
            return;
        }
        for chunk in buf.chunks_mut(SLOT_CHUNK) {
            if self.mix == self.target {
                if self.target == 1.0 {
                    self.remember(chunk);
                    self.module.process(chunk);
                } else {
                    self.delay_in_place(chunk);
                    self.stale = true;
                }
                continue;
            }
            if self.stale {
                self.module.reset();
                self.prime();
                self.stale = false;
            }
            let n = chunk.len();
            let mut dry = std::mem::take(&mut self.scratch);
            dry[..n].copy_from_slice(chunk);
            self.delay_in_place(&mut dry[..n]);
            self.module.process(chunk);
            for (y, &d) in chunk.iter_mut().zip(dry[..n].iter()) {
                self.mix = if self.target > self.mix {
                    (self.mix + self.step).min(1.0)
                } else {
                    (self.mix - self.step).max(0.0)
                };
                *y = d + (*y - d) * self.mix;
            }
            self.scratch = dry;
        }
    }

    /// Runs the current path: the module (input remembered for priming) or straight through.
    fn run_path(&mut self, seg: &mut [f32]) {
        self.remember(seg);
        if self.mix == 1.0 {
            self.module.process(seg);
        } else {
            self.stale = true;
        }
    }

    fn process_with_latency(&mut self, buf: &mut [f32]) {
        if self.mix != 0.0 && self.mix != 1.0 {
            // A crossfade was running when the module got its latency: finish it at once.
            self.mix = self.target;
        }
        let mut i = 0;
        while i < buf.len() {
            if self.mix == self.target && self.dip == 1.0 {
                for seg in buf[i..].chunks_mut(SLOT_CHUNK) {
                    self.run_path(seg);
                }
                return;
            }
            if self.mix != self.target && self.dip == 0.0 {
                self.mix = self.target;
                if self.mix == 1.0 && self.stale {
                    self.module.reset();
                    self.prime();
                    self.stale = false;
                }
            }
            let fading_out = self.mix != self.target;
            let left = if fading_out { self.dip } else { 1.0 - self.dip };
            let n = ((left / self.dip_step).ceil() as usize).clamp(1, SLOT_CHUNK).min(buf.len() - i);
            let seg = &mut buf[i..i + n];
            self.run_path(seg);
            for x in seg.iter_mut() {
                self.dip = if fading_out { (self.dip - self.dip_step).max(0.0) } else { (self.dip + self.dip_step).min(1.0) };
                *x *= self.dip;
            }
            i += n;
        }
    }
}

/// Every slot of the chain, listed once: the per-stage plumbing below is generated from it.
/// `gain_reduction_db` and `is_bypassed` match on `Stage`, so a stage left out does not compile.
macro_rules! slots {
    ($($field:ident => $stage:ident),* $(,)?) => {
        impl Chain {
            fn slots_set_sample_rate(&mut self, sample_rate: f32) {
                $(self.$field.set_sample_rate(sample_rate);)*
            }

            fn slots_set_params(&mut self, p: &ChainParams) {
                $(
                    self.$field.module.set_params(&p.$field);
                    self.$field.set_bypass(p.bypass[Stage::$stage as usize]);
                )*
            }

            fn slots_reset(&mut self) {
                $(self.$field.reset();)*
            }

            fn process_stage(&mut self, stage: Stage, buf: &mut [f32]) {
                match stage {
                    $(Stage::$stage => self.$field.process(buf),)*
                }
            }

            /// The delay one stage adds right now, samples (0 while it is bypassed).
            pub fn stage_latency_samples(&self, stage: Stage) -> usize {
                match stage {
                    $(Stage::$stage => self.$field.latency_samples(),)*
                }
            }

            fn slots_latency(&self) -> usize {
                0 $(+ self.$field.latency_samples())*
            }

            pub fn gain_reduction_db(&self, stage: Stage) -> f32 {
                match stage {
                    $(Stage::$stage => self.$field.gain_reduction_db(),)*
                }
            }

            /// Where the stage is heading (a bypass fades for a few ms).
            pub fn is_bypassed(&self, stage: Stage) -> bool {
                match stage {
                    $(Stage::$stage => self.$field.is_bypassed(),)*
                }
            }
        }
    };
}

slots! {
    gate => Gate,
    denoise => Denoise,
    high_pass => HighPass,
    de_esser => DeEsser,
    eq => Eq,
    compressor => Compressor,
    multiband => Multiband,
    saturation => Saturation,
    limiter => Limiter,
    breath => Breath,
    leveler => Leveler,
    resonance => Resonance,
    exciter => Exciter,
    mic => Mic,
    parallel => Parallel,
    clarity => Clarity,
    chest => Chest,
    dyn_eq => DynEq,
    match_eq => Match,
    multi_sat => MultiSat,
}

pub struct Chain {
    sample_rate: f32,
    params: ChainParams,
    input_gain: Smoother,
    output_gain: Smoother,
    pub gate: Slot<Gate>,
    pub denoise: Slot<Denoise>,
    pub high_pass: Slot<HighPass>,
    pub de_esser: Slot<DeEsser>,
    pub eq: Slot<Equalizer>,
    pub compressor: Slot<Compressor>,
    pub multiband: Slot<Multiband>,
    pub saturation: Slot<Saturation>,
    pub limiter: Slot<Limiter>,
    pub breath: Slot<Breath>,
    pub leveler: Slot<Leveler>,
    pub resonance: Slot<Resonance>,
    pub exciter: Slot<Exciter>,
    pub mic: Slot<MicFix>,
    pub parallel: Slot<Parallel>,
    pub clarity: Slot<Clarity>,
    pub chest: Slot<Chest>,
    pub dyn_eq: Slot<DynEq>,
    pub match_eq: Slot<MatchEq>,
    pub multi_sat: Slot<MultiSat>,
    meters: Arc<Meters>,
    /// The order in use: (tone after dynamics, denoise after dynamics), and its stages.
    order_active: (bool, bool),
    order: [Stage; STAGES],
    order_gain: f32,
    order_step: f32,
}

impl Chain {
    pub fn new(sample_rate: f32) -> Self {
        let mut c = Self {
            sample_rate,
            params: ChainParams::default(),
            input_gain: Smoother::new(1.0),
            output_gain: Smoother::new(1.0),
            gate: Slot::new(Gate::new(sample_rate), sample_rate),
            denoise: Slot::new(Denoise::new(sample_rate), sample_rate),
            high_pass: Slot::new(HighPass::new(sample_rate), sample_rate),
            de_esser: Slot::new(DeEsser::new(sample_rate), sample_rate),
            eq: Slot::new(Equalizer::new(sample_rate), sample_rate),
            compressor: Slot::new(Compressor::new(sample_rate), sample_rate),
            multiband: Slot::new(Multiband::new(sample_rate), sample_rate),
            saturation: Slot::new(Saturation::new(sample_rate), sample_rate),
            limiter: Slot::new(Limiter::new(sample_rate), sample_rate),
            breath: Slot::new(Breath::new(sample_rate), sample_rate),
            leveler: Slot::new(Leveler::new(sample_rate), sample_rate),
            resonance: Slot::new(Resonance::new(sample_rate), sample_rate),
            exciter: Slot::new(Exciter::new(sample_rate), sample_rate),
            mic: Slot::new(MicFix::new(sample_rate), sample_rate),
            parallel: Slot::new(Parallel::new(sample_rate), sample_rate),
            clarity: Slot::new(Clarity::new(sample_rate), sample_rate),
            chest: Slot::new(Chest::new(sample_rate), sample_rate),
            dyn_eq: Slot::new(DynEq::new(sample_rate), sample_rate),
            match_eq: Slot::new(MatchEq::new(sample_rate), sample_rate),
            multi_sat: Slot::new(MultiSat::new(sample_rate), sample_rate),
            meters: Arc::new(Meters::default()),
            order_active: (false, false),
            order: stage_order(false, false),
            order_gain: 1.0,
            order_step: 1.0,
        };
        c.set_sample_rate(sample_rate);
        c
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.input_gain.set_time(GAIN_GLIDE_MS, sample_rate);
        self.output_gain.set_time(GAIN_GLIDE_MS, sample_rate);
        self.order_step = 1.0 / (ORDER_FADE_MS * 0.001 * sample_rate).max(1.0);
        self.slots_set_sample_rate(sample_rate);
        let p = self.params;
        self.set_params(&p);
        self.reset();
    }

    pub fn params(&self) -> &ChainParams {
        &self.params
    }

    pub fn set_params(&mut self, p: &ChainParams) {
        self.params = *p;
        self.input_gain.set_target(db_to_lin(clamp_or(p.input_gain_db, -24.0, 24.0, 0.0)));
        self.output_gain.set_target(db_to_lin(clamp_or(p.output_gain_db, -24.0, 24.0, 0.0)));
        self.slots_set_params(p);
        self.compressor.module.set_options(&p.compressor_options);
        self.limiter.module.set_options(&p.limiter_options);
        self.denoise.module.set_ai_amount(p.denoise_ai);
    }

    pub fn reset(&mut self) {
        self.input_gain.snap();
        self.output_gain.snap();
        self.set_order(self.wanted_order());
        self.order_gain = 1.0;
        self.slots_reset();
    }

    /// Whether the EQ and de-esser currently run after the compressors (follows the
    /// parameter after the short fade that hides the swap).
    pub fn tone_after_dynamics(&self) -> bool {
        self.order_active.0
    }

    /// Whether the noise reduction currently runs after the compressors.
    pub fn denoise_after_dynamics(&self) -> bool {
        self.order_active.1
    }

    fn set_order(&mut self, o: (bool, bool)) {
        self.order_active = o;
        self.order = stage_order(o.0, o.1);
    }

    fn wanted_order(&self) -> (bool, bool) {
        (self.params.tone_after_dynamics, self.params.denoise_after_dynamics)
    }

    /// The delay of the modules in the path right now. A bypassed module with latency is out
    /// of the path, so this drops when it is switched off (after the short dip that hides the
    /// change); read it after `process`.
    pub fn latency_samples(&self) -> usize {
        self.slots_latency()
    }

    pub fn meters(&self) -> Arc<Meters> {
        Arc::clone(&self.meters)
    }

    /// Output gain, plus the dip that hides an order switch: fade out, swap, fade back in.
    fn output_and_order_fade(&mut self, buf: &mut [f32]) {
        let want_order = self.wanted_order();
        let switching = self.order_active != want_order;
        if switching || self.order_gain < 1.0 {
            let want = if switching { 0.0 } else { 1.0 };
            for x in buf.iter_mut() {
                self.order_gain = if want > self.order_gain {
                    (self.order_gain + self.order_step).min(1.0)
                } else {
                    (self.order_gain - self.order_step).max(0.0)
                };
                *x *= self.output_gain.next() * self.order_gain;
            }
            if switching && self.order_gain == 0.0 {
                self.set_order(want_order);
            }
        } else {
            for x in buf.iter_mut() {
                *x *= self.output_gain.next();
            }
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        if buf.is_empty() {
            return;
        }
        for x in buf.iter_mut() {
            let v = if x.is_finite() { x.clamp(-INPUT_CLAMP, INPUT_CLAMP) } else { 0.0 };
            *x = v * self.input_gain.next();
        }

        let order = self.order;
        for stage in order {
            if stage == Stage::Limiter {
                self.output_and_order_fade(buf);
            }
            self.process_stage(stage, buf);
        }

        for stage in Stage::ALL {
            self.meters.gain_reduction_db[stage as usize].store(self.gain_reduction_db(stage));
        }
        let mb_mix = self.multiband.mix;
        let mb = self.multiband.module.band_gain_reduction_db();
        for (cell, gr) in self.meters.mb_gain_reduction_db.iter().zip(mb) {
            cell.store(gr * mb_mix);
        }
        let res_mix = self.resonance.mix;
        let res = self.resonance.module.band_gain_reduction_db();
        for (cell, gr) in self.meters.res_gain_reduction_db.iter().zip(res) {
            cell.store(gr * res_mix);
        }
    }
}
