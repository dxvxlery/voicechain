pub mod breath;
pub mod chain;
pub mod chest;
pub mod clarity;
pub mod compressor;
mod deepfilter;
pub mod deesser;
pub mod denoise;
pub mod dyneq;
pub mod eq;
pub mod exciter;
pub mod gate;
pub mod highpass;
pub mod leveler;
pub mod limiter;
pub mod matcheq;
pub mod meter;
pub mod micfix;
pub mod msat;
pub mod multiband;
mod neural;
pub mod oversample;
pub mod parallel;
pub mod resonance;
pub mod saturation;
mod spectral;
mod spsc;
pub mod svf;
pub mod util;

pub use breath::{speech_gap_db, Breath, BreathParams};
pub use chain::{stage_order, Chain, ChainParams, Slot, Stage};
pub use chest::{Chest, ChestParams, CHEST_MAX_TIGHTEN_DB};
pub use clarity::{Clarity, ClarityParams, CLARITY_FOCUS_HZ, CLARITY_MAX_BOOST_DB};
pub use compressor::{Compressor, CompressorOptions, CompressorParams};
pub use deesser::{octaves_to_q, DeEssDetect, DeEssShape, DeEsser, DeEsserParams, DEESS_MAX_OCT, DEESS_MIN_OCT};
pub use dyneq::{DynBand, DynEq, DynEqParams, DYNEQ_BANDS};
pub use denoise::{denoise_latency_samples, Denoise, DenoiseParams, NrMode, NR_BANDS};
pub use eq::{EqBand, EqKind, EqParams, Equalizer, EQ_KINDS};
pub use exciter::{Exciter, ExciterMode, ExciterParams};
pub use gate::{Gate, GateParams};
pub use highpass::{HighPass, HighPassParams, Slope};
pub use leveler::{Leveler, LevelerParams};
pub use limiter::{Limiter, LimiterOptions, LimiterParams, Lookahead, MAX_HOLD_MS, MAX_LOOKAHEAD_MS};
pub use matcheq::{match_centres, MatchEq, MatchEqParams, MATCH_BANDS, MATCH_MAX_DB};
pub use meter::{AtomicF32, Meters};
pub use micfix::{MicFix, MicFixParams, MicModel, Room};
pub use msat::{MultiSat, MultiSatParams, MSAT_BANDS, MSAT_COLOR_FLOOR_DB, MSAT_HI_XO_MAX, MSAT_HI_XO_MIN, MSAT_LO_XO_MAX, MSAT_LO_XO_MIN};
pub use multiband::{default_crossovers, MbBand, MbDetector, Multiband, MultibandParams, MB_MAX_BANDS, MB_MAX_UPWARD_DB, MB_MIN_BANDS};
pub use parallel::{Parallel, ParallelParams};
pub use resonance::{ResBand, Resonance, ResonanceParams, DEFAULT_RES_FREQS, RES_BANDS};
pub use saturation::{SatMode, Saturation, SaturationParams};

pub const STAGES: usize = 20;

pub trait Module {
    type Params: Copy;

    fn set_sample_rate(&mut self, sample_rate: f32);
    fn set_params(&mut self, params: &Self::Params);
    fn params(&self) -> Self::Params;
    fn reset(&mut self);
    fn process(&mut self, buf: &mut [f32]);

    fn latency_samples(&self) -> usize {
        0
    }

    fn gain_reduction_db(&self) -> f32 {
        0.0
    }
}
