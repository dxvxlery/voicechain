//! Компенсация микрофона и помещения: мягкая обратная коррекция характерной АЧХ
//! популярных микрофонов, эффекта близости и «коробочного» звука маленькой комнаты.
//! Кривые примерные (по опубликованным графикам и типичному поведению), поэтому
//! поправки умеренные и масштабируются ручкой «сила».

use crate::util::{db_to_amp40, high_shelf_amp_64, low_shelf_amp_64, peaking_amp_64, Angle, Coefs64, TptBiquad, TptCoefs};
use crate::Module;

const MAX_FILTERS: usize = 8;
/// A changed curve glides to its new coefficients over this many samples instead of jumping.
const GLIDE: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MicModel {
    #[default]
    None,
    Sm7b,
    Sm58,
    At2020,
    Nt1,
    PodMic,
    Yeti,
    QuadCast,
    BudgetUsb,
    Headset,
    Laptop,
}

impl MicModel {
    pub const ALL: [MicModel; 11] = [
        MicModel::None,
        MicModel::Sm7b,
        MicModel::Sm58,
        MicModel::At2020,
        MicModel::Nt1,
        MicModel::PodMic,
        MicModel::Yeti,
        MicModel::QuadCast,
        MicModel::BudgetUsb,
        MicModel::Headset,
        MicModel::Laptop,
    ];

    pub fn id(self) -> &'static str {
        match self {
            MicModel::None => "none",
            MicModel::Sm7b => "sm7b",
            MicModel::Sm58 => "sm58",
            MicModel::At2020 => "at2020",
            MicModel::Nt1 => "nt1",
            MicModel::PodMic => "podmic",
            MicModel::Yeti => "yeti",
            MicModel::QuadCast => "quadcast",
            MicModel::BudgetUsb => "budget",
            MicModel::Headset => "headset",
            MicModel::Laptop => "laptop",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// Коррекция: (тип, частота, усиление дБ, добротность) при силе 100%.
    fn curve(self) -> &'static [(Kind, f32, f32, f32)] {
        use Kind::*;
        match self {
            MicModel::None => &[],
            // Тёмный, ровный: чуть воздуха, чуть меньше низа от близости.
            MicModel::Sm7b => &[(HighShelf, 8_000.0, 2.5, 0.7), (Bell, 200.0, -1.0, 1.0)],
            // Подъём присутствия ~5 кГц и спад верха.
            MicModel::Sm58 => &[(Bell, 5_500.0, -2.5, 1.5), (HighShelf, 10_000.0, 2.0, 0.7), (LowShelf, 150.0, -1.5, 0.7)],
            // Яркий пик 7–10 кГц, немного выпирает 3–4 кГц.
            MicModel::At2020 => &[(Bell, 8_500.0, -2.5, 1.2), (Bell, 3_500.0, -1.0, 1.5)],
            // Подъём верха около 12 кГц.
            MicModel::Nt1 => &[(Bell, 12_000.0, -3.0, 1.0), (Bell, 5_000.0, -1.0, 1.5)],
            // Тёмный, с заметной серединой.
            MicModel::PodMic => &[(HighShelf, 9_000.0, 2.5, 0.7), (Bell, 300.0, -1.5, 1.0)],
            // Коробочная середина и резкость 5–7 кГц.
            MicModel::Yeti => &[(Bell, 400.0, -2.0, 1.0), (Bell, 6_000.0, -2.0, 1.5), (HighShelf, 11_000.0, 1.0, 0.7)],
            MicModel::QuadCast => &[(Bell, 300.0, -2.0, 1.0), (Bell, 4_000.0, -1.5, 1.5), (HighShelf, 10_000.0, 1.5, 0.7)],
            // Бюджетные USB: бубнит и звенит в середине, не хватает воздуха.
            MicModel::BudgetUsb => &[(Bell, 350.0, -2.5, 1.0), (Bell, 3_000.0, -2.0, 2.0), (HighShelf, 10_000.0, 2.0, 0.7)],
            // Гарнитура: тонко и резко.
            MicModel::Headset => &[(LowShelf, 200.0, 3.0, 0.7), (Bell, 2_500.0, -2.0, 1.5), (HighShelf, 8_000.0, -2.0, 0.7)],
            // Встроенный: нет низа, «пластиковая» середина.
            MicModel::Laptop => &[(LowShelf, 250.0, 4.0, 0.7), (Bell, 1_500.0, -2.5, 1.0), (Bell, 4_000.0, -1.5, 1.5)],
        }
    }

    /// Кривая коррекции для интерфейса: («ls»/«pk»/«hs», Гц, дБ при силе 100%, добротность).
    pub fn curve_spec(self) -> impl Iterator<Item = (&'static str, f32, f32, f32)> {
        spec(self.curve())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Room {
    #[default]
    Neutral,
    /// Маленькая необработанная комната: гул низкой середины и «коробка».
    Small,
    /// Большая гулкая комната: размытый низ, отражения в середине.
    Large,
}

impl Room {
    pub const ALL: [Room; 3] = [Room::Neutral, Room::Small, Room::Large];

    pub fn id(self) -> &'static str {
        match self {
            Room::Neutral => "neutral",
            Room::Small => "small",
            Room::Large => "large",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.id() == id)
    }

    fn curve(self) -> &'static [(Kind, f32, f32, f32)] {
        use Kind::*;
        match self {
            Room::Neutral => &[],
            Room::Small => &[(Bell, 250.0, -2.5, 1.2), (Bell, 500.0, -1.5, 1.4)],
            Room::Large => &[(Bell, 160.0, -2.0, 1.0), (Bell, 800.0, -1.5, 1.0)],
        }
    }

