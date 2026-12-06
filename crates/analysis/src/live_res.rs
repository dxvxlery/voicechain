// Живой поиск резонансов по кадрам спектра (тот же, что рисуется в интерфейсе):
// копит, какие узкие пики стоят на одном месте во время речи последние несколько секунд.
// Карта «жара» идёт поверх водопада, а найденные пики можно одним кликом отдать модулю резонансов.

const SPEECH_MIN_DB: f32 = -65.0;
const SMOOTH_OCT: f32 = 1.0 / 3.0;
const PROMINENT_DB: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LivePeak {
    pub freq_hz: f32,
    pub prominence_db: f32,
    pub persistence: f32,
}

pub struct LiveResonances {
    freqs: Vec<f32>,
    half: usize,
    coef: f32,
    prom: Vec<f32>,
    hits: Vec<f32>,
    heat: Vec<f32>,
    pow: Vec<f32>,
    active: bool,
}

impl LiveResonances {
    /// `freqs` — центры полос спектра (лог-сетка), `frames_per_sec` — как часто зовётся `update`,
    /// `window_s` — за сколько секунд речи складывается картина.
    pub fn new(freqs: &[f32], frames_per_sec: f32, window_s: f32) -> Self {
        let n = freqs.len();
        let oct_per_bin = if n > 1 { (freqs[n - 1] / freqs[0]).log2() / (n - 1) as f32 } else { 1.0 };
        let half = ((SMOOTH_OCT / oct_per_bin).round() as usize).max(2);
        Self {
            freqs: freqs.to_vec(),
            half,
            coef: 1.0 / (frames_per_sec * window_s).max(1.0),
            prom: vec![0.0; n],
            hits: vec![0.0; n],
            heat: vec![0.0; n],
            pow: vec![0.0; n],
            active: false,
        }
    }

    pub fn reset(&mut self) {
        self.prom.iter_mut().for_each(|v| *v = 0.0);
        self.hits.iter_mut().for_each(|v| *v = 0.0);
        self.heat.iter_mut().for_each(|v| *v = 0.0);
    }

    /// Есть ли в последнем кадре речь (иначе кадр пропущен и картина не меняется).
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn update(&mut self, bins_db: &[f32]) {
        let n = self.freqs.len().min(bins_db.len());
        let loud = (0..n).filter(|&i| (100.0..=4_000.0).contains(&self.freqs[i])).map(|i| bins_db[i]).fold(f32::MIN, f32::max);
        self.active = loud > SPEECH_MIN_DB;
        if !self.active {
            return;
        }
        for (p, &d) in self.pow.iter_mut().zip(bins_db) {
            *p = 10f32.powf(d / 10.0);
        }
        let c = self.coef;
        for i in 0..n {
            let (a, b) = (i.saturating_sub(self.half), (i + self.half).min(n - 1));
            let around = self.pow[a..=b].iter().sum::<f32>() / (b - a + 1) as f32;
            let prom = if around > 0.0 { bins_db[i] - 10.0 * around.log10() } else { 0.0 };
            let is_peak = i > 0 && i + 1 < n && bins_db[i] >= bins_db[i - 1] && bins_db[i] >= bins_db[i + 1];
            let hit = if is_peak && prom > PROMINENT_DB { 1.0 } else { 0.0 };
            self.prom[i] += (prom.max(0.0) - self.prom[i]) * c;
            self.hits[i] += (hit - self.hits[i]) * c;
            self.heat[i] = (self.prom[i] * self.hits[i]).max(0.0);
        }
    }

    /// «Жар» по полосам спектра, дБ·доля: 0 — ничего, 3+ — устойчиво звенит.
    pub fn heat(&self) -> &[f32] {
        &self.heat
    }

    /// До `max` устойчивых резонансов в диапазоне голоса, по возрастанию частоты.
    pub fn peaks(&self, max: usize) -> Vec<LivePeak> {
        let n = self.freqs.len();
        let mut cand: Vec<LivePeak> = (1..n.saturating_sub(1))
            .filter(|&i| (150.0..=8_000.0).contains(&self.freqs[i]))
            .filter(|&i| self.heat[i] >= self.heat[i - 1] && self.heat[i] >= self.heat[i + 1])
            .filter(|&i| self.prom[i] > 2.0 && self.hits[i] > 0.35)
            .map(|i| LivePeak { freq_hz: self.freqs[i], prominence_db: self.prom[i], persistence: self.hits[i] })
            .collect();
        cand.sort_by(|a, b| (b.prominence_db * b.persistence).total_cmp(&(a.prominence_db * a.persistence)));
        let mut out: Vec<LivePeak> = Vec::new();
        for c in cand {
            if out.iter().all(|o| (c.freq_hz / o.freq_hz).log2().abs() > 0.25) {
                out.push(c);
            }
            if out.len() == max {
                break;
            }
        }
        out.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        out
    }
}
