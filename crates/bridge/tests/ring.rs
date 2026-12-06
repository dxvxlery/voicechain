use std::thread;
use voicechain_bridge::ring;

#[test]
fn capacity_rounds_up_to_power_of_two() {
    let (p, c) = ring(5);
    assert_eq!(p.capacity(), 8);
    assert_eq!(c.capacity(), 8);
    let (p, _c) = ring(0);
    assert_eq!(p.capacity(), 2);
}

#[test]
fn push_stops_when_full() {
    let (mut p, c) = ring(8);
    let data: Vec<f32> = (0..10).map(|i| i as f32).collect();
    assert_eq!(p.push(&data), 8);
    assert_eq!(p.free(), 0);
    assert_eq!(p.push(&[1.0]), 0);
    assert_eq!(c.len(), 8);
}

#[test]
fn pop_on_empty_returns_nothing() {
    let (mut p, mut c) = ring(8);
    let mut out = [0.0f32; 4];
    assert_eq!(c.pop(&mut out), 0);
    assert!(c.is_empty());
    p.push(&[1.0, 2.0, 3.0]);
    assert_eq!(c.pop(&mut out), 3);
    assert_eq!(&out[..3], &[1.0, 2.0, 3.0]);
    assert_eq!(c.len(), 0);
    assert_eq!(c.pop(&mut out), 0);
    assert_eq!(p.free(), 8);
}

#[test]
fn wraps_around_keeping_order() {
    let (mut p, mut c) = ring(16);
    let mut next_in = 0u32;
    let mut next_out = 0u32;
    let mut out = [0.0f32; 16];
    for i in 0..5000 {
        let n = i % 7 + 1;
        let data: Vec<f32> = (0..n).map(|k| (next_in + k as u32) as f32).collect();
        next_in += p.push(&data) as u32;
        let m = i % 5 + 1;
        let got = c.pop(&mut out[..m]);
        for &v in &out[..got] {
            assert_eq!(v, next_out as f32);
            next_out += 1;
        }
    }
    let got = c.pop(&mut out);
    for &v in &out[..got] {
        assert_eq!(v, next_out as f32);
        next_out += 1;
    }
    assert_eq!(next_in, next_out);
}

#[test]
fn skip_drops_oldest() {
    let (mut p, mut c) = ring(8);
    p.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(c.skip(2), 2);
    let mut out = [0.0f32; 8];
    assert_eq!(c.pop(&mut out), 4);
    assert_eq!(&out[..4], &[3.0, 4.0, 5.0, 6.0]);
    assert_eq!(c.skip(10), 0);
}

#[test]
fn producer_and_consumer_race_without_losing_order() {
    const N: usize = 1_000_000;
    let (mut p, mut c) = ring(1024);
    let writer = thread::spawn(move || {
        let mut next = 0usize;
        let mut buf = [0.0f32; 97];
        while next < N {
            let n = buf.len().min(N - next);
            for (i, v) in buf[..n].iter_mut().enumerate() {
                *v = (next + i) as f32;
            }
            let mut off = 0;
            while off < n {
                let k = p.push(&buf[off..n]);
                off += k;
                if k == 0 {
                    thread::yield_now();
                }
            }
            next += n;
        }
    });
    let mut expect = 0usize;
    let mut out = [0.0f32; 61];
    while expect < N {
        let k = c.pop(&mut out);
        if k == 0 {
            thread::yield_now();
            continue;
        }
        for &v in &out[..k] {
            assert_eq!(v, expect as f32);
            expect += 1;
        }
    }
    writer.join().unwrap();
    assert!(c.is_empty());
}
