//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`kestrel-next run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`kestrel-next run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// Give tight (<6200 MiB) budgets room for required streaming. On
    /// larger adapters keep the original pre-eviction safety margin.
    pub(crate) fn target(&self) -> u64 {
        let margin = if self.budget < 6200 << 20 {
            (self.budget / 32).max(160 << 20)
        } else {
            (self.budget / 16).max(MARGIN_LEAST)
        };
        self.budget.saturating_sub(margin)
    }

    /// Bound only *unused* mip textures by live room. Reclaim these before
    /// reducing the quality of textures in use. The system's usage already
    /// includes kept bytes, so adding them back avoids double charging.
    pub(crate) fn kept_limit(&self, kept: u64, cap: u64) -> u64 {
        if self.budget == 0 {
            return cap;
        }
        let active = self.used.saturating_sub(kept);
        cap.min(self.target().saturating_sub(active))
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps);
    }
    let asked = ASKED.load(Relaxed);
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| Figures {
        budget: if asked == 0 { system } else { system.min(asked) },
        system,
        used,
    });
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if let Some(f) = l.figures {
        if f.used > f.target() {
            add(LOOKS_OVER, 1);
        }
        if f.budget > 0 {
            let non_cache_used = f.used.saturating_sub(crate::mips::kept_bytes_fast());
            let pct = non_cache_used.saturating_mul(100) / f.budget;
            LAST_VRAM_PCT.store(pct, Relaxed);
            let cur = AUTO_DROP_LEVEL.load(Relaxed) as u32;
            let streak = AUTO_DROP_STREAK.load(Relaxed) as u32;
            let (next, next_streak) =
                advance_auto_texture_drop(cur, streak, non_cache_used, f.budget);
            AUTO_DROP_STREAK.store(u64::from(next_streak), Relaxed);
            if next != cur {
                AUTO_DROP_LEVEL.store(u64::from(next), Relaxed);
                if TEXTURE_DROP_MODE.load(Relaxed) as u32 == TEXTURE_DROP_AUTO {
                    tracing::info!(
                        from = cur,
                        to = next,
                        used_mb = f.used >> 20,
                        non_cache_mb = non_cache_used >> 20,
                        budget_mb = f.budget >> 20,
                        vram_pct = pct,
                        "card memory: dynamic VRAM governor adjusted streamed texture mip drop"
                    );
                }
            }
        }
    }
    (l.figures, l.heaps)
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// Sentinel for automatic VRAM-watermark-driven texture detail (`Target::TextureDetail`).
pub const TEXTURE_DROP_AUTO: u32 = u32::MAX;

/// Consecutive frames below a recovery watermark required before stepping back up in quality.
const AUTO_RECOVERY_FRAMES: u32 = 30;

/// DXGI budget boundary (`9.5 GiB`) separating constrained `8–10 GB` cards from `12–24+ GB` cards.
const HIGH_VRAM_BUDGET_THRESHOLD: u64 = 9_728 << 20;

/// Pure hysteresis step for the Dynamic VRAM Watermark Texture Governor:
/// - **8–10 GB GPUs (`budget <= 9.5 GiB`)**:
///   - Steps down 1 mip immediately at `>= 82%` of DXGI budget (`~5.8 GB` on an 8 GB GPU).
///   - Steps down 2 mips immediately at `>= 92%` of DXGI budget (`~6.5 GB` on an 8 GB GPU).
///   - Recovers `2 -> 1` after 30 frames `<= 80%`, and `1 -> 0` after 30 frames `<= 68%`.
/// - **12–24+ GB GPUs (`budget > 9.5 GiB`, e.g. 16 GB RX 9070 XT with `~13.35 GB` DXGI budget)**:
///   - Evaluates absolute free physical VRAM headroom so `12.3 / 13.35 GB` (`92%`, `> 1.0 GiB` free)
///     stays at `mip 0` (100% full detail) instead of needlessly dropping 2 mip levels.
///   - Steps down 1 mip only when `pct >= 93%` **and** `free < 768 MiB`.
///   - Steps down 2 mips only when `pct >= 98%` **or** `free < 384 MiB`.
///   - Recovers `2 -> 1` after 30 frames with `free >= 640 MiB`, and `1 -> 0` (100% full textures)
///     after 30 frames with `free >= 1024 MiB` (`1.0 GiB` free).
pub(crate) fn advance_auto_texture_drop(
    current: u32,
    streak: u32,
    used: u64,
    budget: u64,
) -> (u32, u32) {
    if budget == 0 {
        return (current, 0);
    }
    let cur = current.min(MOST_TEXTURE_DROP);
    let pct = used.saturating_mul(100) / budget;
    if budget > HIGH_VRAM_BUDGET_THRESHOLD {
        let free = budget.saturating_sub(used);
        if (pct >= 98 || free < (384 << 20)) && cur < 2 {
            return (2, 0);
        }
        if pct >= 93 && free < (768 << 20) && cur < 1 {
            return (1, 0);
        }
        if cur == 2 && free >= (640 << 20) {
            let s = streak + 1;
            return if s >= AUTO_RECOVERY_FRAMES { (1, 0) } else { (2, s) };
        }
        if cur == 1 && free >= (1_024 << 20) {
            let s = streak + 1;
            return if s >= AUTO_RECOVERY_FRAMES { (0, 0) } else { (1, s) };
        }
        return (cur, 0);
    }
    if pct >= 92 && cur < 2 {
        return (2, 0);
    }
    if pct >= 82 && cur < 1 {
        return (1, 0);
    }
    if cur == 2 && pct <= 80 {
        let s = streak + 1;
        return if s >= AUTO_RECOVERY_FRAMES { (1, 0) } else { (2, s) };
    }
    if cur == 1 && pct <= 68 {
        let s = streak + 1;
        return if s >= AUTO_RECOVERY_FRAMES { (0, 0) } else { (1, s) };
    }
    (cur, 0)
}

