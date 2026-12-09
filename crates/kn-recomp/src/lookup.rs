//! Clean-room native Rust SIMD hot-function detours for hot compact lookup functions:
//!
//! - `LookupShaderParamSet` (`+0x1d7580`, 94 B — #18 hottest self across both
//!   render and worker threads): inlines the 2-level call chain
//!   `+0x4f42210` → `+0x4f42240` directly into the entry loop and hoists the
//!   30-bit key mask once per call.
//! - `OpenHashLookupU32` (`+0x47dc0`, 161 B — #29 hottest self): replaces
//!   convoluted pointer-subtraction linear probing with clean `(idx + 1) & mask`
//!   power-of-two probing.

use super::FunctionTarget;
#[cfg(windows)]
use super::RecompStatus;

pub const LOOKUP_SHADER_PARAM_RVA: usize = 0x1d_7580;
pub const OPEN_HASH_LOOKUP_U32_RVA: usize = 0x04_7dc0;

pub(crate) const LOOKUP_SHADER_PARAM_PROLOGUE: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x66, 0x85, 0xd2,
    0x74, 0x44, 0x0f, 0xb7, 0xda, 0x44, 0x89, 0xc6, 0x48, 0x89, 0xcf, 0x45,
];

pub(crate) const OPEN_HASH_LOOKUP_U32_PROLOGUE: &[u8] = &[
    0x56, 0x83, 0x79, 0x1c, 0x00, 0x74, 0x6a, 0x83, 0xfa, 0xff, 0x0f, 0x84,
    0x84, 0x00, 0x00, 0x00, 0x44, 0x8b, 0x49, 0x18, 0x45, 0x85, 0xc9, 0x74,
];

pub(crate) fn targets() -> [FunctionTarget; 2] {
    [
        FunctionTarget {
            name: "LookupShaderParamSet",
            offset: LOOKUP_SHADER_PARAM_RVA,
            prologue: LOOKUP_SHADER_PARAM_PROLOGUE,
            replacement: recomp_lookup_shader_param as *const () as usize,
        },
        FunctionTarget {
            name: "OpenHashLookupU32",
            offset: OPEN_HASH_LOOKUP_U32_RVA,
            prologue: OPEN_HASH_LOOKUP_U32_PROLOGUE,
            replacement: recomp_open_hash_lookup_u32 as *const () as usize,
        },
    ]
}

