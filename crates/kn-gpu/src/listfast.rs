//! Per-`HostList` lock-free direct-mapped caches for hot recording lookups
//! (`KN_FAST_LIST`, default on).
//!
//! Eliminates repeated lock + hash-table lookups during command-list recording:
//! - `read_uses`: 32-way direct-mapped cache of title textures already named in
//!   `HostList::named` whose current `Named::last` is `TEXTURE_READ`. Any write
//!   use (`wanted & WRITE_STATES != 0`) invalidates the slot so a subsequent
//!   read after a write always takes the slow path and updates `uses_changed`.
//! - `wrote_lately`: 8-way direct-mapped cache of title texture handles already
//!   recorded in `Deferred::wrote` (monotonic until `HostList::clear`).
//! - `twins_lately`: 8-way direct-mapped cache of depth `Twin` pointers already
//!   retained in `HostList::twins` (monotonic until `HostList::clear`).

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

#[cfg_attr(feature = "diagnostics", allow(dead_code))]
const STAT_READ_HITS: usize = 0;
#[cfg_attr(feature = "diagnostics", allow(dead_code))]
const STAT_READ_MISSES: usize = 1;
const STAT_WROTE_HITS: usize = 2;
const STAT_TWIN_HITS: usize = 3;

thread_local! {
    /// Thread-local 64-event batch counters avoiding cross-core cache-line bouncing.
    static TLS_STATS: [Cell<u8>; 4] = const { [const { Cell::new(0) }; 4] };
}

static GLOBAL_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

#[inline(always)]
fn bump(slot: usize) {
    TLS_STATS.with(|s| {
        let next = s[slot].get().wrapping_add(1);
        if next >= 64 {
            s[slot].set(0);
            GLOBAL_STATS[slot].fetch_add(64, Ordering::Relaxed);
        } else {
            s[slot].set(next);
        }
    });
}

fn parse_enabled(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim),
        Some(v)
            if v == "0"
                || v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("false")
                || v.eq_ignore_ascii_case("no")
    )
}

/// Whether `KN_FAST_LIST` is enabled (defaults to `true`; disabled only when
/// `KN_FAST_LIST` is `0`, `off`, `false`, or `no`).
#[inline]
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_enabled(kn_core::env_var("KN_FAST_LIST").ok().as_deref());
        tracing::info!(on, "perf: HostList lock-free read/wrote/twin cache (KN_FAST_LIST)");
        on
    })
}

/// Direct-mapped lock-free caches embedded on each `HostList`.
pub(crate) struct ListFastCache {
    read_uses: [AtomicUsize; 32],
    wrote_lately: [AtomicUsize; 8],
    twins_lately: [AtomicUsize; 8],
}

impl Default for ListFastCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ListFastCache {
    pub(crate) const fn new() -> Self {
        Self {
            read_uses: [const { AtomicUsize::new(0) }; 32],
            wrote_lately: [const { AtomicUsize::new(0) }; 8],
            twins_lately: [const { AtomicUsize::new(0) }; 8],
        }
    }

    #[inline(always)]
    const fn read_idx(ptr: usize) -> usize {
        ((ptr >> 6) ^ (ptr >> 13)) & 31
    }

    #[inline(always)]
    const fn wrote_idx(res: usize) -> usize {
        ((res >> 5) ^ (res >> 11)) & 7
    }

    #[inline(always)]
    const fn twin_idx(twin_ptr: usize) -> usize {
        ((twin_ptr >> 6) ^ (twin_ptr >> 12)) & 7
    }

    /// Returns `true` when `copy_ptr` is cached as already held in
    /// `HostList::named` with `Named::last == TEXTURE_READ`.
    #[cfg_attr(feature = "diagnostics", allow(dead_code))]
    #[inline(always)]
    pub(crate) fn check_read(&self, copy_ptr: usize) -> bool {
        if copy_ptr == 0 || !enabled() {
            return false;
        }
        if self.read_uses[Self::read_idx(copy_ptr)].load(Ordering::Relaxed) == copy_ptr {
            bump(STAT_READ_HITS);
            true
        } else {
            bump(STAT_READ_MISSES);
            false
        }
    }

    /// Records `copy_ptr` as present in `HostList::named` with
    /// `Named::last == TEXTURE_READ`.
    #[inline(always)]
    pub(crate) fn note_read(&self, copy_ptr: usize) {
        if copy_ptr != 0 && enabled() {
            self.read_uses[Self::read_idx(copy_ptr)].store(copy_ptr, Ordering::Relaxed);
        }
    }

    /// Evicts `copy_ptr` from `read_uses` upon any write use so a subsequent
    /// read after a write takes the slow path and increments `uses_changed`.
    #[inline(always)]
    pub(crate) fn invalidate_read(&self, copy_ptr: usize) {
        if copy_ptr != 0 {
            let slot = &self.read_uses[Self::read_idx(copy_ptr)];
            if slot.load(Ordering::Relaxed) == copy_ptr {
                slot.store(0, Ordering::Relaxed);
            }
        }
    }

    /// Returns `true` when `res` is already recorded in `Deferred::wrote`
    /// since the last `HostList::clear`.
    #[inline(always)]
    pub(crate) fn check_wrote(&self, res: usize) -> bool {
        if res == 0 || !enabled() {
            return false;
        }
        if self.wrote_lately[Self::wrote_idx(res)].load(Ordering::Relaxed) == res {
            bump(STAT_WROTE_HITS);
            true
        } else {
            false
        }
    }

