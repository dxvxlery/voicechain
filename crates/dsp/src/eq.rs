use crate::util::{
    bandpass_64, clamp_or, db_to_amp40, high_shelf_amp_64, highpass_64, low_shelf_amp_64, lowpass_64, peaking_amp_64, Angle,
    Smoother, TptBiquad, TptCoefs,
};
use crate::Module;

const CTRL: usize = 16;
const GLIDE_MS: f32 = 25.0;
const SOLO_FADE_MS: f32 = 10.0;
const SHELF_SOLO_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqKind {
    LowShelf,
    Bell,
    HighShelf,
}

/// The shape of each of the four bands, low to high.
pub const EQ_KINDS: [EqKind; 4] = [EqKind::LowShelf, EqKind::Bell, EqKind::Bell, EqKind::HighShelf];
use EqKind as Kind;
const KINDS: [Kind; 4] = EQ_KINDS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqBand {
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

/// `enabled[i] == false` leaves band `i` out of the sound. `solo` plays only the region of one band
/// (a band-pass for bells, low-/high-pass for the shelves) — a listening aid, not part of a preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqParams {
    pub bands: [EqBand; 4],
    pub enabled: [bool; 4],
    pub solo: Option<usize>,
}

impl Default for EqParams {
    fn default() -> Self {
        Self {
            bands: [
                EqBand { freq_hz: 100.0, gain_db: 0.0, q: 0.707 },
                EqBand { freq_hz: 300.0, gain_db: 0.0, q: 1.0 },
                EqBand { freq_hz: 3000.0, gain_db: 0.0, q: 1.0 },
                EqBand { freq_hz: 10000.0, gain_db: 0.0, q: 0.707 },
            ],
            enabled: [true; 4],
            solo: None,
        }
    }
}

#[derive(Clone, Copy)]
struct BandState {
    kind: Kind,
    log_freq: Smoother,
    gain: Smoother,
    log_q: Smoother,
    filter: TptBiquad,
    live: bool,
}

impl BandState {
    fn new(kind: Kind, band: EqBand) -> Self {
        Self {
            kind,
            log_freq: Smoother::new(band.freq_hz.log2()),
            gain: Smoother::new(band.gain_db),
            log_q: Smoother::new(band.q.log2()),
            filter: TptBiquad::default(),
            live: false,
        }
    }

    fn settled(&self) -> bool {
        self.log_freq.is_settled() && self.gain.is_settled() && self.log_q.is_settled()
    }

    /// Designs the band for the current knob values; `glide` spreads the change over that many
    /// samples (one control block), so a dragged knob sweeps smoothly instead of in steps.
    fn design(&mut self, sample_rate: f32, glide: usize) {
        let a = Angle::new(sample_rate, self.log_freq.value().exp2());
        let alpha = a.alpha(self.log_q.value().exp2());
        let amp = db_to_amp40(self.gain.value());
        let c = match self.kind {
            Kind::LowShelf => low_shelf_amp_64(a.cos, alpha, amp),
            Kind::Bell => peaking_amp_64(a.cos, alpha, amp),
            Kind::HighShelf => high_shelf_amp_64(a.cos, alpha, amp),
        };
        self.filter.glide(TptCoefs::from_biquad(c), glide);
    }

    fn solo_coefs(&self, sample_rate: f32) -> TptCoefs {
        let a = Angle::new(sample_rate, self.log_freq.value().exp2());
        TptCoefs::from_biquad(match self.kind {
            Kind::LowShelf => lowpass_64(a, SHELF_SOLO_Q),
            Kind::HighShelf => highpass_64(a, SHELF_SOLO_Q),
            Kind::Bell => bandpass_64(a, self.log_q.value().exp2().max(0.3)),
        })
    }
}

pub struct Equalizer {
    params: EqParams,
    sample_rate: f32,
    bands: [BandState; 4],
    solo_filter: TptBiquad,
    solo_band: Option<usize>,
    solo_mix: f32,
    solo_step: f32,
}

impl Equalizer {
    pub fn new(sample_rate: f32) -> Self {
        let params = EqParams::default();
        let mut eq = Self {
            params,
            sample_rate,
            bands: std::array::from_fn(|i| BandState::new(KINDS[i], params.bands[i])),
            solo_filter: TptBiquad::default(),
            solo_band: None,
            solo_mix: 0.0,
            solo_step: 1.0,
        };
        eq.set_sample_rate(sample_rate);
        eq
    }

