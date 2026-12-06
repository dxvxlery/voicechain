// Оценка основного тона (YIN) для речи 60–400 Гц. Сигнал прореживается до ~12 кГц —
// этого с запасом хватает для голоса и в 16 раз дешевле полной частоты.

const MIN_F0: f32 = 60.0;
const MAX_F0: f32 = 400.0;
const THRESHOLD: f32 = 0.15;
const TARGET_RATE: f32 = 12_000.0;

pub(crate) struct Pitch {
    decim: usize,
    rate: f32,
    min_lag: usize,
    max_lag: usize,
    window: usize,
    x: Vec<f32>,
    d: Vec<f32>,
}

impl Pitch {
    pub fn new(sample_rate: f32) -> Self {
        let decim = ((sample_rate / TARGET_RATE).floor() as usize).max(1);
        let rate = sample_rate / decim as f32;
        let min_lag = (rate / MAX_F0).floor() as usize;
        let max_lag = (rate / MIN_F0).ceil() as usize;
        let window = max_lag + max_lag / 2;
        Self { decim, rate, min_lag, max_lag, window, x: Vec::new(), d: vec![0.0; max_lag + 2] }
    }

    /// Сколько исходных сэмплов нужно на один кадр.
    pub fn frame_len(&self) -> usize {
        (self.window + self.max_lag + 1) * self.decim
    }

    /// Основной тон кадра или None, если кадр не тональный (шипящие, шум, вдох).
    pub fn detect(&mut self, frame: &[f32]) -> Option<f32> {
        let need = self.window + self.max_lag + 1;
        self.x.clear();
        // Простое прореживание с усреднением — грубый ФНЧ, для основного тона достаточно.
        for c in frame.chunks_exact(self.decim).take(need) {
            self.x.push(c.iter().sum::<f32>() / self.decim as f32);
        }
        if self.x.len() < need {
            return None;
        }
        let mean = self.x.iter().sum::<f32>() / self.x.len() as f32;
        self.x.iter_mut().for_each(|v| *v -= mean);

        let w = self.window;
        let x = &self.x;
        self.d[0] = 1.0;
        let mut running = 0.0f32;
        for tau in 1..=self.max_lag {
            let mut s = 0.0f32;
            for j in 0..w {
                let diff = x[j] - x[j + tau];
                s += diff * diff;
            }
            running += s;
            self.d[tau] = if running > 0.0 { s * tau as f32 / running } else { 1.0 };
        }

        let mut tau = self.min_lag.max(2);
        while tau < self.max_lag {
            if self.d[tau] < THRESHOLD {
                while tau + 1 < self.max_lag && self.d[tau + 1] < self.d[tau] {
                    tau += 1;
                }
                let (a, b, c) = (self.d[tau - 1], self.d[tau], self.d[tau + 1]);
                let denom = a - 2.0 * b + c;
                let shift = if denom.abs() > 1e-9 { (0.5 * (a - c) / denom).clamp(-0.5, 0.5) } else { 0.0 };
                let f = self.rate / (tau as f32 + shift);
                return (MIN_F0..=MAX_F0).contains(&f).then_some(f);
            }
            tau += 1;
        }
        None
    }
}
