use crate::FLOOR_DB;

const BLOCKS: usize = 30;
const MOMENTARY_BLOCKS: usize = 4;

#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn pre_filter(fs: f64) -> Biquad {
    let f0 = 1681.974450955533;
    let gain_db = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let vh = 10f64.powf(gain_db / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    Biquad {
        b0: (vh + vb * k / q + k * k) / a0,
        b1: 2.0 * (k * k - vh) / a0,
        b2: (vh - vb * k / q + k * k) / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
        z1: 0.0,
        z2: 0.0,
    }
}

fn rlb_filter(fs: f64) -> Biquad {
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    Biquad {
        b0: 1.0,
        b1: -2.0,
        b2: 1.0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
        z1: 0.0,
        z2: 0.0,
    }
}

pub struct LoudnessMeter {
    pre: Biquad,
    rlb: Biquad,
    block_len: usize,
    acc: f64,
    acc_n: usize,
    blocks: [f64; BLOCKS],
    head: usize,
    count: usize,
}

impl LoudnessMeter {
    pub fn new(sample_rate: u32) -> Self {
        let fs = sample_rate.max(1) as f64;
        Self {
            pre: pre_filter(fs),
            rlb: rlb_filter(fs),
            block_len: ((fs * 0.1).round() as usize).max(1),
            acc: 0.0,
            acc_n: 0,
            blocks: [0.0; BLOCKS],
            head: 0,
            count: 0,
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            let x = if s.is_finite() { s as f64 } else { 0.0 };
            let y = self.rlb.run(self.pre.run(x));
            self.acc += y * y;
            self.acc_n += 1;
            if self.acc_n == self.block_len {
                self.blocks[self.head] = self.acc / self.block_len as f64;
                self.head = (self.head + 1) % BLOCKS;
                self.count = (self.count + 1).min(BLOCKS);
                self.acc = 0.0;
                self.acc_n = 0;
            }
        }
        if !self.pre.z1.is_finite() || !self.rlb.z1.is_finite() {
            self.pre.z1 = 0.0;
            self.pre.z2 = 0.0;
            self.rlb.z1 = 0.0;
            self.rlb.z2 = 0.0;
        }
    }

    pub fn momentary_lufs(&self) -> f32 {
        self.window(MOMENTARY_BLOCKS)
    }

    pub fn short_term_lufs(&self) -> f32 {
        self.window(BLOCKS)
    }

    fn window(&self, want: usize) -> f32 {
        let n = want.min(self.count);
        if n == 0 {
            return FLOOR_DB;
        }
        let mut sum = 0.0;
        for i in 0..n {
            sum += self.blocks[(self.head + BLOCKS - 1 - i) % BLOCKS];
        }
        let ms = sum / n as f64;
        if ms <= 0.0 {
            return FLOOR_DB;
        }
        ((-0.691 + 10.0 * ms.log10()) as f32).max(FLOOR_DB)
    }
}
