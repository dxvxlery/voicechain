//! Voice capture for the wizard and «EQ как у образца»: the meters thread feeds the profiler,
//! these functions start it, read its status and turn the result into a report or a curve.
//! `finish`, `match_*` do real work: call them off the UI thread.

use std::sync::Mutex;

use serde_json::json;
use voicechain_analysis::{decode_wav, match_curve, reference_profile, VoiceProfile, VoiceProfiler};
use voicechain_chainstate::wizard::{build_report, GoalsDto, VoiceReport};

use super::{lk, Core, Event};

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureStatus {
    pub seconds: f32,
    pub speech_seconds: f32,
    pub level_db: f32,
    pub noise_db: f32,
    pub clipped: bool,
}

#[derive(Default)]
pub struct Voices {
    own: Mutex<Option<VoiceProfile>>,
    reference: Mutex<Option<VoiceProfile>>,
}

#[derive(Clone, Debug, Default)]
pub struct MatchStatus {
    pub own_ready: bool,
    pub reference_ready: bool,
    pub gains_db: Option<Vec<f32>>,
}

fn finite(x: f32) -> f32 {
    if x.is_finite() { x } else { -120.0 }
}

pub fn capture_start(core: &Core) -> Result<(), String> {
    let sr = core.audio.sample_rate().ok_or("Звук не запущен — сначала выбери микрофон")?;
    *lk(&core.audio.profiler) = Some(VoiceProfiler::new(sr));
    Ok(())
}

pub fn capture_status(core: &Core) -> Result<CaptureStatus, String> {
    let p = lk(&core.audio.profiler);
    let s = p.as_ref().ok_or("Запись не идёт")?.status();
    Ok(CaptureStatus {
        seconds: s.seconds,
        speech_seconds: s.speech_seconds,
        level_db: finite(s.level_db),
        noise_db: finite(s.noise_db),
        clipped: s.clipped,
    })
}

pub fn capture_cancel(core: &Core) {
    *lk(&core.audio.profiler) = None;
}

/// Ends the wizard's recording and builds the report for these goals.
pub fn capture_finish(core: &Core, goals: &GoalsDto) -> Result<VoiceReport, String> {
    let profiler = lk(&core.audio.profiler).take().ok_or("Запись не идёт — начни заново")?;
    let profile = profiler.profile().map_err(str::to_string)?;
    lk(&core.voices.own).replace(profile.clone());
    let current = core.chain();
    let report = build_report(&profile, goals, current, profiler.sample_rate());
    if !report.rejected.is_empty() {
        return Err(format!("Подбор собрал неверную цепочку: {}", report.rejected.join("; ")));
    }
    Ok(report)
}

fn apply_match(core: &Core) -> Result<MatchStatus, String> {
    let own = lk(&core.voices.own).clone();
    let reference = lk(&core.voices.reference).clone();
    let gains = match (&own, &reference) {
        (Some(o), Some(r)) => {
            let curve = match_curve(o, r);
            let gains = json!(curve.gains_db.to_vec());
            core.edit_chain(None, |c| {
                c.set_param("refeq", "gains", &gains)?;
                c.set_enabled("refeq", true)
            })?;
            core.events.push(Event::State);
            Some(curve.gains_db.to_vec())
        }
        _ => None,
    };
    Ok(MatchStatus { own_ready: own.is_some(), reference_ready: reference.is_some(), gains_db: gains })
}

/// Reads a WAV file as the reference voice; with the own voice recorded, applies the curve.
pub fn match_reference_file(core: &Core, path: &std::path::Path) -> Result<MatchStatus, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Не удалось открыть файл: {e}"))?;
    if meta.len() > 512 * 1024 * 1024 {
        return Err("Файл больше 512 МБ — возьми отрывок покороче".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    let (samples, rate) = decode_wav(&bytes)?;
    let profile = reference_profile(&samples, rate)?;
    lk(&core.voices.reference).replace(profile);
    apply_match(core)
}

/// Ends the recording of the own voice for the reference match.
pub fn match_own_finish(core: &Core) -> Result<MatchStatus, String> {
    let profiler = lk(&core.audio.profiler).take().ok_or("Запись не идёт — начни заново")?;
    let profile = profiler.profile().map_err(str::to_string)?;
    lk(&core.voices.own).replace(profile);
    apply_match(core)
}

pub fn match_status(core: &Core) -> MatchStatus {
    MatchStatus {
        own_ready: lk(&core.voices.own).is_some(),
        reference_ready: lk(&core.voices.reference).is_some(),
        gains_db: None,
    }
}