    /// Кривая коррекции для интерфейса: («ls»/«pk»/«hs», Гц, дБ при силе 100%, добротность).
    pub fn curve_spec(self) -> impl Iterator<Item = (&'static str, f32, f32, f32)> {
        spec(self.curve())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    LowShelf,
    Bell,
    HighShelf,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::LowShelf => "ls",
            Kind::Bell => "pk",
            Kind::HighShelf => "hs",
        }
    }
}

fn spec(curve: &'static [(Kind, f32, f32, f32)]) -> impl Iterator<Item = (&'static str, f32, f32, f32)> {
    curve.iter().map(|&(t, f, g, q)| (t.id(), f, g, q))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicFixParams {
    pub model: MicModel,
    pub room: Room,
    /// Сила коррекции микрофона и комнаты, 0..100.
    pub strength: f32,
    /// Насколько близко к микрофону (эффект близости), 0 — далеко, 100 — вплотную.
    pub proximity: f32,
}

impl Default for MicFixParams {
    fn default() -> Self {
        Self { model: MicModel::None, room: Room::Neutral, strength: 100.0, proximity: 0.0 }
    }
}

pub struct MicFix {
    params: MicFixParams,
    sample_rate: f32,
    // f64 state-variable filters: the low shelves sit at 100–200 Hz, where an f32 biquad is noisy.
    filters: [TptBiquad; MAX_FILTERS],
    coefs: [Coefs64; MAX_FILTERS],
    used: usize,
}

impl MicFix {
    pub fn new(sample_rate: f32) -> Self {
        let mut m = Self {
            params: MicFixParams::default(),
            sample_rate,
            filters: [TptBiquad::default(); MAX_FILTERS],
            coefs: [Coefs64::IDENTITY; MAX_FILTERS],
            used: 0,
        };
        m.rebuild();
        m
    }

    fn rebuild(&mut self) {
        let p = self.params;
        let k = p.strength.clamp(0.0, 100.0) / 100.0;
        let mut list = [(Kind::Bell, 0.0f32, 0.0f32, 0.0f32); MAX_FILTERS];
        let mut n = 0;
        let mut push = |item: (Kind, f32, f32, f32)| {
            if n < MAX_FILTERS {
                list[n] = item;
                n += 1;
            }
        };
        for &(t, f, g, q) in p.model.curve().iter().chain(p.room.curve()) {
            push((t, f, g * k, q));
        }
        // Эффект близости у направленных микрофонов поднимает низ вплотную — снимаем до 5 дБ.
        let prox = p.proximity.clamp(0.0, 100.0) / 100.0;
        if prox > 0.0 {
            push((Kind::LowShelf, 180.0, -5.0 * prox, 0.6));
        }
        let was = self.used;
        self.used = n;
        let sr = self.sample_rate;
        for (i, &(kind, f, g, q)) in list[..n].iter().enumerate() {
            let a = Angle::new(sr, f.min(sr * 0.45));
            let amp = db_to_amp40(g);
            let c = match kind {
                Kind::Bell => peaking_amp_64(a.cos, a.alpha(q), amp),
                Kind::LowShelf => low_shelf_amp_64(a.cos, a.alpha(q), amp),
                Kind::HighShelf => high_shelf_amp_64(a.cos, a.alpha(q), amp),
            };
            let t = TptCoefs::from_biquad(c);
            if i < was {
                // A running filter glides to the new curve (strength or proximity being dragged).
                self.filters[i].glide(t, GLIDE);
            } else {
                self.filters[i].set(t);
                self.filters[i].reset();
            }
            self.coefs[i] = c;
        }
    }

    /// АЧХ коррекции в дБ на частоте f — для графика в интерфейсе и для анализатора.
    pub fn response_db(&self, f: f32) -> f32 {
        let sr = self.sample_rate as f64;
        let w = 2.0 * std::f64::consts::PI * f as f64 / sr;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        self.coefs[..self.used]
            .iter()
            .map(|c| {
                let nr = c.b0 + c.b1 * c1 + c.b2 * c2;
                let ni = -c.b1 * s1 - c.b2 * s2;
                let dr = 1.0 + c.a1 * c1 + c.a2 * c2;
                let di = -c.a1 * s1 - c.a2 * s2;
                (10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()) as f32
            })
            .sum()
    }
}

impl Module for MicFix {
    type Params = MicFixParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.rebuild();
        self.reset();
    }

    fn set_params(&mut self, params: &MicFixParams) {
        let mut p = *params;
        if !p.strength.is_finite() {
            p.strength = 100.0;
        }
        if !p.proximity.is_finite() {
            p.proximity = 0.0;
        }
        if p != self.params {
            self.params = p;
            self.rebuild();
        }
    }

    fn params(&self) -> MicFixParams {
        self.params
    }

    fn reset(&mut self) {
        self.filters.iter_mut().for_each(TptBiquad::reset);
    }

    fn process(&mut self, buf: &mut [f32]) {
        if self.used == 0 {
            return;
        }
        for x in buf.iter_mut() {
            let mut y = *x;
            for f in &mut self.filters[..self.used] {
                y = f.tick(y);
            }
            *x = y;
        }
        self.filters[..self.used].iter_mut().for_each(TptBiquad::flush);
    }
}
