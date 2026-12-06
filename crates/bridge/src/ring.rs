use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[repr(align(64))]
struct Padded(AtomicUsize);

struct Shared {
    head: Padded,
    tail: Padded,
    mask: usize,
    buf: Box<[UnsafeCell<f32>]>,
}

// Safety: the producer writes only slots between tail and head + capacity it owns,
// the consumer reads only slots between tail and head; ownership is handed over by
// the Release store / Acquire load of head and tail.
unsafe impl Sync for Shared {}

impl Shared {
    fn base(&self) -> *mut f32 {
        UnsafeCell::raw_get(self.buf.as_ptr())
    }
}

pub struct Producer {
    shared: Arc<Shared>,
    head: usize,
    cap: usize,
}

pub struct Consumer {
    shared: Arc<Shared>,
    tail: usize,
    cap: usize,
}

pub fn ring(capacity: usize) -> (Producer, Consumer) {
    let cap = capacity.max(2).next_power_of_two();
    let buf: Box<[UnsafeCell<f32>]> = (0..cap).map(|_| UnsafeCell::new(0.0)).collect();
    let shared = Arc::new(Shared {
        head: Padded(AtomicUsize::new(0)),
        tail: Padded(AtomicUsize::new(0)),
        mask: cap - 1,
        buf,
    });
    (
        Producer { shared: Arc::clone(&shared), head: 0, cap },
        Consumer { shared, tail: 0, cap },
    )
}

impl Producer {
    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn free(&self) -> usize {
        let tail = self.shared.tail.0.load(Ordering::Acquire);
        self.cap - self.head.wrapping_sub(tail)
    }

    pub fn push(&mut self, data: &[f32]) -> usize {
        let n = data.len().min(self.free());
        if n == 0 {
            return 0;
        }
        let start = self.head & self.shared.mask;
        let first = n.min(self.cap - start);
        unsafe {
            let base = self.shared.base();
            std::ptr::copy_nonoverlapping(data.as_ptr(), base.add(start), first);
            std::ptr::copy_nonoverlapping(data.as_ptr().add(first), base, n - first);
        }
        self.head = self.head.wrapping_add(n);
        self.shared.head.0.store(self.head, Ordering::Release);
        n
    }
}

impl Consumer {
    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn len(&self) -> usize {
        self.shared.head.0.load(Ordering::Acquire).wrapping_sub(self.tail)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn pop(&mut self, out: &mut [f32]) -> usize {
        let n = out.len().min(self.len());
        if n == 0 {
            return 0;
        }
        let start = self.tail & self.shared.mask;
        let first = n.min(self.cap - start);
        unsafe {
            let base = self.shared.base();
            std::ptr::copy_nonoverlapping(base.add(start), out.as_mut_ptr(), first);
            std::ptr::copy_nonoverlapping(base, out.as_mut_ptr().add(first), n - first);
        }
        self.advance(n);
        n
    }

    pub fn skip(&mut self, n: usize) -> usize {
        let n = n.min(self.len());
        if n > 0 {
            self.advance(n);
        }
        n
    }

    fn advance(&mut self, n: usize) {
        self.tail = self.tail.wrapping_add(n);
        self.shared.tail.0.store(self.tail, Ordering::Release);
    }
}
