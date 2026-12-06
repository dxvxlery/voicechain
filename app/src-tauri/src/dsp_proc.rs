use std::sync::{Arc, Mutex};

use voicechain_dsp::{Chain, ChainParams, Meters};
use voicechain_engine::Processor;

pub type Inbox = Arc<Mutex<Option<ChainParams>>>;

pub struct DspProcessor {
    chain: Chain,
    inbox: Inbox,
    latency: usize,
}

impl DspProcessor {
    pub fn new(params: ChainParams, inbox: Inbox) -> Self {
        let mut chain = Chain::new(48_000.0);
        chain.set_params(&params);
        let latency = chain.latency_samples();
        Self { chain, inbox, latency }
    }

    pub fn meters(&self) -> Arc<Meters> {
        self.chain.meters()
    }
}

impl Processor for DspProcessor {
    fn prepare(&mut self, sample_rate: u32, _max_block: usize) {
        if (self.chain.sample_rate() - sample_rate as f32).abs() > 0.5 {
            self.chain.set_sample_rate(sample_rate as f32);
        } else {
            self.chain.reset();
        }
        self.latency = self.chain.latency_samples();
    }

    fn process(&mut self, buf: &mut [f32]) {
        // try_lock: the UI thread may hold the inbox for a moment, and the audio thread must never wait.
        if let Ok(mut slot) = self.inbox.try_lock() {
            if let Some(p) = slot.take() {
                self.chain.set_params(&p);
                self.latency = self.chain.latency_samples();
            }
        }
        self.chain.process(buf);
    }

    fn latency_samples(&self) -> usize {
        self.latency
    }
}
