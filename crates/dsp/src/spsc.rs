//! Lock-free single-producer single-consumer ring of `f32` samples.
//!
//! The audio thread pushes, a worker pops. Samples are stored as `AtomicU32` bits so the
//! ring needs no `unsafe`; the indices are free-running `u32` sample counters (the capacity
//! is a power of two, so they wrap together with the masks).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

struct Ring {
    buf: Box<[AtomicU32]>,
    mask: u32,
    /// Samples written so far (producer side).
    head: AtomicU32,
    /// Samples read so far (consumer side).
    tail: AtomicU32,
}

/// The writing end. Not `Clone`: there is exactly one producer.
pub struct Producer {
    ring: Arc<Ring>,
    head: u32,
    tail_cache: u32,
}

/// The reading end. Not `Clone`: there is exactly one consumer.
pub struct Consumer {
    ring: Arc<Ring>,
    tail: u32,
}

/// A ring holding at least `capacity` samples (rounded up to a power of two).
pub fn ring(capacity: usize) -> (Producer, Consumer) {
    let cap = capacity.clamp(2, 1 << 30).next_power_of_two();
    let ring = Arc::new(Ring {
        buf: (0..cap).map(|_| AtomicU32::new(0)).collect(),
        mask: cap as u32 - 1,
        head: AtomicU32::new(0),
        tail: AtomicU32::new(0),
    });
    (
        Producer { ring: Arc::clone(&ring), head: 0, tail_cache: 0 },
        Consumer { ring, tail: 0 },
    )
}

impl Producer {
    /// Writes as many samples as fit and returns how many; never blocks or allocates.
    pub fn push(&mut self, xs: &[f32]) -> usize {
        let cap = self.ring.mask + 1;
        let mut free = cap - self.head.wrapping_sub(self.tail_cache);
        if (free as usize) < xs.len() {
            self.tail_cache = self.ring.tail.load(Ordering::Acquire);
            free = cap - self.head.wrapping_sub(self.tail_cache);
        }
        let n = xs.len().min(free as usize);
        let mask = self.ring.mask;
        for (i, &x) in xs[..n].iter().enumerate() {
            let at = self.head.wrapping_add(i as u32) & mask;
            self.ring.buf[at as usize].store(x.to_bits(), Ordering::Relaxed);
        }
        self.head = self.head.wrapping_add(n as u32);
        self.ring.head.store(self.head, Ordering::Release);
        n
    }

    /// Samples written so far (wrapping).
    pub fn position(&self) -> u32 {
        self.head
    }
}

impl Consumer {
    /// Fills `out` completely if that many samples are waiting, otherwise leaves the ring alone.
    pub fn pop_exact(&mut self, out: &mut [f32]) -> bool {
        let head = self.ring.head.load(Ordering::Acquire);
        if (head.wrapping_sub(self.tail) as usize) < out.len() {
            return false;
        }
        let mask = self.ring.mask;
        for (i, o) in out.iter_mut().enumerate() {
            let at = self.tail.wrapping_add(i as u32) & mask;
            *o = f32::from_bits(self.ring.buf[at as usize].load(Ordering::Relaxed));
        }
        self.tail = self.tail.wrapping_add(out.len() as u32);
        self.ring.tail.store(self.tail, Ordering::Release);
        true
    }

    /// Samples waiting to be read.
    pub fn available(&self) -> u32 {
        self.ring.head.load(Ordering::Acquire).wrapping_sub(self.tail)
    }

    /// Drops up to `n` waiting samples and returns how many.
    pub fn skip(&mut self, n: u32) -> u32 {
        let n = n.min(self.available());
        self.tail = self.tail.wrapping_add(n);
        self.ring.tail.store(self.tail, Ordering::Release);
        n
    }

    /// Reads one sample if one is waiting.
    pub fn pop_one(&mut self) -> Option<f32> {
        if self.available() == 0 {
            return None;
        }
        let at = self.tail & self.ring.mask;
        let v = f32::from_bits(self.ring.buf[at as usize].load(Ordering::Relaxed));
        self.tail = self.tail.wrapping_add(1);
        self.ring.tail.store(self.tail, Ordering::Release);
        Some(v)
    }

    /// Drops everything waiting.
    pub fn clear(&mut self) {
        self.tail = self.ring.head.load(Ordering::Acquire);
        self.ring.tail.store(self.tail, Ordering::Release);
    }

    /// Samples read so far (wrapping).
    pub fn position(&self) -> u32 {
        self.tail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_across_wrap_and_refuses_overflow() {
        let (mut p, mut c) = ring(8);
        let mut next = 0.0f32;
        let mut expect = 0.0f32;
        let mut out = [0.0f32; 3];
        for _ in 0..50 {
            let xs = [next, next + 1.0];
            let n = p.push(&xs);
            next += n as f32;
            while c.pop_exact(&mut out) {
                for v in out {
                    assert_eq!(v, expect);
                    expect += 1.0;
                }
            }
        }
        assert!(expect > 90.0);
        // Full ring: the extra samples are refused, not written over unread ones.
        let (mut p, _c) = ring(4);
        assert_eq!(p.push(&[1.0; 6]), 4);
        assert_eq!(p.push(&[1.0]), 0);
    }

    #[test]
    fn works_across_threads() {
        let (mut p, mut c) = ring(64);
        let t = std::thread::spawn(move || {
            let mut sum = 0.0f64;
            let mut got = 0usize;
            let mut out = [0.0f32; 16];
            while got < 16_000 {
                if c.pop_exact(&mut out) {
                    sum += out.iter().map(|&v| v as f64).sum::<f64>();
                    got += out.len();
                } else {
                    std::thread::yield_now();
                }
            }
            sum
        });
        let mut i = 0u32;
        while i < 16_000 {
            let xs = [i as f32, (i + 1) as f32, (i + 2) as f32, (i + 3) as f32];
            if p.push(&xs) == 4 {
                i += 4;
            } else {
                std::thread::yield_now();
            }
        }
        let sum = t.join().unwrap();
        assert_eq!(sum, (0..16_000u64).sum::<u64>() as f64);
    }
}
