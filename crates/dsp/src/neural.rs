//! RNNoise (pure-Rust `nnnoiseless`) as a control signal for the band denoiser.
//!
//! The network needs 480-sample frames and delays its output by one frame, which would add
//! 10 ms to the audio path. So it never touches the audio: the audio thread copies its input
//! into a lock-free ring, a worker thread runs the network, measures per band how much it
//! removed (output energy vs the matching input frame, through the same band detectors the
//! denoiser uses) and publishes those gains through atomics. The denoiser reads them as a
//! late hint and keeps its own zero-latency filter bank as the only audio path.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use nnnoiseless::DenoiseState;

use crate::denoise::{Layout, NR_BANDS};
use crate::spsc::{ring, Consumer, Producer};

/// The only rate the network was trained for.
pub const NEURAL_RATE: f32 = 48_000.0;
pub const FRAME: usize = DenoiseState::FRAME_SIZE;
const RING: usize = 8192;
/// The network expects 16-bit sample values.
const I16_SCALE: f32 = 32_768.0;
/// Below this frame energy (about one LSB of 16-bit audio) a band says nothing.
const QUIET_ENERGY: f32 = FRAME as f32;
const MIN_GAIN_DB: f32 = -60.0;
const BUSY_SLEEP: Duration = Duration::from_millis(1);
const IDLE_SLEEP: Duration = Duration::from_millis(2);
const OFF_SLEEP: Duration = Duration::from_millis(20);

struct Shared {
    gains_db: [AtomicU32; NR_BANDS],
    /// Ring position just past the input frame the published gains describe.
    cover: AtomicU32,
    /// Bumped after every publish (release), read first by the audio thread (acquire).
    seq: AtomicU32,
    enabled: AtomicBool,
    stop: AtomicBool,
    reset: AtomicU32,
    /// Test hook: the worker skips work as if it were starved of CPU.
    stall: AtomicBool,
}

/// Audio-thread side of the neural helper. Owns the worker and joins it on drop.
pub struct Neural {
    shared: Arc<Shared>,
    producer: Producer,
    worker: Option<JoinHandle<()>>,
    seq: u32,
    cover: u32,
    gains_db: [f32; NR_BANDS],
    /// Samples pushed since new gains last arrived.
    since_fresh: u32,
}

impl Neural {
    /// Starts the worker (call from a non-real-time thread). If the thread cannot be
    /// started the helper simply never delivers gains and the denoiser stays classic.
    pub fn new() -> Self {
        let shared = Arc::new(Shared {
            gains_db: std::array::from_fn(|_| AtomicU32::new(0)),
            cover: AtomicU32::new(0),
            seq: AtomicU32::new(0),
            enabled: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            reset: AtomicU32::new(0),
            stall: AtomicBool::new(false),
        });
        let (producer, consumer) = ring(RING);
        let s = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("voicechain-nr-neural".into())
            .spawn(move || run(s, consumer))
            .ok();
        Self { shared, producer, worker, seq: 0, cover: 0, gains_db: [0.0; NR_BANDS], since_fresh: u32::MAX }
    }

    /// Real-time safe: one atomic store.
    pub fn set_enabled(&self, on: bool) {
        self.shared.enabled.store(on, Ordering::Relaxed);
    }

    /// Asks the worker to forget its state (the stream jumped). Real-time safe.
    pub fn reset(&mut self) {
        self.shared.reset.fetch_add(1, Ordering::Relaxed);
        self.since_fresh = u32::MAX;
    }

    /// Hands input samples to the worker; drops them if the worker has fallen behind.
    pub fn push(&mut self, xs: &[f32]) {
        self.producer.push(xs);
        self.since_fresh = self.since_fresh.saturating_add(xs.len() as u32);
    }

    /// Ring position of the next pushed sample.
    pub fn position(&self) -> u32 {
        self.producer.position()
    }

    /// Picks up newly published gains, if any.
    pub fn poll(&mut self) {
        let seq = self.shared.seq.load(Ordering::Acquire);
        if seq != self.seq {
            self.seq = seq;
            for (g, a) in self.gains_db.iter_mut().zip(&self.shared.gains_db) {
                *g = f32::from_bits(a.load(Ordering::Relaxed));
            }
            self.cover = self.shared.cover.load(Ordering::Relaxed);
            self.since_fresh = 0;
        }
    }

