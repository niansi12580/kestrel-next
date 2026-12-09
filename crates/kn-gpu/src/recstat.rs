//! Zero-sleep QPC-calibrated `1/64 _rdtsc()` release recording profiler.
//!
//! Samples 1 out of every 64 D3D12.X command-list recording callbacks per
//! thread with zero atomics and zero function calls on the remaining 63 out
//! of 64 calls (`< 0.01 ms/frame` overhead in `--release` builds). Elapsed
//! TSC deltas are converted to milliseconds at report time against a
//! zero-sleep `(tsc0, qpc0, qpf)` baseline snapshot.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    /// Per-thread 1-in-64 sampling counter (`(next & 63) == 0` triggers a sample).
    static TLS_TICK: Cell<u8> = const { Cell::new(0) };
    /// Guards against nested sampled guards double-counting elapsed TSC.
    static TLS_IN_SAMPLED: Cell<bool> = const { Cell::new(false) };
}

/// Accumulated scaled TSC ticks (`delta * 64`) across all recording threads.
static RECORD_TSC: AtomicU64 = AtomicU64::new(0);
/// Accumulated scaled recording call count (`+64` per sampled call).
static RECORD_CALLS: AtomicU64 = AtomicU64::new(0);

/// Initial `(tsc0, qpc0, qpf)` snapshot for zero-sleep QPC-calibrated TSC scaling.
static CALIB: OnceLock<(u64, i64, i64)> = OnceLock::new();

#[inline(always)]
fn rdtsc() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: `_rdtsc` is an unprivileged user-mode read of the processor timestamp counter.
    unsafe {
        core::arch::x86_64::_rdtsc()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        0
    }
}

#[inline]
fn qpc_now() -> i64 {
    let mut count = 0i64;
    // SAFETY: valid out pointer to a 64-bit integer.
    unsafe {
        windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut count);
    }
    count
}

#[inline]
fn qpf() -> i64 {
    let mut freq = 0i64;
    // SAFETY: valid out pointer to a 64-bit integer.
    unsafe {
        windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut freq);
    }
    freq
}

#[inline]
fn calib() -> &'static (u64, i64, i64) {
    CALIB.get_or_init(|| (rdtsc(), qpc_now(), qpf()))
}

/// Captures the initial `(tsc0, qpc0, qpf)` calibration baseline early at
/// device startup so the first frame-rate window has a long QPC interval.
pub(crate) fn init() {
    let _ = calib();
}

/// RAII recording timer guard (`0` on the 63/64 unsampled fast path,
/// `_rdtsc() | 1` on every 64th call).
pub(crate) struct Guard(u64);

/// Enters a command-list recording callback.
#[inline(always)]
pub(crate) fn guard() -> Guard {
    let sample = TLS_TICK.with(|t| {
        let next = t.get().wrapping_add(1);
        t.set(next);
        (next & 63) == 0
    });
    if !sample {
        Guard(0)
    } else {
        Guard(guard_sampled())
    }
}

#[cold]
#[inline(never)]
fn guard_sampled() -> u64 {
    let _ = calib();
    let nested = TLS_IN_SAMPLED.with(|in_s| in_s.replace(true));
    if nested {
        0
    } else {
        rdtsc() | 1
    }
}

#[cold]
#[inline(never)]
fn leave_sampled(start: u64) {
    let end = rdtsc();
    TLS_IN_SAMPLED.with(|in_s| in_s.set(false));
    let scaled_tsc = end.saturating_sub(start & !1).saturating_mul(64);
    RECORD_TSC.fetch_add(scaled_tsc, Ordering::Relaxed);
    RECORD_CALLS.fetch_add(64, Ordering::Relaxed);
}

impl Drop for Guard {
    #[inline(always)]
    fn drop(&mut self) {
        if self.0 != 0 {
            leave_sampled(self.0);
        }
    }
}

/// Atomically drains the accumulated recording TSC and call counters over
/// `frames` frames, returning `(rec_cpu_ms_per_frame, rec_calls_k_per_frame)`.
pub(crate) fn take_frame_stats(frames: f64) -> (f64, f64) {
    let &(tsc0, qpc0, qpf) = calib();
    let raw_tsc = RECORD_TSC.swap(0, Ordering::Relaxed);
    let raw_calls = RECORD_CALLS.swap(0, Ordering::Relaxed);
    let tsc_now = rdtsc();
    let qpc_now = qpc_now();
    let ms_per_tsc = if qpc_now > qpc0 && qpf > 0 && tsc_now > tsc0 {
        (qpc_now - qpc0) as f64 * 1000.0 / (qpf as f64 * (tsc_now - tsc0).max(1) as f64)
    } else {
        1.0 / 3_500_000.0
    };
    let denom = frames.max(1.0);
    (
        raw_tsc as f64 * ms_per_tsc / denom,
        raw_calls as f64 / 1000.0 / denom,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    use super::{RECORD_CALLS, RECORD_TSC, TLS_IN_SAMPLED, TLS_TICK, guard, init, take_frame_stats};

    /// Serializes `recstat` unit tests that inspect process-wide atomic counters.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn reset_for_test(tick: u8) {
        init();
        TLS_TICK.with(|t| t.set(tick));
        TLS_IN_SAMPLED.with(|in_s| in_s.set(false));
        RECORD_TSC.store(0, Ordering::Relaxed);
        RECORD_CALLS.store(0, Ordering::Relaxed);
    }

    #[test]
    fn one_in_64_sampling_increments_only_on_64th_boundaries_and_wraps_u8() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_for_test(0);

        for i in 1..=63 {
            let g = guard();
            assert_eq!(g.0, 0, "call {i} must take the zero-cost unsampled fast path");
            drop(g);
            assert_eq!(RECORD_CALLS.load(Ordering::Relaxed), 0);
        }

        {
            let g64 = guard();
            assert_ne!(g64.0, 0, "64th call must capture a non-zero tagged TSC");
        }
        assert_eq!(RECORD_CALLS.load(Ordering::Relaxed), 64);

        // Run through 256 total calls to verify `255u8 -> 0u8` wraparound lands on the 256th call.
        for _ in 65..=256 {
            let _g = guard();
        }
        assert_eq!(RECORD_CALLS.load(Ordering::Relaxed), 256);
    }

    #[test]
    fn nested_sampled_guard_does_not_double_count() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_for_test(63);

        {
            let outer = guard();
            assert_ne!(outer.0, 0, "outer guard at tick 64 is sampled");
            for _ in 0..64 {
                let inner = guard();
                assert_eq!(inner.0, 0, "nested guard inside an active sample must not double-sample");
            }
            assert_eq!(RECORD_CALLS.load(Ordering::Relaxed), 0);
        }

        assert_eq!(RECORD_CALLS.load(Ordering::Relaxed), 64);
    }

    #[test]
    fn take_frame_stats_returns_non_negative_calibrated_metrics_and_drains() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_for_test(0);

        for _ in 0..128 {
            let _g = guard();
            std::hint::black_box(42u64);
        }

        let (rec_ms, rec_calls_k) = take_frame_stats(2.0);
        assert!(rec_ms >= 0.0 && rec_ms.is_finite(), "rec_ms must be finite and non-negative: {rec_ms}");
        assert!(
            (rec_calls_k - 0.064).abs() < 1e-9,
            "128 calls over 2 frames must report 0.064k calls/frame, got {rec_calls_k}"
        );

        let (empty_ms, empty_calls_k) = take_frame_stats(1.0);
        assert_eq!(empty_ms, 0.0);
        assert_eq!(empty_calls_k, 0.0);
    }
}
