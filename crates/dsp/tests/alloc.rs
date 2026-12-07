//! Аудиопоток не должен выделять память: set_params и process цепочки проходят без аллокаций.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use voicechain_dsp::{Chain, ChainParams, Lookahead, MicModel, Room, SatMode, Stage, STAGES};

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    if ARMED.with(Cell::get) {
        COUNT.with(|c| c.set(c.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Считает аллокации только в текущем потоке, чтобы не мешал тестовый раннер.
fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    COUNT.with(Cell::get)
}

const SR: f32 = 48_000.0;
const MAX_BLOCK: usize = 2048;

fn variant(i: usize) -> ChainParams {
    let mut p = ChainParams { bypass: [false; STAGES], ..ChainParams::default() };
    // Каждый четвёртый вариант выключает параллельную компрессию и коррекцию микрофона.
    if i % 4 == 3 {
        p.bypass[Stage::Parallel as usize] = true;
        p.bypass[Stage::Mic as usize] = true;
    }
    p.mic.model = MicModel::ALL[i % MicModel::ALL.len()];
    p.mic.room = Room::ALL[i % Room::ALL.len()];
    p.mic.strength = (i * 37 % 101) as f32;
    p.mic.proximity = (i * 53 % 101) as f32;
    p.parallel.drive = (i * 29 % 101) as f32;
    p.parallel.blend = (i * 41 % 101) as f32;
    p.parallel.tone = (i * 17 % 101) as f32;
    p.parallel.speed = (i * 23 % 101) as f32;
    p.saturation.mode = [SatMode::Tape, SatMode::Tube, SatMode::Hard][i % 3];
    p.limiter.lookahead = [Lookahead::Off, Lookahead::OneMs, Lookahead::SevenMs][i % 3];
    p.tone_after_dynamics = i % 5 < 2;
    p.denoise_after_dynamics = i % 7 < 3;
    p.input_gain_db = (i % 13) as f32 - 6.0;
    p
}

#[test]
fn chain_does_not_allocate_on_audio_thread() {
    // Счётчик действительно видит выделения в этом потоке.
    assert!(allocations(|| drop(std::hint::black_box(Vec::<u8>::with_capacity(16)))) > 0);
    let mut chain = Chain::new(SR);
    let mut p = variant(0);
    chain.set_params(&p);
    chain.set_sample_rate(SR);

    let mut buf = vec![0.0f32; MAX_BLOCK];
    let mut phase = 0u32;
    let sizes = [1usize, 7, 64, 97, 255, 256, 257, 480, 512, 1000, 1024, MAX_BLOCK];

    // Два прохода: и первые блоки после подготовки, и повторные не должны выделять память.
    for pass in 0..2 {
        let n = allocations(|| {
            for i in 0..120 {
                p = variant(i);
                chain.set_params(&p);
                let len = sizes[i % sizes.len()];
                for x in buf[..len].iter_mut() {
                    phase = phase.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *x = ((phase >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.6;
                }
                chain.process(&mut buf[..len]);
                // Повтор того же блока с теми же параметрами.
                chain.set_params(&p);
                chain.process(&mut buf[..len]);
            }
        });
        assert_eq!(n, 0, "проход {pass}: аллокаций на аудиопотоке: {n}");
    }
}
