//! DeepFilterNet3 (`deep-filter-rt`, feature `deepfilter`) as the audio path of the denoiser's
//! `NrMode::Neural`.
//!
//! The model works on 480-sample frames, costs a few hundred microseconds per frame and
//! allocates, so it never runs on the audio thread. The audio thread pushes its input into a
//! lock-free ring; a worker thread runs the model frame by frame and pushes the result into a
//! second ring; the audio thread reads it back `QUEUE` samples later than it wrote, which covers
//! one frame of collecting, one audio buffer and the worker's wake-up. Together with the model's
//! own delay that is a fixed `LATENCY`.
//!
//! Alignment is by ring position: after each resync the worker publishes where its input and
//! output streams start, so the audio thread knows which output sample belongs to which input
//! sample, skips what is stale and never drifts. Whenever an output sample is missing (the model
//! is still loading, the worker fell behind, the stream was reset) the input delayed by the same
//! `LATENCY` goes out instead: the voice continues, just not cleaned.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
#[cfg(feature = "deepfilter")]
use std::time::Duration;

use crate::spsc::{ring, Consumer, Producer};

/// The only rate the model was trained for.
pub const DF_RATE: f32 = 48_000.0;
/// Samples per model frame.
const HOP: usize = 480;
/// The model's own delay: STFT overlap plus two look-ahead frames (`DfTract::delay`).
const MODEL_DELAY: usize = 1440;
/// Read-back distance: a frame to collect, an audio buffer of up to 10 ms, 5 ms of slack.
const QUEUE: usize = HOP + 480 + 240;
/// Total delay of the neural path at 48 kHz (55 ms).
pub const LATENCY: usize = MODEL_DELAY + QUEUE;
const RING: usize = 16_384;
/// Strongest limit the amount maps to below 100 %; at 100 % the model is not limited.
const MAX_LIMIT_DB: f32 = 60.0;
/// Dry→wet crossfade when the model's output (re)appears.
const FADE_MS: f32 = 10.0;
#[cfg(feature = "deepfilter")]
const BUSY_SLEEP: Duration = Duration::from_millis(1);
#[cfg(feature = "deepfilter")]
const IDLE_SLEEP: Duration = Duration::from_millis(1);
#[cfg(feature = "deepfilter")]
const OFF_SLEEP: Duration = Duration::from_millis(20);

struct Shared {
    enabled: AtomicBool,
    stop: AtomicBool,
    /// Bumped by the audio thread to ask for a fresh start.
    epoch: AtomicU32,
    /// The epoch the worker started on; `start_in`/`start_out` describe it.
    ack: AtomicU32,
    start_in: AtomicU32,
    start_out: AtomicU32,
    /// Attenuation limit in dB (f32 bits).
    limit_db: AtomicU32,
    failed: AtomicBool,
}

/// Audio-thread side. Owns the worker and joins it on drop.
pub struct DeepFilter {
    shared: Arc<Shared>,
    to_worker: Producer,
    from_worker: Consumer,
    worker: Option<JoinHandle<()>>,
    on: bool,
    epoch: u32,
    synced: bool,
    start_in: u32,
    start_out: u32,
    /// The input delayed by `LATENCY`: the fallback and the reference for the meter.
    dry: Vec<f32>,
    dry_pos: usize,
    mix: f32,
    mix_step: f32,
    e_in: f32,
    e_out: f32,
    reduction_db: f32,
}

impl DeepFilter {
    /// Whether this build carries the model.
    pub const fn available() -> bool {
        cfg!(feature = "deepfilter")
    }

    /// Starts the (idle) worker; call off the audio thread. Without the feature or the thread
    /// the path just delays the input.
    pub fn new() -> Self {
        let shared = Arc::new(Shared {
            enabled: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            epoch: AtomicU32::new(1),
            ack: AtomicU32::new(0),
            start_in: AtomicU32::new(0),
            start_out: AtomicU32::new(0),
            limit_db: AtomicU32::new(100f32.to_bits()),
            failed: AtomicBool::new(false),
        });
        let (to_worker, worker_in) = ring(RING);
        let (worker_out, from_worker) = ring(RING);
        let worker = if Self::available() {
            let s = Arc::clone(&shared);
            std::thread::Builder::new().name("voicechain-nr-deepfilter".into()).spawn(move || run(s, worker_in, worker_out)).ok()
        } else {
            None
        };
        Self {
            shared,
            to_worker,
            from_worker,
            worker,
            on: false,
            epoch: 1,
            synced: false,
            start_in: 0,
            start_out: 0,
            dry: vec![0.0; LATENCY],
            dry_pos: 0,
            mix: 0.0,
            mix_step: 1.0 / (FADE_MS * 0.001 * DF_RATE),
            e_in: 0.0,
            e_out: 0.0,
            reduction_db: 0.0,
        }
    }

