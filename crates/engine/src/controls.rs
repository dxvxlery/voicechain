use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

pub struct Controls {
    input_gain_db: AtomicU32,
    monitor_enabled: AtomicBool,
    monitor_gain_db: AtomicU32,
    cable_enabled: AtomicBool,
    cable_gain_db: AtomicU32,
    cable_muted: AtomicBool,
    bypass: AtomicBool,
    monitor_raw: AtomicBool,
}

fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

fn store(a: &AtomicU32, v: f32) {
    let v = if v.is_finite() { v.clamp(-120.0, 24.0) } else { 0.0 };
    a.store(v.to_bits(), Relaxed);
}

impl Controls {
    pub fn new() -> Self {
        Self {
            input_gain_db: AtomicU32::new(0f32.to_bits()),
            monitor_enabled: AtomicBool::new(true),
            monitor_gain_db: AtomicU32::new(0f32.to_bits()),
            cable_enabled: AtomicBool::new(true),
            cable_gain_db: AtomicU32::new(0f32.to_bits()),
            cable_muted: AtomicBool::new(false),
            bypass: AtomicBool::new(false),
            monitor_raw: AtomicBool::new(false),
        }
    }

    /// В наушники идёт необработанный звук (после усиления входа); в кабель — как обычно, обработанный.
    pub fn set_monitor_raw(&self, v: bool) {
        self.monitor_raw.store(v, Relaxed)
    }
    pub fn monitor_raw(&self) -> bool {
        self.monitor_raw.load(Relaxed)
    }

    pub fn set_input_gain_db(&self, v: f32) {
        store(&self.input_gain_db, v)
    }
    pub fn input_gain_db(&self) -> f32 {
        load(&self.input_gain_db)
    }
    pub fn set_monitor_enabled(&self, v: bool) {
        self.monitor_enabled.store(v, Relaxed)
    }
    pub fn monitor_enabled(&self) -> bool {
        self.monitor_enabled.load(Relaxed)
    }
    pub fn set_monitor_gain_db(&self, v: f32) {
        store(&self.monitor_gain_db, v)
    }
    pub fn monitor_gain_db(&self) -> f32 {
        load(&self.monitor_gain_db)
    }
    pub fn set_cable_enabled(&self, v: bool) {
        self.cable_enabled.store(v, Relaxed)
    }
    pub fn cable_enabled(&self) -> bool {
        self.cable_enabled.load(Relaxed)
    }
    pub fn set_cable_gain_db(&self, v: f32) {
        store(&self.cable_gain_db, v)
    }
    pub fn cable_gain_db(&self) -> f32 {
        load(&self.cable_gain_db)
    }
    pub fn set_cable_muted(&self, v: bool) {
        self.cable_muted.store(v, Relaxed)
    }
    pub fn cable_muted(&self) -> bool {
        self.cable_muted.load(Relaxed)
    }
    pub fn set_bypass(&self, v: bool) {
        self.bypass.store(v, Relaxed)
    }
    pub fn bypass(&self) -> bool {
        self.bypass.load(Relaxed)
    }
}

impl Default for Controls {
    fn default() -> Self {
        Self::new()
    }
}