    /// Caches `res` after insertion into `Deferred::wrote`.
    #[inline(always)]
    pub(crate) fn note_wrote(&self, res: usize) {
        if res != 0 && enabled() {
            self.wrote_lately[Self::wrote_idx(res)].store(res, Ordering::Relaxed);
        }
    }

    /// Returns `true` when `twin_ptr` is already retained in `HostList::twins`
    /// since the last `HostList::clear`.
    #[inline(always)]
    pub(crate) fn check_twin(&self, twin_ptr: usize) -> bool {
        if twin_ptr == 0 || !enabled() {
            return false;
        }
        if self.twins_lately[Self::twin_idx(twin_ptr)].load(Ordering::Relaxed) == twin_ptr {
            bump(STAT_TWIN_HITS);
            true
        } else {
            false
        }
    }

    /// Caches `twin_ptr` after insertion into `HostList::twins`.
    #[inline(always)]
    pub(crate) fn note_twin(&self, twin_ptr: usize) {
        if twin_ptr != 0 && enabled() {
            self.twins_lately[Self::twin_idx(twin_ptr)].store(twin_ptr, Ordering::Relaxed);
        }
    }

    /// Zeros all direct-mapped slots on `HostList::clear`.
    pub(crate) fn clear(&self) {
        for slot in &self.read_uses {
            slot.store(0, Ordering::Relaxed);
        }
        for slot in &self.wrote_lately {
            slot.store(0, Ordering::Relaxed);
        }
        for slot in &self.twins_lately {
            slot.store(0, Ordering::Relaxed);
        }
    }
}

/// Logs the 5-second `ListFastCache` hit-rate summary at `tracing::debug!`.
pub(crate) fn line(frames: f64) {
    let [read_hits, read_misses, wrote_hits, twin_hits] =
        GLOBAL_STATS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    if read_hits + read_misses + wrote_hits + twin_hits == 0 {
        return;
    }
    let denom = frames.max(1.0);
    let read_total = read_hits + read_misses;
    let read_pct = if read_total > 0 {
        read_hits as f64 * 100.0 / read_total as f64
    } else {
        0.0
    };
    tracing::debug!(
        "HostList fast cache per frame (KN_FAST_LIST): uses read hits {:.0} / misses {:.0} ({read_pct:.1}% hit), \
         wrote hits {:.0}, twin hits {:.0}",
        read_hits as f64 / denom,
        read_misses as f64 / denom,
        wrote_hits as f64 / denom,
        twin_hits as f64 / denom,
    );
}

#[cfg(test)]
mod tests {
    use super::{ListFastCache, parse_enabled};

    #[test]
    fn env_flag_defaults_to_true_and_parses_disable_values() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("YES")] {
            assert!(parse_enabled(on), "expected enabled for {on:?}");
        }
        for off in [Some("0"), Some(" 0 "), Some("off"), Some("OFF"), Some("false"), Some("False"), Some("no")] {
            assert!(!parse_enabled(off), "expected disabled for {off:?}");
        }
    }

    #[test]
    fn read_uses_caches_invalidates_without_collateral_eviction_and_clears() {
        let cache = ListFastCache::new();
        let ptr_a = 0x1000_0400usize;
        // Same 5-bit index as `ptr_a` (`+ (1 << 11)` shifts `ptr >> 6` by 32), distinct pointer.
        let ptr_same_bucket = ptr_a + (32 << 6);
        assert_eq!(ListFastCache::read_idx(ptr_a), ListFastCache::read_idx(ptr_same_bucket));

        assert!(!cache.check_read(0), "zero sentinel must never match");
        assert!(!cache.check_read(ptr_a));

        cache.note_read(ptr_a);
        assert!(cache.check_read(ptr_a));

        // Invalidating a colliding pointer that is NOT currently stored must leave `ptr_a` intact.
        cache.invalidate_read(ptr_same_bucket);
        assert!(cache.check_read(ptr_a));

        // Invalidating `ptr_a` must evict it so the next read misses.
        cache.invalidate_read(ptr_a);
        assert!(!cache.check_read(ptr_a));

        // Re-note and verify `clear()` zeros everything.
        cache.note_read(ptr_a);
        assert!(cache.check_read(ptr_a));
        cache.clear();
        assert!(!cache.check_read(ptr_a));
    }

    #[test]
    fn wrote_and_twin_caches_hit_until_clear_and_reject_zero() {
        let cache = ListFastCache::new();
        let res = 0x2000_0180usize;
        let twin = 0x3000_0840usize;

        assert!(!cache.check_wrote(0));
        assert!(!cache.check_twin(0));
        cache.note_wrote(0);
        cache.note_twin(0);
        assert!(!cache.check_wrote(0));
        assert!(!cache.check_twin(0));

        assert!(!cache.check_wrote(res));
        cache.note_wrote(res);
        assert!(cache.check_wrote(res));

        assert!(!cache.check_twin(twin));
        cache.note_twin(twin);
        assert!(cache.check_twin(twin));

        cache.clear();
        assert!(!cache.check_wrote(res));
        assert!(!cache.check_twin(twin));
    }
}
