//! Clean-room native Rust SIMD hot-function detour for `ClearBoundDescriptorSlots`
//! (`+0x4da9ec0`, 129 B — 908 self on render threads):
//!
//! Scans the contiguous 18 KiB pointer array `0xdb40..0x12180` (2,248 pointers)
//! in 64-byte AVX-512 (`_mm512_test_epi64_mask`) or 32-byte AVX2
//! (`_mm256_testz_si256`) chunks instead of 2,248 scalar qword loads + branches,
//! releasing and zeroing only non-null bound descriptor slots in exact ascending
//! index order.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::FunctionTarget;
#[cfg(windows)]
use super::RecompStatus;

pub const CLEAR_BOUND_SLOTS_RVA: usize = 0x4da_9ec0;

const CLEAR_SLOTS_PRE_RVA: usize = 0x4e8_aa10;
const RELEASE_BOUND_SLOT_RVA: usize = 0x4da_9f50;

pub(crate) const CLEAR_BOUND_SLOTS_PROLOGUE: &[u8] = &[
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce, 0xe8, 0x42, 0x0b,
    0x0e, 0x00, 0xbf, 0x40, 0xdb, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x2e,
];

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

type ClearPreFn = unsafe extern "win64" fn(*mut u8);
type ReleaseSlotFn = unsafe extern "win64" fn(*mut u8, usize);

pub const CLEAR_SLOTS_START: usize = 0xdb40;
pub const CLEAR_SLOTS_END: usize = 0x12180;
pub const CLEAR_SLOTS_COUNT: usize = (CLEAR_SLOTS_END - CLEAR_SLOTS_START) / 8; // 2,248 pointers
const _: () = assert!(CLEAR_SLOTS_COUNT.is_multiple_of(8));