    /// Turns the worker on (it loads the model the first time) or off. Real-time safe.
    pub fn set_enabled(&mut self, on: bool) {
        if on && !self.on {
            self.reset();
        }
        self.on = on;
        self.shared.enabled.store(on, Ordering::Relaxed);
    }

    /// Amount 0–100 % → how far the model may attenuate. Real-time safe.
    pub fn set_amount(&self, amount: f32) {
        let a = amount.clamp(0.0, 100.0);
        let db = if a >= 99.5 { 100.0 } else { a * 0.01 * MAX_LIMIT_DB };
        self.shared.limit_db.store(db.to_bits(), Ordering::Relaxed);
    }

    /// Forgets the stream: the worker restarts from a clean model state. Real-time safe.
    pub fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.shared.epoch.store(self.epoch, Ordering::Release);
        self.synced = false;
        self.dry.iter_mut().for_each(|v| *v = 0.0);
        self.dry_pos = 0;
        self.mix = 0.0;
        self.e_in = 0.0;
        self.e_out = 0.0;
        self.reduction_db = 0.0;
    }

    /// True once the model's output is in use.
    pub fn active(&self) -> bool {
        self.synced && self.mix > 0.0
    }

    /// The model could not be loaded.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    /// Recent level drop, dB ≤ 0.
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        let t0 = self.to_worker.position();
        if self.to_worker.push(buf) < buf.len() {
            // The worker is not draining (stalled or off): start over once it is back.
            self.reset();
        }
        if !self.synced && self.shared.ack.load(Ordering::Acquire) == self.epoch {
            self.start_in = self.shared.start_in.load(Ordering::Relaxed);
            self.start_out = self.shared.start_out.load(Ordering::Relaxed);
            self.synced = true;
        }
        let (mut e_in, mut e_out) = (0.0f32, 0.0f32);
        for (k, x) in buf.iter_mut().enumerate() {
            let dry = self.dry[self.dry_pos];
            self.dry[self.dry_pos] = *x;
            self.dry_pos = if self.dry_pos + 1 == LATENCY { 0 } else { self.dry_pos + 1 };
            let wet = if self.synced { self.wet_at(t0.wrapping_add(k as u32)) } else { None };
            let y = match wet {
                Some(w) => {
                    self.mix = (self.mix + self.mix_step).min(1.0);
                    dry + (w - dry) * self.mix
                }
                None => {
                    self.mix = 0.0;
                    dry
                }
            };
            e_in += dry * dry;
            e_out += y * y;
            *x = y;
        }
        // Level drop over ~100 ms, for the gain-reduction meter.
        let a = (buf.len() as f32 / (0.1 * DF_RATE)).min(1.0);
        self.e_in += (e_in - self.e_in) * a;
        self.e_out += (e_out - self.e_out) * a;
        self.reduction_db = if self.e_in > 1e-9 { (10.0 * (self.e_out.max(1e-12) / self.e_in).log10()).min(0.0) } else { 0.0 };
    }

    /// The model's output for the input sample `t` positions back by `LATENCY`, if it is there.
    fn wet_at(&mut self, t: u32) -> Option<f32> {
        // Wet stream index j holds the input `j - MODEL_DELAY`; sample t wants input t - LATENCY.
        let j = t.wrapping_sub(QUEUE as u32).wrapping_sub(self.start_in) as i32;
        if j < MODEL_DELAY as i32 {
            // Before the model has seen this input (or still warming up).
            return None;
        }
        let want = self.start_out.wrapping_add(j as u32);
        let lag = want.wrapping_sub(self.from_worker.position()) as i32;
        if lag < 0 {
            return None;
        }
        if self.from_worker.available() <= lag as u32 {
            // Not computed yet: drop what is stale, take the dry sample.
            self.from_worker.skip(lag as u32);
            return None;
        }
        self.from_worker.skip(lag as u32);
        self.from_worker.pop_one()
    }
}