/// Replaces `FUN_1401d7580` (inlining `FUN_144f42210` and `FUN_144f42240`).
///
/// Scans `count` entries in `array`; for each entry dereferences
/// `table = *(*array[i] + 0xc98) + 8`, searches `table`'s inline key/value
/// pairs `(packed_key, val)` for `(packed_key >> 2) == (key & 0x3fff_ffff)`,
/// and returns `1` as soon as a valid entry (`(packed_key & 3) == 0` and
/// `val != u32::MAX`) is found.
///
/// Optimized for single-channel DDR5 and Zen 4/5 AVX-512:
/// - Prefetches `array[i + 1]` ahead of the triple pointer chase.
/// - Scans `8` `(packed_key, val)` pairs (`64` bytes = 1 full cache line) per
///   cycle on AVX-512 (with fault-suppressing masked tail load for `1..7`
///   trailing pairs) or `4` pairs (`32` bytes) per cycle on AVX2.
#[allow(clippy::incompatible_msrv)]
pub extern "win64" fn recomp_lookup_shader_param(
    array: *const *const *const u8,
    count: u16,
    key: u32,
) -> u8 {
    if count == 0 {
        return 0;
    }
    let needle = key & 0x3fff_ffff;
    // SAFETY: `array` holds `count` valid double-indirected parameter tables.
    unsafe {
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("avx512f") {
                return lookup_shader_param_avx512(array, usize::from(count), needle);
            }
            if std::arch::is_x86_feature_detected!("avx2") {
                return lookup_shader_param_avx2(array, usize::from(count), needle);
            }
        }
        lookup_shader_param_scalar(array, usize::from(count), needle)
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
#[allow(clippy::incompatible_msrv)]
unsafe fn lookup_shader_param_avx512(
    array: *const *const *const u8,
    count: usize,
    needle: u32,
) -> u8 {
    use std::arch::x86_64::{
        _MM_HINT_T0, __m512i, _mm_prefetch, _mm512_loadu_si512, _mm512_mask_cmpeq_epi32_mask,
        _mm512_maskz_loadu_epi32, _mm512_set1_epi32, _mm512_srli_epi32,
    };

    let needle_vec = _mm512_set1_epi32(needle as i32);
    for i in 0..count {
        if i + 1 < count {
            let next_slot = unsafe { *array.add(i + 1) };
            _mm_prefetch(next_slot as *const i8, _MM_HINT_T0);
        }
        let obj = unsafe { *(*array.add(i)) };
        let table = unsafe { (obj.add(0xc98) as *const *const u8).read().add(8) };
        let n = unsafe { table.add(3).read() } as usize;
        if n == 0 {
            continue;
        }
        let off = unsafe { (table.add(0x0e) as *const u16).read() } as usize;
        let pairs = unsafe { table.add(off) as *const u32 };

        let mut j = 0usize;
        let mut terminated = false;
        while j + 8 <= n {
            let base = unsafe { pairs.add(j * 2) };
            if j + 16 <= n {
                unsafe { _mm_prefetch(base.add(16) as *const i8, _MM_HINT_T0) };
            }
            let v = unsafe { _mm512_loadu_si512(base as *const __m512i) };
            let shifted = _mm512_srli_epi32::<2>(v);
            let m = _mm512_mask_cmpeq_epi32_mask(0x5555, shifted, needle_vec);
            if m != 0 {
                let lane = m.trailing_zeros() as usize;
                let packed = unsafe { base.add(lane).read() };
                if (packed & 3) == 0 && unsafe { base.add(lane + 1).read() } != u32::MAX {
                    return 1;
                }
                terminated = true;
                break;
            }
            j += 8;
        }

        if !terminated && j < n {
            let rem = n - j;
            let elem_mask = ((1u32 << (rem * 2)) - 1) as u16;
            let key_lanes = elem_mask & 0x5555;
            let base = unsafe { pairs.add(j * 2) };
            let v = unsafe { _mm512_maskz_loadu_epi32(elem_mask, base as *const i32) };
            let shifted = _mm512_srli_epi32::<2>(v);
            let m = _mm512_mask_cmpeq_epi32_mask(key_lanes, shifted, needle_vec);
            if m != 0 {
                let lane = m.trailing_zeros() as usize;
                let packed = unsafe { base.add(lane).read() };
                if (packed & 3) == 0 && unsafe { base.add(lane + 1).read() } != u32::MAX {
                    return 1;
                }
            }
        }
    }
    0
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn lookup_shader_param_avx2(
    array: *const *const *const u8,
    count: usize,
    needle: u32,
) -> u8 {
    use std::arch::x86_64::{
        _MM_HINT_T0, __m256i, _mm_prefetch, _mm256_castsi256_ps, _mm256_cmpeq_epi32,
        _mm256_loadu_si256, _mm256_movemask_ps, _mm256_set1_epi32, _mm256_srli_epi32,
    };

    let needle_vec = _mm256_set1_epi32(needle as i32);
    for i in 0..count {
        if i + 1 < count {
            let next_slot = unsafe { *array.add(i + 1) };
            _mm_prefetch(next_slot as *const i8, _MM_HINT_T0);
        }
        let obj = unsafe { *(*array.add(i)) };
        let table = unsafe { (obj.add(0xc98) as *const *const u8).read().add(8) };
        let n = unsafe { table.add(3).read() } as usize;
        if n == 0 {
            continue;
        }
        let off = unsafe { (table.add(0x0e) as *const u16).read() } as usize;
        let pairs = unsafe { table.add(off) as *const u32 };

        let mut j = 0usize;
        let mut terminated = false;
        while j + 4 <= n {
            let base = unsafe { pairs.add(j * 2) };
            let v = unsafe { _mm256_loadu_si256(base as *const __m256i) };
            let shifted = _mm256_srli_epi32::<2>(v);
            let m = (_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(
                shifted, needle_vec,
            ))) as u32)
                & 0x55;
            if m != 0 {
                let lane = m.trailing_zeros() as usize;
                let packed = unsafe { base.add(lane).read() };
                if (packed & 3) == 0 && unsafe { base.add(lane + 1).read() } != u32::MAX {
                    return 1;
                }
                terminated = true;
                break;
            }
            j += 4;
        }

        if !terminated {
            while j < n {
                let packed = unsafe { pairs.add(j * 2).read() };
                if (packed >> 2) == needle {
                    if (packed & 3) == 0 && unsafe { pairs.add(j * 2 + 1).read() } != u32::MAX {
                        return 1;
                    }
                    break;
                }
                j += 1;
            }
        }
    }
    0
}

