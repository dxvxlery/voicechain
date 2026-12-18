mod fft;
mod live_res;
mod loudness;
mod pitch;
pub mod plan;
pub mod profile;
pub mod reference;
mod spectrum;

pub use live_res::{LivePeak, LiveResonances};
pub use loudness::LoudnessMeter;
pub use plan::{plan, Accents, Fixes, Goals, Usage, VoicePlan};
pub use profile::{CaptureStatus, VoiceProfile, VoiceProfiler, VoiceType};
pub use reference::{decode_wav, match_centres, match_curve, reference_profile, MatchCurve, MATCH_BANDS, MATCH_LIMIT_DB};
pub use spectrum::SpectrumAnalyzer;

pub(crate) const FLOOR_DB: f32 = -120.0;

pub(crate) fn hann(len: usize) -> Vec<f32> {
    if len < 2 {
        return vec![1.0; len];
    }
    (0..len)
        .map(|i| {
            let x = i as f64 / len as f64;
            (0.5 - 0.5 * (2.0 * std::f64::consts::PI * x).cos()) as f32
        })
        .collect()
}