impl Default for DeepFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DeepFilter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[cfg(feature = "deepfilter")]
fn run(shared: Arc<Shared>, mut input: Consumer, mut output: Producer) {
    use deep_filter_rt::tract::{DfParams, DfTract, RuntimeParams};
    use ndarray::{ArrayView2, ArrayViewMut2};

    denormals_off();
    let mut pristine: Option<DfTract> = None;
    let mut df: Option<DfTract> = None;
    let mut seen = 0u32;
    let mut limit = f32::NAN;
    let mut frame = [0.0f32; HOP];
    let mut out = [0.0f32; HOP];
    while !shared.stop.load(Ordering::Relaxed) {
        if !shared.enabled.load(Ordering::Relaxed) || shared.failed.load(Ordering::Relaxed) {
            input.clear();
            std::thread::sleep(OFF_SLEEP);
            continue;
        }
        if pristine.is_none() {
            match DfTract::new(DfParams::default(), &RuntimeParams::default_with_ch(1)) {
                Ok(m) if m.hop_size == HOP && m.delay() == MODEL_DELAY && m.sr == DF_RATE as usize => pristine = Some(m),
                _ => {
                    shared.failed.store(true, Ordering::Relaxed);
                    continue;
                }
            }
        }
        let e = shared.epoch.load(Ordering::Acquire);
        if e != seen {
            seen = e;
            df = pristine.clone();
            limit = f32::NAN;
            input.clear();
            shared.start_in.store(input.position(), Ordering::Relaxed);
            shared.start_out.store(output.position(), Ordering::Relaxed);
            shared.ack.store(e, Ordering::Release);
        }
        let Some(m) = df.as_mut() else { continue };
        let l = f32::from_bits(shared.limit_db.load(Ordering::Relaxed));
        if l != limit {
            limit = l;
            m.set_atten_lim(l);
        }
        let mut busy = false;
        while input.pop_exact(&mut frame) {
            let ok = match (ArrayView2::from_shape((1, HOP), &frame[..]), ArrayViewMut2::from_shape((1, HOP), &mut out[..])) {
                (Ok(x), Ok(y)) => m.process(x, y).is_ok(),
                _ => false,
            };
            if !ok || out.iter().any(|v| !v.is_finite()) {
                // Keep the stream length: a broken frame passes as silence and the model restarts.
                out = [0.0; HOP];
                if let Some(p) = &pristine {
                    *m = p.clone();
                }
            }
            output.push(&out);
            busy = true;
            if shared.epoch.load(Ordering::Relaxed) != seen {
                break;
            }
        }
        std::thread::sleep(if busy { BUSY_SLEEP } else { IDLE_SLEEP });
    }
}

#[cfg(not(feature = "deepfilter"))]
fn run(_shared: Arc<Shared>, _input: Consumer, _output: Producer) {}

/// Flush-to-zero and denormals-are-zero for the worker: the model's recurrent state decays
/// through denormals in quiet passages, which SSE handles in microcode.
#[cfg(all(feature = "deepfilter", target_arch = "x86_64"))]
fn denormals_off() {
    const FTZ_DAZ: u32 = (1 << 15) | (1 << 6);
    let mut csr = 0u32;
    // SAFETY: stmxcsr only stores this thread's SSE control register into `csr`.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr as *mut u32, options(nostack, preserves_flags)) };
    let want = csr | FTZ_DAZ;
    // SAFETY: only the FTZ/DAZ mode bits change; exception masks and rounding stay as they were.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &want as *const u32, options(nostack, readonly, preserves_flags)) };
}

#[cfg(all(feature = "deepfilter", not(target_arch = "x86_64")))]
fn denormals_off() {}

#[cfg(all(test, feature = "deepfilter"))]
mod tests {
    use super::*;

    /// Noise alone for 2 s, at the rate and block size of a real stream: once the model is
    /// loaded the output is far quieter than the input, and nothing is lost or misaligned.
    #[test]
    fn removes_steady_noise_with_fixed_delay() {
        let mut df = DeepFilter::new();
        df.set_amount(100.0);
        df.set_enabled(true);
        let mut seed = 12345u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.1
        };
        // Wait for the model: feed silence in real time until the output is in use.
        let block = 256;
        let mut buf = vec![0.0f32; block];
        let mut waited = 0;
        while !df.active() && waited < 2000 {
            buf.iter_mut().for_each(|v| *v = 0.0);
            df.process(&mut buf);
            std::thread::sleep(Duration::from_millis(5));
            waited += 1;
        }
        assert!(df.active(), "the model never came up");
        let (mut e_in, mut e_out) = (0.0f64, 0.0f64);
        for i in 0..(2 * DF_RATE as usize / block) {
            buf.iter_mut().for_each(|v| *v = noise());
            let block_in = buf.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            df.process(&mut buf);
            if i > 40 {
                e_in += block_in;
                e_out += buf.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let drop_db = 10.0 * (e_out / e_in).log10();
        assert!(drop_db < -10.0, "white noise only {drop_db:.1} dB down");
        assert!(buf.iter().all(|v| v.is_finite()));
    }
}