pub(crate) fn targets() -> [FunctionTarget; 1] {
    [FunctionTarget {
        name: "ClearBoundDescriptorSlots",
        offset: CLEAR_BOUND_SLOTS_RVA,
        prologue: CLEAR_BOUND_SLOTS_PROLOGUE,
        replacement: recomp_clear_bound_descriptor_slots as *const () as usize,
    }]
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
#[allow(clippy::incompatible_msrv)]
unsafe fn clear_slots_avx512(ctx: *mut u8, release: ReleaseSlotFn) {
    use std::arch::x86_64::{__m512i, _mm512_loadu_si512, _mm512_test_epi64_mask};

    let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
    let mut i = 0usize;
    while i < CLEAR_SLOTS_COUNT {
        let p = unsafe { base_ptr.add(i) };
        let v = unsafe { _mm512_loadu_si512(p as *const __m512i) };
        let mut mask = _mm512_test_epi64_mask(v, v);
        while mask != 0 {
            let k = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let slot_ptr = unsafe { p.add(k) };
            let val = unsafe { slot_ptr.read() };
            if val != 0 {
                unsafe {
                    release(ctx, val);
                    slot_ptr.write(0);
                }
            }
        }
        i += 8;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn clear_slots_avx2(ctx: *mut u8, release: ReleaseSlotFn) {
    use std::arch::x86_64::{__m256i, _mm256_loadu_si256, _mm256_testz_si256};

    let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
    let mut i = 0usize;
    while i < CLEAR_SLOTS_COUNT {
        let p = unsafe { base_ptr.add(i) };
        let v = unsafe { _mm256_loadu_si256(p as *const __m256i) };
        if _mm256_testz_si256(v, v) == 0 {
            for k in 0..4 {
                let slot_ptr = unsafe { p.add(k) };
                let val = unsafe { slot_ptr.read() };
                if val != 0 {
                    unsafe {
                        release(ctx, val);
                        slot_ptr.write(0);
                    }
                }
            }
        }
        i += 4;
    }
}

unsafe fn clear_slots_scalar(ctx: *mut u8, release: ReleaseSlotFn) {
    let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
    for i in 0..CLEAR_SLOTS_COUNT {
        let slot_ptr = unsafe { base_ptr.add(i) };
        let val = unsafe { slot_ptr.read() };
        if val != 0 {
            unsafe {
                release(ctx, val);
                slot_ptr.write(0);
            }
        }
    }
}

#[allow(clippy::incompatible_msrv)]
pub extern "win64" fn recomp_clear_bound_descriptor_slots(ctx: *mut u8) {
    let base = IMAGE_BASE.load(Relaxed);
    // SAFETY: matches `+0x4da9ec0` (`call +0x4e8aa10`, then scan `0xdb40..0x12180`).
    unsafe {
        let pre: ClearPreFn = std::mem::transmute(base + CLEAR_SLOTS_PRE_RVA);
        pre(ctx);
        let release: ReleaseSlotFn = std::mem::transmute(base + RELEASE_BOUND_SLOT_RVA);
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("avx512f") {
                clear_slots_avx512(ctx, release);
                return;
            }
            if std::arch::is_x86_feature_detected!("avx2") {
                clear_slots_avx2(ctx, release);
                return;
            }
        }
        clear_slots_scalar(ctx, release);
    }
}

#[cfg(windows)]
pub(crate) unsafe fn apply(base: usize, size: usize, pool: &mut super::DetourPool) -> usize {
    IMAGE_BASE.store(base, Relaxed);

    let mut replaced = 0usize;
    for t in &targets() {
        // SAFETY: delegated to caller of `apply`.
        let status = unsafe { super::install_detour(base, size, pool, t) };
        match status {
            RecompStatus::Done => {
                replaced += 1;
                tracing::info!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    "kn-recomp [clear_slots]: replaced"
                );
            }
            RecompStatus::Differs => {
                tracing::warn!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    "kn-recomp [clear_slots]: prologue differs, skipped"
                );
            }
            RecompStatus::Failed(why) => {
                tracing::warn!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    why,
                    "kn-recomp [clear_slots]: detour install failed"
                );
            }
        }
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static RELEASED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    unsafe extern "win64" fn record_release(_ctx: *mut u8, val: usize) {
        RELEASED.lock().unwrap().push(val);
    }

    #[test]
    #[allow(clippy::incompatible_msrv)]
    fn clear_slots_simd_and_scalar_preserve_exact_order_zero_all_and_keep_canaries() {
        let mut ctx_words = vec![0usize; (CLEAR_SLOTS_END + 64) / 8];
        let ctx = ctx_words.as_mut_ptr() as *mut u8;
        let pre_canary_slot = (CLEAR_SLOTS_START / 8) - 1;
        let post_canary_slot = CLEAR_SLOTS_END / 8;
        ctx_words[pre_canary_slot] = 0xaaaa_bbbb;
        ctx_words[post_canary_slot] = 0xcccc_dddd;

        let base_ptr = unsafe { ctx.add(CLEAR_SLOTS_START) as *mut usize };
        let indices = [0usize, 3, 4, 7, 8, 17, 407, 408, 1025, CLEAR_SLOTS_COUNT - 1];
        let expected: Vec<usize> = (0..indices.len()).map(|k| 0x1000 + k).collect();

        // 1. Scalar reference pass
        for (k, &idx) in indices.iter().enumerate() {
            unsafe { base_ptr.add(idx).write(0x1000 + k) };
        }
        RELEASED.lock().unwrap().clear();
        unsafe { clear_slots_scalar(ctx, record_release) };
        assert_eq!(*RELEASED.lock().unwrap(), expected);
        for i in 0..CLEAR_SLOTS_COUNT {
            assert_eq!(unsafe { base_ptr.add(i).read() }, 0);
        }

        // 2. AVX2 pass
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            for (k, &idx) in indices.iter().enumerate() {
                unsafe { base_ptr.add(idx).write(0x1000 + k) };
            }
            RELEASED.lock().unwrap().clear();
            unsafe { clear_slots_avx2(ctx, record_release) };
            assert_eq!(*RELEASED.lock().unwrap(), expected);
            for i in 0..CLEAR_SLOTS_COUNT {
                assert_eq!(unsafe { base_ptr.add(i).read() }, 0);
            }
        }

        // 3. AVX-512 pass
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx512f") {
            for (k, &idx) in indices.iter().enumerate() {
                unsafe { base_ptr.add(idx).write(0x1000 + k) };
            }
            RELEASED.lock().unwrap().clear();
            unsafe { clear_slots_avx512(ctx, record_release) };
            assert_eq!(*RELEASED.lock().unwrap(), expected);
            for i in 0..CLEAR_SLOTS_COUNT {
                assert_eq!(unsafe { base_ptr.add(i).read() }, 0);
            }
        }

        // Verify surrounding context fields outside `0xdb40..0x12180` were untouched!
        let pre_after = unsafe { (ctx as *const usize).add(pre_canary_slot).read() };
        let post_after = unsafe { (ctx as *const usize).add(post_canary_slot).read() };
        assert_eq!(pre_after, 0xaaaa_bbbb);
        assert_eq!(post_after, 0xcccc_dddd);
    }
}
