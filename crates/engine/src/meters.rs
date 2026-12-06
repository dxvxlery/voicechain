use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::convert::lin_to_db;
use crate::types::MetersSnapshot;

#[derive(Default)]
pub(crate) struct MeterCells {
    input_peak: AtomicU32,
    input_rms: AtomicU32,
    input_clip: AtomicBool,
    monitor_peak: AtomicU32,
    cable_peak: AtomicU32,
    xruns: AtomicU32,
    lat_in: AtomicU32,
    lat_out: AtomicU32,
    lat_proc: AtomicU32,
    lat_cable: AtomicU32,
    sample_rate: AtomicU32,
    period: AtomicU32,
    load: AtomicU32,
    load_peak: AtomicU32,
}

fn put(a: &AtomicU32, v: f32) {
    if v.is_finite() {
        a.store(v.to_bits(), Relaxed);
    }
}

fn get(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

// Неотрицательные f32 упорядочены так же, как их биты, поэтому fetch_max по u32 корректен.
fn feed_peak(a: &AtomicU32, p: f32) {
    if p.is_finite() && p > 0.0 {
        a.fetch_max(p.to_bits(), Relaxed);
    }
}

fn take_db(a: &AtomicU32) -> f32 {
    lin_to_db(f32::from_bits(a.swap(0, Relaxed)))
}

impl MeterCells {
    pub fn input(&self, peak: f32, rms: f32) {
        feed_peak(&self.input_peak, peak);
        put(&self.input_rms, rms);
        if peak >= 0.999 {
            self.input_clip.store(true, Relaxed);
        }
    }
    pub fn monitor(&self, peak: f32) {
        feed_peak(&self.monitor_peak, peak);
    }
    pub fn cable(&self, peak: f32) {
        feed_peak(&self.cable_peak, peak);
    }
    pub fn add_xrun(&self) {
        self.xruns.fetch_add(1, Relaxed);
    }
    /// `avg` is the smoothed share of the period spent in the callback, `now` this callback's share.
    /// Clicks come from single slow callbacks that the average hides, so the worst one between
    /// two snapshots is kept as well.
    pub fn set_load(&self, avg: f32, now: f32) {
        put(&self.load, avg);
        feed_peak(&self.load_peak, now);
    }
    pub fn set_format(&self, rate: u32, period: u32) {
        self.sample_rate.store(rate, Relaxed);
        self.period.store(period, Relaxed);
    }
    pub fn set_lat_in(&self, ms: f32) {
        put(&self.lat_in, ms);
    }
    pub fn set_lat_out(&self, ms: f32) {
        put(&self.lat_out, ms);
    }
    pub fn set_lat_proc(&self, ms: f32) {
        put(&self.lat_proc, ms);
    }
    pub fn set_lat_cable(&self, ms: f32) {
        put(&self.lat_cable, ms);
    }

    pub fn snapshot(&self) -> MetersSnapshot {
        MetersSnapshot {
            input_peak_db: take_db(&self.input_peak),
            input_rms_db: lin_to_db(get(&self.input_rms)),
            input_clip: self.input_clip.swap(false, Relaxed),
            monitor_peak_db: take_db(&self.monitor_peak),
            cable_peak_db: take_db(&self.cable_peak),
            xruns: self.xruns.load(Relaxed),
            latency_in_ms: get(&self.lat_in),
            latency_out_ms: get(&self.lat_out),
            latency_process_ms: get(&self.lat_proc),
            cable_latency_ms: get(&self.lat_cable),
            sample_rate: self.sample_rate.load(Relaxed),
            period_frames: self.period.load(Relaxed),
            callback_load: get(&self.load),
            callback_load_peak: f32::from_bits(self.load_peak.swap(0, Relaxed)),
        }
    }
}
