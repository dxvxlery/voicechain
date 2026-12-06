//! «Подбор под голос»: профиль голоса + ответы опроса → готовая цепочка и отчёт для интерфейса.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use voicechain_analysis::{plan, Accents, Fixes, Goals, Usage, VoicePlan, VoiceProfile};
use voicechain_dsp::{MicFix, MicFixParams, MicModel, Module, Room};

use crate::chain::ChainState;

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AccentsDto {
    deep: bool,
    warm: bool,
    bright: bool,
    air: bool,
    dense: bool,
    natural: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct FixesDto {
    noise: bool,
    boom: bool,
    sibilance: bool,
    resonance: bool,
    level: bool,
    breath: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct GoalsDto {
    usage: String,
    accents: AccentsDto,
    fixes: FixesDto,
    strength: f32,
    mic: String,
    room: String,
}

impl Default for GoalsDto {
    fn default() -> Self {
        Self {
            usage: "radio".into(),
            accents: AccentsDto::default(),
            fixes: FixesDto::default(),
            strength: 0.7,
            mic: "none".into(),
            room: "neutral".into(),
        }
    }
}

impl GoalsDto {
    pub fn goals(&self) -> Goals {
        let a = self.accents;
        let f = self.fixes;
        Goals {
            usage: match self.usage.as_str() {
                "stream" => Usage::Stream,
                "podcast" => Usage::Podcast,
                "voiceover" => Usage::Voiceover,
                "vocal" => Usage::Vocal,
                "call" => Usage::Call,
                _ => Usage::Radio,
            },
            accents: Accents { deep: a.deep, warm: a.warm, bright: a.bright, air: a.air, dense: a.dense, natural: a.natural },
            fixes: Fixes {
                noise: f.noise,
                boom: f.boom,
                sibilance: f.sibilance,
                resonance: f.resonance,
                level: f.level,
                breath: f.breath,
            },
            strength: if self.strength.is_finite() { self.strength.clamp(0.0, 1.0) } else { 0.7 },
        }
    }

    pub fn mic(&self) -> MicFixParams {
        let model = MicModel::from_id(&self.mic).unwrap_or_default();
        // Динамики держат у самых губ — у них заметен эффект близости.
        let proximity = match model {
            MicModel::Sm7b | MicModel::Sm58 | MicModel::PodMic => 40.0,
            _ => 0.0,
        };
        MicFixParams { model, room: Room::from_id(&self.room).unwrap_or_default(), strength: 100.0, proximity }
    }
}

#[derive(Serialize)]
pub struct ResDto {
    f: f32,
    q: f32,
    prom: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceReport {
    voice_type: String,
    f0: f32,
    f0_low: f32,
    f0_high: f32,
    noise_db: f32,
    speech_db: f32,
    snr: f32,
    resonances: Vec<ResDto>,
    sibilance_hz: f32,
    breaths_per_min: f32,
    notes: Vec<String>,
    grid_hz: Vec<f32>,
    voice_db: Vec<f32>,
    target_db: Vec<f32>,
    predicted_db: Vec<f32>,
    pub chain: ChainState,
    /// What the plan tried to set and validation refused (empty unless the plan has a bug).
    #[serde(skip)]
    pub rejected: Vec<String>,
}

/// Plans a chain for the recorded voice and the questionnaire answers, starting from `current`.
pub fn build_report(profile: &VoiceProfile, dto: &GoalsDto, current: ChainState, sample_rate: u32) -> VoiceReport {
    let goals = dto.goals();
    let mic = dto.mic();
    let mic_on = mic.model != MicModel::None || mic.room != Room::Neutral;

    // План строим по голосу «после» компенсации микрофона, иначе EQ исправит то же второй раз.
    let mut corrected = profile.clone();
    if mic_on {
        let mut fix = MicFix::new(sample_rate as f32);
        fix.set_params(&mic);
        for (v, &f) in corrected.ltas_smooth_db.iter_mut().zip(&profile.grid_hz) {
            *v += fix.response_db(f);
        }
    }
    let p = plan(&corrected, &goals);
    let mut chain = current;
    let rejected = apply_plan(&mut chain, &p);
    chain.mic.enabled = mic_on;
    chain.mic.model = mic.model.id().into();
    chain.mic.room = mic.room.id().into();
    chain.mic.strength = mic.strength;
    chain.mic.proximity = mic.proximity;

    let mut notes = p.notes.clone();
    if mic_on {
        notes.insert(1, "Учёл микрофон и комнату: их окраску снимает модуль «Микрофон и комната», эквалайзер её не дублирует.".into());
    }
    VoiceReport {
        voice_type: profile.voice_type.name_ru().into(),
        f0: profile.f0_hz,
        f0_low: profile.f0_low_hz,
        f0_high: profile.f0_high_hz,
        noise_db: profile.noise_db,
        speech_db: profile.speech_db,
        snr: profile.speech_db - profile.noise_db,
        resonances: profile.resonances.iter().map(|r| ResDto { f: r.freq_hz, q: r.q, prom: r.prominence_db }).collect(),
        sibilance_hz: profile.sibilance_hz,
        breaths_per_min: profile.breaths_per_min,
        notes,
        grid_hz: profile.grid_hz.clone(),
        voice_db: profile.ltas_smooth_db.clone(),
        target_db: p.target_db.clone(),
        predicted_db: p.predicted_db.clone(),
        chain,
        rejected,
    }
}

/// Перенос плана в состояние через обычную валидацию `set_param`.
/// Возвращает то, что валидация не приняла (план с опечаткой в ключе виден сразу).
pub fn apply_plan(chain: &mut ChainState, p: &VoicePlan) -> Vec<String> {
    let mut rejected = Vec::new();
    let mut put = |chain: &mut ChainState, id: &str, key: &str, v: Value| {
        if let Err(e) = chain.set_param(id, key, &v) {
            rejected.push(e);
        }
    };
    for &(id, key, v) in &p.params {
        put(chain, id, key, json!(v));
    }
    let eq: Vec<Value> = p.eq.iter().map(|b| json!({ "f": b.f, "g": b.g, "q": b.q, "on": b.on })).collect();
    put(chain, "eq", "bands", Value::Array(eq));
    // `count` first: it resets the crossovers that the next line sets.
    put(chain, "mb", "count", json!(p.mb.bands.len()));
    put(chain, "mb", "xo", json!(p.mb.xo));
    let mb: Vec<Value> = p
        .mb
        .bands
        .iter()
        .map(|b| json!({ "on": true, "thr": b.thr, "ratio": b.ratio, "att": b.att, "rel": b.rel, "makeup": 0.0 }))
        .collect();
    put(chain, "mb", "bands", Value::Array(mb));
    put(chain, "mb", "mix", json!(100));
    put(chain, "mb", "out", json!(0));
    let res: Vec<Value> = p.res.iter().map(|b| json!({ "f": b.f, "q": b.q, "on": b.on })).collect();
    put(chain, "res", "bands", Value::Array(res));
    put(chain, "sat", "mode", json!(p.sat_mode));
    put(chain, "exc", "mode", json!(p.exc_mode));
    chain.post_tone = p.post_tone;
    for &(id, on) in &p.enabled {
        if let Err(e) = chain.set_enabled(id, on) {
            rejected.push(e);
        }
    }
    rejected
}

#[cfg(test)]
mod tests {
    use super::*;
    use voicechain_analysis::VoiceProfiler;

    fn synth() -> Vec<f32> {
        // Пилообразный «голос» 110 Гц со слогами и паузами + немного шума.
        let sr = 48_000.0f32;
        let mut seed = 1u32;
        let mut out = Vec::new();
        let mut ph = 0.0f32;
        for i in 0..(sr as usize * 20) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
            let t = i as f32 / sr;
            let syl = (t * 4.0).fract();
            let on = (t * 0.5).fract() < 0.85 && syl < 0.8;
            let f = 110.0 * (1.0 + 0.1 * (t * 1.3).sin());
            ph = (ph + f / sr).fract();
            let v = if on { (ph * 2.0 - 1.0) * 0.1 * (std::f32::consts::PI * syl / 0.8).sin() } else { 0.0 };
            out.push(v + n * 0.001);
        }
        out
    }

    #[test]
    fn report_builds_a_valid_chain() {
        let mut prof = VoiceProfiler::new(48_000);
        prof.push(&synth());
        let profile = prof.profile().expect("profile");
        let dto = GoalsDto { mic: "sm7b".into(), room: "small".into(), ..GoalsDto::default() };
        let r = build_report(&profile, &dto, ChainState::default(), 48_000);
        assert_eq!(r.voice_type, "баритон");
        assert!(r.chain.comp.enabled && r.chain.lim.enabled && r.chain.mic.enabled);
        assert_eq!(r.chain.mic.model, "sm7b");
        assert_eq!(r.chain.mb.count, 4);
        assert!(r.rejected.is_empty(), "план не должен писать неверные ключи: {:?}", r.rejected);
        assert_eq!(r.chain.sanitize(), (r.chain.clone(), vec![]), "цепочка должна пройти валидацию без изменений");
        assert_eq!(r.voice_db.len(), r.grid_hz.len());
        assert!(serde_json::to_string(&r).is_ok());
    }
}
