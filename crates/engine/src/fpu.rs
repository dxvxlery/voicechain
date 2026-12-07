//! Flush-to-zero / denormals-are-zero for audio threads.
//!
//! Decaying IIR tails reach denormal floats, which SSE handles in microcode at 10-100x the
//! normal cost: a silent input can suddenly push a callback past its deadline. FTZ/DAZ treat
//! them as zero instead, which is inaudible.

#[cfg(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse"))]
mod imp {
    const FTZ: u32 = 1 << 15;
    // DAZ is missing on some early 32-bit SSE CPUs, where setting it faults; every x86_64 CPU has it.
    #[cfg(target_arch = "x86_64")]
    const DAZ: u32 = 1 << 6;
    #[cfg(not(target_arch = "x86_64"))]
    const DAZ: u32 = 0;

    pub fn denormals_off() {
        let mut csr = 0u32;
        // SAFETY: stmxcsr only stores this thread's SSE control register into `csr`.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr as *mut u32, options(nostack, preserves_flags)) };
        let want = csr | FTZ | DAZ;
        if want != csr {
            // SAFETY: only the FTZ/DAZ mode bits change; exception masks and rounding stay as they were.
            unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &want as *const u32, options(nostack, readonly, preserves_flags)) };
        }
    }
}

#[cfg(not(all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse")))]
mod imp {
    pub fn denormals_off() {}
}

/// Sets FTZ and DAZ for the calling thread. Costs one register read when already set, so it is
/// fine to call at the top of every callback of a thread we do not own.
pub(crate) fn denormals_off() {
    imp::denormals_off();
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use std::hint::black_box;

    #[test]
    fn denormals_become_zero() {
        std::thread::spawn(|| {
            let tiny = black_box(1e-38f32);
            assert!(tiny * black_box(1e-3) != 0.0, "denormal results exist before the switch");
            super::denormals_off();
            // FTZ: a denormal result is flushed.
            assert_eq!(black_box(1e-38f32) * black_box(1e-3), 0.0);
            // DAZ: a denormal input is read as zero.
            let sub = f32::from_bits(black_box(1u32));
            assert_eq!(sub * black_box(1.0f32), 0.0);
            // Idempotent.
            super::denormals_off();
            assert_eq!(black_box(1e-38f32) * black_box(1e-3), 0.0);
        })
        .join()
        .unwrap();
    }
}
