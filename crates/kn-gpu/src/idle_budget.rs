//! Reclaim only idle storage. Sample the existing host report, not DXGI on
//! the allocator paths. No changes to the active texture detail, LOD, or
//! streaming pool size. Ignored for Wine, VR and unknown budgets.
use std::sync::{
    OnceLock,
    atomic::{AtomicU8, Ordering::Relaxed},
};
use std::time::Instant;
const MIB: u64 = 1 << 20;
const RAM: u8 = 1;
const CARD: u8 = 2;
static FLAGS: AtomicU8 = AtomicU8::new(0);

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        crate::drive::allowed("KN_IDLE_BUDGET")
            && !crate::host::on_wine()
            && !crate::vr::enabled()
    })
}

/// RAM and VRAM are separate budgets. A brief dip won't change the heap
/// geometry. Recover only with enough slack to re-use an entire spare.
/// Unknown counters explicitly cancel trimming, never stand in for zero.
fn next(old: u8, memory: Option<(u64, u64)>, video: Option<(u64, u64)>) -> u8 {
    let ram = memory.is_some_and(|(available, commit)| {
        available < 1536 * MIB
            || commit < 2048 * MIB
            || (old & RAM != 0 && (available < 2560 * MIB || commit < 3072 * MIB))
    });
    let card = video.is_some_and(|(budget, used)| {
        if budget == 0 || budget > 9 << 30 {
            return false;
        }
        let free = budget.saturating_sub(used);
        let enter = (budget / 16).clamp(192 * MIB, 512 * MIB);
        free < enter || (old & CARD != 0 && free < enter + 256 * MIB)
    });
    (if ram { RAM } else { 0 }) | (if card { CARD } else { 0 })
}

/// Keep the existing compact defaults unless Windows actually reports
/// system memory pressure. Never alter staging sizes or live pieces.
pub(crate) fn ram_tight() -> bool {
    FLAGS.load(Relaxed) & RAM != 0
}

fn cap(tight: bool, previous: u64, kept: u64, explicit: Option<u64>) -> u64 {
    if !tight || explicit.is_some() {
        return previous;
    }
    // Shed at most 8 MiB of *extra* cache a frame (rounded to a whole
    // texture). Existing hard budget and manual caps always win.
    previous.min((96 * MIB).max(kept.saturating_sub(8 * MIB)))
}

pub(crate) fn kept_cap(previous: u64, kept: u64, explicit: Option<u64>) -> u64 {
    cap(FLAGS.load(Relaxed) & CARD != 0, previous, kept, explicit)
}

pub(crate) fn report(memory: Option<(u64, u64)>, video: Option<(u64, u64)>) {
    if !enabled() {
        return;
    }
    let old = FLAGS.load(Relaxed);
    let now = next(old, memory, video);
    FLAGS.store(now, Relaxed);
    let (gpu, cpu) = if now == 0 {
        (0, 0)
    } else {
        crate::heaps::retire_idle(now & CARD != 0, now & RAM != 0, Instant::now())
    };
    if now != old || gpu + cpu > 0 || crate::perf_flags::pacing_trace() {
        tracing::info!(
            ram_tight = now & RAM != 0,
            vram_tight = now & CARD != 0,
            released_vram_mib = gpu >> 20,
            released_ram_mib = cpu >> 20,
            kept_mib = crate::mips::kept_bytes_fast() >> 20,
            "idle budget: pressure sample"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_idle_limits_and_manual_caps_survive() {
        for old in [0, 32, 64, 96, 128, 512, 2048] {
            for kept in [0, 32, 96, 105, 255, 512, 4096] {
                let normal = old * MIB;
                let current = kept * MIB;
                assert_eq!(cap(false, normal, current, None), normal);
                assert_eq!(cap(true, normal, current, Some(normal)), normal);
                let reduced = cap(true, normal, current, None);
                assert!(reduced <= normal);
                assert!(reduced >= normal.min(current.saturating_sub(8 * MIB)));
                assert!(reduced >= normal.min(96 * MIB));
            }
        }
        assert_eq!(cap(true, 512 * MIB, 240 * MIB, None), 232 * MIB);
    }
    #[test]
    fn present_samples_shrink_and_recover_independently() {
        let vb = |room: u64| Some((7168 * MIB, (7168 - room) * MIB));
        let sys = |n: u64| Some((n * MIB, 4000 * MIB));
        assert_eq!(next(0, sys(3000), vb(1000)), 0);
        assert_eq!(next(0, sys(1000), vb(1000)), RAM);
        assert_eq!(next(RAM, sys(2200), vb(200)), RAM | CARD);
        assert_eq!(next(RAM | CARD, sys(3000), vb(510)), CARD);
        assert_eq!(next(CARD, sys(3000), vb(850)), 0);
        assert_eq!(next(0, Some((16 << 30, 100 * MIB)), vb(800)), RAM);
        assert_eq!(next(0, sys(8000), Some((7 << 30, 8 << 30))), CARD);
    }
    #[test]
    fn unavailable_metrics_and_large_adapters_leave_cache_alone() {
        assert_eq!(next(RAM | CARD, None, None), 0);
        assert_eq!(next(CARD, None, Some((0, u64::MAX))), 0);
        assert_eq!(next(CARD, None, Some((12 << 30, 12 << 30))), 0);
        assert_eq!(
            next(
                0,
                Some((4170 * MIB, 89000 * MIB)),
                Some((21900 * MIB, 12238 * MIB))
            ),
            0
        );
    }
}
