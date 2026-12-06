// Мастер «Подбор под голос»: запись чтения → профиль голоса → цепочка под ответы опроса.
// Ничего не применяет сам: отдаёт отчёт и готовую цепочку, применяет интерфейс через set_chain.
// Сам подбор (план → цепочка) — в voicechain_chainstate::wizard, там же его тесты.

use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use voicechain_analysis::VoiceProfiler;
use voicechain_chainstate::wizard::{build_report, GoalsDto, VoiceReport};

use crate::{lk, AppState};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatusDto {
    seconds: f32,
    speech_seconds: f32,
    level_db: f32,
    noise_db: f32,
    clipped: bool,
}

fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        -120.0
    }
}

#[tauri::command]
pub fn voice_capture_start(state: State<'_, AppState>) -> Result<(), String> {
    let sr = state.audio.sample_rate().ok_or("Звук не запущен — сначала выбери микрофон")?;
    *lk(&state.audio.profiler) = Some(VoiceProfiler::new(sr));
    Ok(())
}

#[tauri::command]
pub fn voice_capture_status(state: State<'_, AppState>) -> Result<CaptureStatusDto, String> {
    let p = lk(&state.audio.profiler);
    let s = p.as_ref().ok_or("Запись не идёт")?.status();
    Ok(CaptureStatusDto {
        seconds: s.seconds,
        speech_seconds: s.speech_seconds,
        level_db: finite(s.level_db),
        noise_db: finite(s.noise_db),
        clipped: s.clipped,
    })
}

#[tauri::command]
pub fn voice_capture_cancel(state: State<'_, AppState>) {
    *lk(&state.audio.profiler) = None;
}

#[tauri::command]
pub async fn voice_capture_finish(app: AppHandle, goals: GoalsDto) -> Result<VoiceReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let profiler = lk(&state.audio.profiler).take().ok_or("Запись не идёт — начни заново")?;
        let profile = profiler.profile().map_err(str::to_string)?;
        let current = state.settings.get().chain;
        let report = build_report(&profile, &goals, current, profiler.sample_rate());
        if !report.rejected.is_empty() {
            return Err(format!("Подбор собрал неверную цепочку: {}", report.rejected.join("; ")));
        }
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}