/// Selected texture-drop mode: [`TEXTURE_DROP_AUTO`] (default) or explicit `0..=2`.
static TEXTURE_DROP_MODE: AtomicU64 = AtomicU64::new(TEXTURE_DROP_AUTO as u64);
/// Live mip drop computed by the Dynamic VRAM Governor (`0..=2`).
static AUTO_DROP_LEVEL: AtomicU64 = AtomicU64::new(0);
static AUTO_DROP_STREAK: AtomicU64 = AtomicU64::new(0);
static LAST_VRAM_PCT: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets an explicit manual texture mip drop (`0..=2`).
pub fn ask_texture_drop(levels: u32) {
    ask_texture_drop_mode(Some(levels));
}

/// Sets the texture detail mode: `None` or `Some(TEXTURE_DROP_AUTO)` enables the
/// Dynamic VRAM Watermark Governor; `Some(0..=2)` fixes manual mip drop levels.
pub fn ask_texture_drop_mode(mode: Option<u32>) {
    let encoded = match mode {
        None | Some(TEXTURE_DROP_AUTO) => u64::from(TEXTURE_DROP_AUTO),
        Some(levels) => u64::from(levels.min(MOST_TEXTURE_DROP)),
    };
    if TEXTURE_DROP_MODE.swap(encoded, Relaxed) != encoded {
        if encoded == u64::from(TEXTURE_DROP_AUTO) {
            tracing::info!("card memory: streamed texture detail set to auto (dynamic VRAM watermark governor)");
        } else {
            tracing::info!("card memory: streamed textures {encoded} levels below the title's choice");
        }
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses (lock-free single atomic load).
pub fn texture_drop() -> u32 {
    let mode = TEXTURE_DROP_MODE.load(Relaxed) as u32;
    if mode == TEXTURE_DROP_AUTO {
        (AUTO_DROP_LEVEL.load(Relaxed) as u32).min(MOST_TEXTURE_DROP)
    } else {
        mode.min(MOST_TEXTURE_DROP)
    }
}

/// Returns `Some(levels)` when the Dynamic VRAM Governor is actively stepping down
/// streamed textures (`levels > 0` in `auto` mode), for the `F9` HUD indicator.
pub(crate) fn active_auto_texture_drop() -> Option<u32> {
    if TEXTURE_DROP_MODE.load(Relaxed) as u32 != TEXTURE_DROP_AUTO {
        return None;
    }
    let lvl = (AUTO_DROP_LEVEL.load(Relaxed) as u32).min(MOST_TEXTURE_DROP);
    (lvl > 0).then_some(lvl)
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu.
pub fn texture_drop_status() -> String {
    if !TEXTURE_DROP_PLACED.load(Relaxed) {
        return kn_core::i18n::text("status.texture_drop_inactive").to_owned();
    }
    if TEXTURE_DROP_MODE.load(Relaxed) as u32 == TEXTURE_DROP_AUTO {
        let lvl = (AUTO_DROP_LEVEL.load(Relaxed) as u32).min(MOST_TEXTURE_DROP);
        let pct = LAST_VRAM_PCT.load(Relaxed);
        return if lvl == 0 {
            format!("Auto VRAM guard: full detail ({pct}% VRAM).")
        } else {
            format!("Auto VRAM guard: -{lvl} mip active ({pct}% VRAM).")
        };
    }
    String::new()
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

/// VRAM ceiling for placing general CPU/GPU shadow buffer copies on the card
/// instead of host RAM: 60% on `<= 9 GiB` budget GPUs (8 GB / 6 GB cards,
/// reserving 40% of dedicated VRAM for render targets, frame-gen, and streamed
/// textures), and 80% on `>= 10 GiB` GPUs.
pub(crate) const fn place_limit(budget: u64) -> u64 {
    if budget < (9 << 30) {
        budget / 10 * 6
    } else {
        budget / 10 * 8
    }
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under [`place_limit`] (`60%` on 8 GB cards, `80%` on `>= 10 GB` cards).
/// Copies are made as the world loads, before its textures and targets are
/// on the card. With no figures, it may. What was allowed since the frame's
/// look is counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    reserve_placement(&PLACED_SINCE, f.used, place_limit(f.budget), bytes)
}

fn reserve_placement(placed: &AtomicU64, used: u64, limit: u64, bytes: u64) -> bool {
    placed
        .try_update(Relaxed, Relaxed, |current| {
            let next = current.checked_add(bytes)?;
            (next <= limit.checked_sub(used)?).then_some(next)
        })
        .is_ok()
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `KN_ALIAS_SHARE=1` or `0` says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match kn_core::env_var("KN_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// Whether the small host copies are packed into heaps they share
/// (`crate::copyheaps`): on an AMD card whose budget is under
/// [`SHARE_UNDER`], on Windows ([`packs_on`]), where a committed buffer of
/// 64 KiB takes 256 KiB. Packing saves memory and nothing else, so other
/// cards make each copy committed. `KN_PACK_COPIES=1` or `0` says it for
/// the run, whatever the card.
pub(crate) fn pack_copies() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match kn_core::env_var("KN_PACK_COPIES").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run, as
    // [`share_pool`].
    static BY_CARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_CARD.get() {
        Some(&pack) => pack,
        None => figures().is_some_and(|f| {
            *BY_CARD.get_or_init(|| {
                packs_on(crate::host::host().is_some_and(|h| h.is_amd()), crate::host::on_wine(), f.budget)
            })
        }),
    })
}

/// [`pack_copies`]' rule by the card: an AMD card's, with a budget under
/// [`SHARE_UNDER`], on Windows' own driver. Under Wine the calls go to
/// vkd3d-proton, whose small committed buffers were not measured, so there
/// each copy stays committed (`KN_PACK_COPIES=1` still packs them).
fn packs_on(amd: bool, wine: bool, budget: u64) -> bool {
    amd && !wine && budget < SHARE_UNDER
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

/// The bytes [`may_place`] allowed since the last look at the system.
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::texheap::BLOCK),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_vram_governor_steps_down_immediately_and_recovers_with_hysteresis() {
        let budget_8gb = 7_200u64 << 20; // ~7.03 GiB DXGI budget on an 8 GB GPU

        // Indoor / comfortable VRAM (5.0 GB / 7.2 GB = 69%) -> stays at 0 (full detail).
        assert_eq!(advance_auto_texture_drop(0, 0, 5_000 << 20, budget_8gb), (0, 0));

        // City entry reaches 83% (6.0 GB / 7.2 GB) -> immediately drops 1 mip level.
        assert_eq!(advance_auto_texture_drop(0, 0, 6_000 << 20, budget_8gb), (1, 0));

        // Heavy spike reaches 93% (6.7 GB / 7.2 GB) -> immediately drops 2 mip levels.
        assert_eq!(advance_auto_texture_drop(1, 0, 6_700 << 20, budget_8gb), (2, 0));

        // Dropping back to 78% (5.6 GB) takes 30 frames to step from 2 -> 1.
        let (mut lvl, mut streak) = (2, 0);
        for i in 1..AUTO_RECOVERY_FRAMES {
            (lvl, streak) = advance_auto_texture_drop(lvl, streak, 5_600 << 20, budget_8gb);
            assert_eq!((lvl, streak), (2, i));
        }
        (lvl, streak) = advance_auto_texture_drop(lvl, streak, 5_600 << 20, budget_8gb);
        assert_eq!((lvl, streak), (1, 0));

        // Dropping back to 65% (4.68 GB) takes 30 frames to step from 1 -> 0 (full detail).
        for _ in 0..AUTO_RECOVERY_FRAMES {
            (lvl, streak) = advance_auto_texture_drop(lvl, streak, 4_680 << 20, budget_8gb);
        }
        assert_eq!((lvl, streak), (0, 0));

        // 24 GB GPU at 10 GB usage (43%) stays permanently at 0 (full detail).
        assert_eq!(advance_auto_texture_drop(0, 0, 10 << 30, 23 << 30), (0, 0));

        // 16 GB GPU (13,670 MiB DXGI budget, e.g. RX 9070 XT) at 12,595 MiB (92.1%, 1,075 MiB free):
        // stays at 0 (full detail) instead of dropping 2 mips, and recovers 1 -> 0 when >= 1 GiB is free.
        let budget_16gb = 13_670u64 << 20;
        let used_12_3gb = 12_595u64 << 20; // 1,075 MiB free (> 1,024 MiB)
        assert_eq!(advance_auto_texture_drop(0, 0, used_12_3gb, budget_16gb), (0, 0));
        // Tight spike leaving only 500 MiB free (> 93% & < 768 MiB free) -> steps down 1 mip.
        assert_eq!(advance_auto_texture_drop(0, 0, budget_16gb - (500 << 20), budget_16gb), (1, 0));
        // Extreme spike leaving only 300 MiB free (< 384 MiB free) -> steps down 2 mips.
        assert_eq!(advance_auto_texture_drop(1, 0, budget_16gb - (300 << 20), budget_16gb), (2, 0));
        // Recovers 2 -> 1 at 700 MiB free, then 1 -> 0 once back at 12.3 / 13.35 GB (1,075 MiB free).
        let (mut lvl16, mut st16) = (2, 0);
        for _ in 0..AUTO_RECOVERY_FRAMES {
            (lvl16, st16) = advance_auto_texture_drop(lvl16, st16, budget_16gb - (700 << 20), budget_16gb);
        }
        assert_eq!((lvl16, st16), (1, 0));
        for _ in 0..AUTO_RECOVERY_FRAMES {
            (lvl16, st16) = advance_auto_texture_drop(lvl16, st16, used_12_3gb, budget_16gb);
        }
        assert_eq!((lvl16, st16), (0, 0));
    }

    #[test]
    fn cached_mips_yield_to_live_usage_but_never_exceed_the_requested_cap() {
        let mib = 1 << 20;
        let mut f = Figures { system: 13553 * mib, budget: 13553 * mib, used: 11000 * mib };
        assert_eq!(f.kept_limit(900 * mib, 512 * mib), 512 * mib);
        let target = f.target();
        f.used = target + 300 * mib;
        assert_eq!(f.kept_limit(900 * mib, 1536 * mib), 600 * mib);
        f.used = target + 1200 * mib;
        assert_eq!(f.kept_limit(900 * mib, 1536 * mib), 0);
        f.budget = 5100 * mib;
        assert_eq!(f.target(), 4940 * mib);
        f.budget = 7200 * mib;
        assert_eq!(f.target(), 6750 * mib);
        f.budget = 0;
        assert_eq!(f.kept_limit(900 * mib, 512 * mib), 512 * mib);
    }

    #[test]
    fn place_limit_reserves_extra_vram_headroom_on_8gb_cards() {
        let budget_8gb = 7_200u64 << 20;
        let budget_24gb = 22_500u64 << 20;
        assert_eq!(place_limit(budget_8gb), budget_8gb / 10 * 6);
        assert_eq!(place_limit(budget_24gb), budget_24gb / 10 * 8);
    }

    #[test]
    fn only_one_racing_request_can_take_the_last_bytes() {
        let placed = AtomicU64::new(0);
        let barrier = std::sync::Barrier::new(8);
        let winners = std::thread::scope(|s| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        barrier.wait();
                        reserve_placement(&placed, 16, 24, 8)
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| usize::from(w.join().unwrap()))
                .sum::<usize>()
        });
        assert_eq!(winners, 1);
        assert_eq!(placed.load(Relaxed), 8);
        assert!(!reserve_placement(&placed, 25, 24, 0));
        assert!(!reserve_placement(&placed, 0, u64::MAX, u64::MAX));
        assert_eq!(placed.load(Relaxed), 8);
    }

    #[test]
    fn copies_are_packed_only_on_an_amd_card_short_of_memory() {
        let gb = |n: u64| n << 30;
        // An 8 GB AMD card (a budget of about 6.5 to 7.4 GB): packed.
        assert!(packs_on(true, false, gb(6) + (512 << 20)));
        assert!(packs_on(true, false, gb(10) - 1));
        // A larger AMD card, and any other vendor's: as before.
        assert!(!packs_on(true, false, gb(10)));
        assert!(!packs_on(true, false, gb(15)));
        assert!(!packs_on(false, false, gb(6)));
        assert!(!packs_on(false, false, gb(23)));
    }

    #[test]
    fn copies_are_not_packed_by_default_under_wine() {
        let gb = |n: u64| n << 30;
        // The same 8 GB AMD card under vkd3d-proton: not measured there, so
        // as before.
        assert!(!packs_on(true, true, gb(6) + (512 << 20)));
        assert!(!packs_on(true, true, gb(10) - 1));
        assert!(!packs_on(false, true, gb(6)));
    }
}