    /// Fades the solo filter in or out; switching to another band first fades back to the full EQ output.
    fn solo(&mut self, chunk: &mut [f32], moved: &[bool; 4]) {
        let want = self.params.solo;
        if self.solo_band != want && self.solo_mix == 0.0 {
            self.solo_band = want;
            if let Some(i) = want {
                self.solo_filter.set(self.bands[i].solo_coefs(self.sample_rate));
                self.solo_filter.reset();
            }
        }
        let Some(i) = self.solo_band else { return };
        if moved[i] {
            self.solo_filter.glide(self.bands[i].solo_coefs(self.sample_rate), CTRL);
        }
        let target = if want == Some(i) { 1.0 } else { 0.0 };
        if self.solo_mix == 1.0 && target == 1.0 {
            for x in chunk.iter_mut() {
                *x = self.solo_filter.tick(*x);
            }
            return;
        }
        for x in chunk.iter_mut() {
            self.solo_mix = if target > self.solo_mix {
                (self.solo_mix + self.solo_step).min(1.0)
            } else {
                (self.solo_mix - self.solo_step).max(0.0)
            };
            let s = self.solo_filter.tick(*x);
            *x += (s - *x) * self.solo_mix;
        }
    }
}

impl Module for Equalizer {
    type Params = EqParams;

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.solo_step = 1.0 / (SOLO_FADE_MS * 0.001 * sample_rate).max(1.0);
        let rate = sample_rate / CTRL as f32;
        for b in self.bands.iter_mut() {
            b.log_freq.set_time(GLIDE_MS, rate);
            b.gain.set_time(GLIDE_MS, rate);
            b.log_q.set_time(GLIDE_MS, rate);
        }
        self.reset();
    }

    fn set_params(&mut self, p: &EqParams) {
        let nyq = self.sample_rate * 0.45;
        for (i, b) in self.bands.iter_mut().enumerate() {
            let src = p.bands[i];
            let d = EqParams::default().bands[i];
            let band = EqBand {
                freq_hz: clamp_or(src.freq_hz, 20.0, 20000.0_f32.min(nyq), d.freq_hz.min(nyq)),
                gain_db: clamp_or(src.gain_db, -24.0, 24.0, 0.0),
                q: clamp_or(src.q, 0.1, 10.0, d.q),
            };
            self.params.bands[i] = band;
            b.log_freq.set_target(band.freq_hz.log2());
            b.gain.set_target(if p.enabled[i] { band.gain_db } else { 0.0 });
            b.log_q.set_target(band.q.log2());
        }
        self.params.enabled = p.enabled;
        self.params.solo = p.solo.filter(|&i| i < self.bands.len());
    }

    fn params(&self) -> EqParams {
        self.params
    }

    fn reset(&mut self) {
        let sr = self.sample_rate;
        for b in self.bands.iter_mut() {
            b.log_freq.snap();
            b.gain.snap();
            b.log_q.snap();
            b.design(sr, 0);
            b.filter.reset();
            b.live = b.gain.value() != 0.0;
        }
        self.solo_band = self.params.solo;
        self.solo_mix = if self.solo_band.is_some() { 1.0 } else { 0.0 };
        if let Some(i) = self.solo_band {
            self.solo_filter.set(self.bands[i].solo_coefs(sr));
        }
        self.solo_filter.reset();
    }

    fn process(&mut self, buf: &mut [f32]) {
        let sr = self.sample_rate;
        for chunk in buf.chunks_mut(CTRL) {
            let mut moved = [false; 4];
            for (i, b) in self.bands.iter_mut().enumerate() {
                if !b.settled() {
                    moved[i] = true;
                    b.log_freq.next();
                    b.gain.next();
                    b.log_q.next();
                    b.design(sr, CTRL);
                }
                if b.gain.value() == 0.0 {
                    if b.live {
                        b.filter.reset();
                        b.live = false;
                    }
                    continue;
                }
                b.live = true;
                for x in chunk.iter_mut() {
                    *x = b.filter.tick(*x);
                }
            }
            if self.solo_band.is_some() || self.params.solo.is_some() {
                self.solo(chunk, &moved);
            }
        }
        for b in self.bands.iter_mut() {
            b.filter.flush();
        }
        self.solo_filter.flush();
    }
}