unsafe fn lookup_shader_param_scalar(
    array: *const *const *const u8,
    count: usize,
    needle: u32,
) -> u8 {
    for i in 0..count {
        let obj = unsafe { *(*array.add(i)) };
        let table = unsafe { (obj.add(0xc98) as *const *const u8).read().add(8) };
        let n = unsafe { table.add(3).read() } as usize;
        if n == 0 {
            continue;
        }
        let off = unsafe { (table.add(0x0e) as *const u16).read() } as usize;
        let pairs = unsafe { table.add(off) as *const u32 };
        for j in 0..n {
            let packed = unsafe { pairs.add(j * 2).read() };
            if (packed >> 2) == needle {
                if (packed & 3) == 0 && unsafe { pairs.add(j * 2 + 1).read() } != u32::MAX {
                    return 1;
                }
                break;
            }
        }
    }
    0
}

/// Replaces `FUN_140047dc0`: open-addressed power-of-two `u32 -> u32` lookup
/// with direct-index / single-element fast paths when `[map + 0x1c] == 0`.
///
/// On AVX-512 / AVX2 hosts, probes up to 8 buckets (`64` bytes = 1 full cache
/// line) or 4 buckets (`32` bytes) per iteration instead of scalar slot-by-slot
/// branches.
#[allow(clippy::incompatible_msrv)]
pub extern "win64" fn recomp_open_hash_lookup_u32(
    map: *const u8,
    key: u32,
    out_val: *mut u32,
) -> u8 {
    // SAFETY: `map` and `out_val` follow the title's `FUN_140047dc0` contract.
    unsafe {
        if (map.add(0x1c) as *const u32).read() != 0 {
            if key == u32::MAX {
                return 0;
            }
            let cap = (map.add(0x18) as *const u32).read();
            if cap == 0 {
                return 0;
            }
            let entries = (map.add(0x20) as *const *const u32).read();
            #[cfg(target_arch = "x86_64")]
            {
                if std::arch::is_x86_feature_detected!("avx512f") {
                    return open_hash_probe_avx512(entries, cap, key, out_val);
                }
                if std::arch::is_x86_feature_detected!("avx2") {
                    return open_hash_probe_avx2(entries, cap, key, out_val);
                }
            }
            return open_hash_probe_scalar(entries, cap, key, out_val);
        }

        // Direct-indexed / single-entry mode (`[map + 0x1c] == 0`).
        let count = (map.add(0x6c) as *const u16).read() as u32;
        if count == 1 {
            if key == 0 {
                out_val.write(0);
                return 1;
            }
            let inner = (map.add(0x28) as *const *const u8).read();
            if (inner.add(0x1c) as *const u32).read() == key {
                out_val.write(0);
                return 1;
            }
            return 0;
        }
        if count > key {
            out_val.write(key);
            return 1;
        }
        0
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
#[allow(clippy::incompatible_msrv)]
unsafe fn open_hash_probe_avx512(
    entries: *const u32,
    cap: u32,
    key: u32,
    out_val: *mut u32,
) -> u8 {
    use std::arch::x86_64::{
        __m512i, _mm512_loadu_si512, _mm512_mask_cmpeq_epi32_mask, _mm512_maskz_loadu_epi32,
        _mm512_set1_epi32,
    };

    let mask = cap.wrapping_sub(1);
    let cap_usize = cap as usize;
    let key_vec = _mm512_set1_epi32(key as i32);
    let empty_vec = _mm512_set1_epi32(-1);
    let mut idx = key & mask;

    loop {
        let idx_usize = idx as usize;
        let base = unsafe { entries.add(idx_usize * 2) };
        if idx_usize + 8 <= cap_usize {
            let v = unsafe { _mm512_loadu_si512(base as *const __m512i) };
            let key_mask = _mm512_mask_cmpeq_epi32_mask(0x5555, v, key_vec);
            let empty_mask = _mm512_mask_cmpeq_epi32_mask(0x5555, v, empty_vec);
            if (key_mask | empty_mask) != 0 {
                if key_mask.trailing_zeros() < empty_mask.trailing_zeros() {
                    let lane = key_mask.trailing_zeros() as usize;
                    unsafe { out_val.write(base.add(lane + 1).read()) };
                    return 1;
                }
                return 0;
            }
            idx = idx.wrapping_add(8) & mask;
        } else {
            let rem = cap_usize - idx_usize;
            let elem_mask = ((1u32 << (rem * 2)) - 1) as u16;
            let key_lanes = elem_mask & 0x5555;
            let v = unsafe { _mm512_maskz_loadu_epi32(elem_mask, base as *const i32) };
            let key_mask = _mm512_mask_cmpeq_epi32_mask(key_lanes, v, key_vec);
            let empty_mask = _mm512_mask_cmpeq_epi32_mask(key_lanes, v, empty_vec);
            if (key_mask | empty_mask) != 0 {
                if key_mask.trailing_zeros() < empty_mask.trailing_zeros() {
                    let lane = key_mask.trailing_zeros() as usize;
                    unsafe { out_val.write(base.add(lane + 1).read()) };
                    return 1;
                }
                return 0;
            }
            idx = idx.wrapping_add(rem as u32) & mask;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn open_hash_probe_avx2(
    entries: *const u32,
    cap: u32,
    key: u32,
    out_val: *mut u32,
) -> u8 {
    use std::arch::x86_64::{
        __m256i, _mm256_castsi256_ps, _mm256_cmpeq_epi32, _mm256_loadu_si256,
        _mm256_movemask_ps, _mm256_set1_epi32,
    };

    let mask = cap.wrapping_sub(1);
    let cap_usize = cap as usize;
    let key_vec = _mm256_set1_epi32(key as i32);
    let empty_vec = _mm256_set1_epi32(-1);
    let mut idx = key & mask;

    loop {
        let idx_usize = idx as usize;
        let base = unsafe { entries.add(idx_usize * 2) };
        if idx_usize + 4 <= cap_usize {
            let v = unsafe { _mm256_loadu_si256(base as *const __m256i) };
            let key_mask = (_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(
                v, key_vec,
            ))) as u32)
                & 0x55;
            let empty_mask = (_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(
                v, empty_vec,
            ))) as u32)
                & 0x55;
            if (key_mask | empty_mask) != 0 {
                if key_mask.trailing_zeros() < empty_mask.trailing_zeros() {
                    let lane = key_mask.trailing_zeros() as usize;
                    unsafe { out_val.write(base.add(lane + 1).read()) };
                    return 1;
                }
                return 0;
            }
            idx = idx.wrapping_add(4) & mask;
        } else {
            let k = unsafe { base.read() };
            if k == u32::MAX {
                return 0;
            }
            if k == key {
                unsafe { out_val.write(base.add(1).read()) };
                return 1;
            }
            idx = idx.wrapping_add(1) & mask;
        }
    }
}

unsafe fn open_hash_probe_scalar(
    entries: *const u32,
    cap: u32,
    key: u32,
    out_val: *mut u32,
) -> u8 {
    let mask = cap.wrapping_sub(1);
    let mut idx = key & mask;
    loop {
        let k = unsafe { entries.add((idx as usize) * 2).read() };
        if k == u32::MAX {
            return 0;
        }
        if k == key {
            unsafe { out_val.write(entries.add((idx as usize) * 2 + 1).read()) };
            return 1;
        }
        idx = idx.wrapping_add(1) & mask;
    }
}

#[cfg(windows)]
pub(crate) unsafe fn apply(base: usize, size: usize, pool: &mut super::DetourPool) -> usize {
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
                    "kn-recomp [lookup]: replaced"
                );
            }
            RecompStatus::Differs => {
                tracing::warn!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    "kn-recomp [lookup]: prologue differs, skipped"
                );
            }
            RecompStatus::Failed(why) => {
                tracing::warn!(
                    func = t.name,
                    offset = format_args!("{:#x}", t.offset),
                    why,
                    "kn-recomp [lookup]: detour install failed"
                );
            }
        }
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_shader_param_matches_inlined_table_semantics() {
        let mut table_mem = vec![0u8; 64];
        let t = unsafe { table_mem.as_mut_ptr().add(8) };
        unsafe {
            t.add(3).write(3);
            (t.add(0x0e) as *mut u16).write(0x10);
            let pairs = t.add(0x10) as *mut u32;
            pairs.add(0).write((10 << 2) | 1);
            pairs.add(1).write(7);
            pairs.add(2).write(20 << 2);
            pairs.add(3).write(u32::MAX);
            pairs.add(4).write(30 << 2);
            pairs.add(5).write(99);
        }

        let mut obj = vec![0u8; 0xd00];
        unsafe {
            (obj.as_mut_ptr().add(0xc98) as *mut *mut u8).write(table_mem.as_mut_ptr());
        }
        let obj_ptr: *const u8 = obj.as_ptr();
        let entry_ptr: *const *const u8 = &obj_ptr;
        let arr = [entry_ptr];

        assert_eq!(recomp_lookup_shader_param(arr.as_ptr(), 0, 30), 0);
        assert_eq!(recomp_lookup_shader_param(arr.as_ptr(), 1, 10), 0);
        assert_eq!(recomp_lookup_shader_param(arr.as_ptr(), 1, 20), 0);
        assert_eq!(recomp_lookup_shader_param(arr.as_ptr(), 1, 30 | 0xc000_0000), 1);
        assert_eq!(recomp_lookup_shader_param(arr.as_ptr(), 1, 40), 0);
    }

    #[test]
    #[allow(clippy::incompatible_msrv)]
    fn lookup_shader_param_simd_tiers_match_scalar_across_all_lengths_and_break_rules() {
        for n in 0u8..=25 {
            // Allocate exact byte length (`8 + 0x10 + n * 8`) so any out-of-bounds
            // read past `n` pairs cannot accidentally match trailing sentinel data.
            let mut t0_mem = vec![0xffu8; 8 + 0x10 + usize::from(n) * 8];
            let mut t1_mem = vec![0u8; 8 + 0x10 + 16];
            unsafe {
                let t0 = t0_mem.as_mut_ptr().add(8);
                t0.add(3).write(n);
                (t0.add(0x0e) as *mut u16).write(0x10);
                let p0 = t0.add(0x10) as *mut u32;
                for j in 0..usize::from(n) {
                    let key_id = (100 + j) as u32;
                    // Make slot 2 invalid via low bits, slot 9 invalid via u32::MAX,
                    // and if `n > 12`, put a duplicate of slot 2's key at slot 12:
                    // scalar `break` on slot 2 MUST prevent matching slot 12 in t0,
                    // while still allowing t1 to match key 102!
                    let (packed, val) = if j == 2 {
                        ((key_id << 2) | 2, 42)
                    } else if j == 9 {
                        (key_id << 2, u32::MAX)
                    } else if j == 12 {
                        (102 << 2, 777)
                    } else {
                        (key_id << 2, (j as u32) + 1)
                    };
                    p0.add(j * 2).write(packed);
                    p0.add(j * 2 + 1).write(val);
                }

                // Second table `t1` holds valid fallback for key 999 (and NOT 102).
                let t1 = t1_mem.as_mut_ptr().add(8);
                t1.add(3).write(1);
                (t1.add(0x0e) as *mut u16).write(0x10);
                let p1 = t1.add(0x10) as *mut u32;
                p1.add(0).write(999 << 2);
                p1.add(1).write(1234);
            }

            let mut obj0 = vec![0u8; 0xd00];
            let mut obj1 = vec![0u8; 0xd00];
            unsafe {
                (obj0.as_mut_ptr().add(0xc98) as *mut *mut u8).write(t0_mem.as_mut_ptr());
                (obj1.as_mut_ptr().add(0xc98) as *mut *mut u8).write(t1_mem.as_mut_ptr());
            }
            let obj0_ptr: *const u8 = obj0.as_ptr();
            let obj1_ptr: *const u8 = obj1.as_ptr();
            let e0: *const *const u8 = &obj0_ptr;
            let e1: *const *const u8 = &obj1_ptr;
            let arr = [e0, e1];

            for probe_key in (98u32..=130).chain([999, 1000]) {
                let needle = probe_key & 0x3fff_ffff;
                let expected = unsafe { lookup_shader_param_scalar(arr.as_ptr(), 2, needle) };
                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("avx2") {
                    let got_avx2 = unsafe { lookup_shader_param_avx2(arr.as_ptr(), 2, needle) };
                    assert_eq!(got_avx2, expected, "AVX2 mismatch for n={n}, key={probe_key}");
                }
                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("avx512f") {
                    let got_avx512 =
                        unsafe { lookup_shader_param_avx512(arr.as_ptr(), 2, needle) };
                    assert_eq!(
                        got_avx512, expected,
                        "AVX-512 mismatch for n={n}, key={probe_key}"
                    );
                }
                assert_eq!(
                    recomp_lookup_shader_param(arr.as_ptr(), 2, probe_key | 0x8000_0000),
                    expected
                );
            }
        }
    }

    #[test]
    fn open_hash_lookup_covers_hash_probe_wraparound_and_direct_modes() {
        let mut entries = [u32::MAX; 8];
        entries[3 * 2] = 3;
        entries[3 * 2 + 1] = 300;
        entries[0] = 7;
        entries[1] = 700;

        let mut map_words = [0u64; 16];
        let map = map_words.as_mut_ptr() as *mut u8;
        unsafe {
            (map.add(0x1c) as *mut u32).write(1);
            (map.add(0x18) as *mut u32).write(4);
            (map.add(0x20) as *mut *const u32).write(entries.as_ptr());
        }
        let mut out = 0u32;
        assert_eq!(recomp_open_hash_lookup_u32(map, 7, &mut out), 1);
        assert_eq!(out, 700);
        assert_eq!(recomp_open_hash_lookup_u32(map, 11, &mut out), 0);
        assert_eq!(recomp_open_hash_lookup_u32(map, u32::MAX, &mut out), 0);

        unsafe {
            (map.add(0x1c) as *mut u32).write(0);
            (map.add(0x6c) as *mut u16).write(5);
        }
        assert_eq!(recomp_open_hash_lookup_u32(map, 4, &mut out), 1);
        assert_eq!(out, 4);
        assert_eq!(recomp_open_hash_lookup_u32(map, 5, &mut out), 0);

        let mut inner_words = [0u64; 4];
        let inner = inner_words.as_mut_ptr() as *mut u8;
        unsafe {
            (inner.add(0x1c) as *mut u32).write(0xabc);
            (map.add(0x6c) as *mut u16).write(1);
            (map.add(0x28) as *mut *const u8).write(inner);
        }
        out = 999;
        assert_eq!(recomp_open_hash_lookup_u32(map, 0, &mut out), 1);
        assert_eq!(out, 0);
        out = 999;
        assert_eq!(recomp_open_hash_lookup_u32(map, 0xabc, &mut out), 1);
        assert_eq!(out, 0);
        assert_eq!(recomp_open_hash_lookup_u32(map, 0xdef, &mut out), 0);
    }

    #[test]
    #[allow(clippy::incompatible_msrv)]
    fn open_hash_probe_simd_tiers_match_scalar_across_wraparound_and_collisions() {
        for cap in [2u32, 4, 8, 16, 32] {
            let cap_usize = cap as usize;
            let mask = cap - 1;
            let mut entries = vec![u32::MAX; cap_usize * 2];

            // Insert ~70% load factor with deliberate multi-slot collision chains
            // starting near `cap - 3` so probes wrap across `[cap - 3 .. cap) -> [0 .. 9)`.
            let mut inserted = Vec::new();
            let fill = (cap_usize * 3 / 4).max(1);
            for step in 0..fill {
                let home = ((cap_usize + step) - (3.min(cap_usize))) % cap_usize;
                let key = (home as u32) + ((step as u32 + 1) * cap);
                let val = 10_000 + step as u32;
                let mut slot = key & mask;
                while entries[(slot as usize) * 2] != u32::MAX {
                    slot = (slot + 1) & mask;
                }
                entries[(slot as usize) * 2] = key;
                entries[(slot as usize) * 2 + 1] = val;
                inserted.push((key, val));
            }

            // Probe all inserted keys PLUS non-existent keys hashing to every slot `0..cap`.
            let mut probes: Vec<u32> = inserted.iter().map(|&(k, _)| k).collect();
            for h in 0..cap {
                probes.push(h + 99 * cap);
                probes.push(h);
            }

            for key in probes {
                let mut exp_val = 0xdead_beefu32;
                let exp_hit =
                    unsafe { open_hash_probe_scalar(entries.as_ptr(), cap, key, &mut exp_val) };

                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("avx2") {
                    let mut got_val = 0xdead_beefu32;
                    let got_hit =
                        unsafe { open_hash_probe_avx2(entries.as_ptr(), cap, key, &mut got_val) };
                    assert_eq!(got_hit, exp_hit, "AVX2 hit mismatch cap={cap} key={key}");
                    assert_eq!(got_val, exp_val, "AVX2 val mismatch cap={cap} key={key}");
                }

                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("avx512f") {
                    let mut got_val = 0xdead_beefu32;
                    let got_hit = unsafe {
                        open_hash_probe_avx512(entries.as_ptr(), cap, key, &mut got_val)
                    };
                    assert_eq!(got_hit, exp_hit, "AVX-512 hit mismatch cap={cap} key={key}");
                    assert_eq!(got_val, exp_val, "AVX-512 val mismatch cap={cap} key={key}");
                }
            }
        }
    }
}