    /// Gains (dB, ≤ 0) if they are recent and describe audio no older than `max_lag`
    /// samples, otherwise `None` (worker stalled, disabled or catching up).
    pub fn fresh_gains(&self, max_age: u32, max_lag: u32) -> Option<(&[f32; NR_BANDS], u32)> {
        let lag = self.producer.position().wrapping_sub(self.cover);
        (self.since_fresh <= max_age && lag <= max_lag).then_some((&self.gains_db, self.cover))
    }

    #[cfg(test)]
    pub(crate) fn set_stall(&self, on: bool) {
        self.shared.stall.store(on, Ordering::Relaxed);
    }
}

impl Default for Neural {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Neural {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// The denoiser's band detectors, run over whole frames on the worker.
struct Bank {
    layout: Layout,
    z1: [f32; NR_BANDS],
    z2: [f32; NR_BANDS],
}

impl Bank {
    fn new(layout: Layout) -> Self {
        Self { layout, z1: [0.0; NR_BANDS], z2: [0.0; NR_BANDS] }
    }

    fn energies(&mut self, x: &[f32]) -> [f32; NR_BANDS] {
        let d = &self.layout.detector;
        let mut e = [0.0f32; NR_BANDS];
        for &v in x {
            for b in 0..NR_BANDS {
                let y = d.b0[b] * v + self.z1[b];
                self.z1[b] = d.b1[b] * v - d.a1[b] * y + self.z2[b];
                self.z2[b] = d.b2[b] * v - d.a2[b] * y;
                e[b] += y * y;
            }
        }
        e
    }
}

struct Worker {
    net: Box<DenoiseState<'static>>,
    bank_in: Bank,
    bank_out: Bank,
    prev: [f32; FRAME],
}

impl Worker {
    fn new(layout: Layout) -> Self {
        Self { net: DenoiseState::new(), bank_in: Bank::new(layout), bank_out: Bank::new(layout), prev: [0.0; FRAME] }
    }
}

fn run(shared: Arc<Shared>, mut input: Consumer) {
    let layout = Layout::new(NEURAL_RATE);
    let mut worker: Option<Worker> = None;
    let mut epoch = shared.reset.load(Ordering::Relaxed);
    let mut frame = [0.0f32; FRAME];
    let mut out = [0.0f32; FRAME];
    while !shared.stop.load(Ordering::Relaxed) {
        if !shared.enabled.load(Ordering::Relaxed) {
            // Keep the ring drained so re-enabling starts on fresh audio.
            input.clear();
            std::thread::sleep(OFF_SLEEP);
            continue;
        }
        let e = shared.reset.load(Ordering::Relaxed);
        if e != epoch {
            epoch = e;
            worker = None;
            input.clear();
        }
        if shared.stall.load(Ordering::Relaxed) {
            std::thread::sleep(IDLE_SLEEP);
            continue;
        }
        let w = worker.get_or_insert_with(|| Worker::new(layout));
        let mut busy = false;
        while input.pop_exact(&mut frame) {
            for v in frame.iter_mut() {
                *v = (*v * I16_SCALE).clamp(-I16_SCALE, I16_SCALE - 1.0);
            }
            w.net.process_frame(&mut out, &frame);
            // The output lags its input by exactly one frame: compare with the previous one.
            let e_in = w.bank_in.energies(&w.prev);
            let e_out = w.bank_out.energies(&out);
            for b in 0..NR_BANDS {
                let g = if e_in[b] > QUIET_ENERGY {
                    (10.0 * (e_out[b].max(1e-9) / e_in[b]).log10()).clamp(MIN_GAIN_DB, 0.0)
                } else {
                    0.0
                };
                shared.gains_db[b].store(g.to_bits(), Ordering::Relaxed);
            }
            w.prev = frame;
            let cover = input.position().wrapping_sub(FRAME as u32);
            shared.cover.store(cover, Ordering::Relaxed);
            shared.seq.fetch_add(1, Ordering::Release);
            busy = true;
        }
        std::thread::sleep(if busy { BUSY_SLEEP } else { IDLE_SLEEP });
    }
}
