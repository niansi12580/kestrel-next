//! Which of the host's processors the title runs on.
//!
//! The console is uniform: eight cores of one kind with two hardware
//! threads each, seven of them the title's, which are the fourteen
//! processors its masks count. The title places its threads by those
//! numbers with `SetThreadGroupAffinity`, its only placement call (the five
//! recording threads share 8 to 12). On the console that only keeps groups
//! of threads apart; it says nothing about which of a host's cores are the
//! better ones, and a host has kinds: cores with a larger shared cache, or
//! cores of a faster class.
//!
//! `KN_CORES` says what is done:
//! - `fast`, the default: the threads that run the title are bound to the
//!   host's better cores (faster efficiency class or larger third-level
//!   cache), or on symmetric Dual-CCD desktop CPUs (`12`–`16` physical cores
//!   across `>= 2` equal `>= 16 MiB` L3 CCDs, such as a `6+6` Ryzen 9 9900X
//!   or `8+8` Ryzen 9 9950X) split into three isolated zones — Zone 1 (`CCD0`)
//!   for title simulation/render and `subrender` recording threads sharing one
//!   L3 cache, Zone 2 (first `2` physical cores of `CCD1` when `CCD1+` has
//!   `>= 4` physical cores) dedicated to `THREAD_PRIORITY_HIGHEST` D3D12 host
//!   submission and frame threads, and Zone 3 (remaining `>= 2` physical cores
//!   of `CCD1+`) isolated for background PSO, DirectStorage and XMA2 workers —
//!   or on homogeneous many-core hosts (`>= 16` physical cores in one
//!   group, such as an 18C/36T workstation CPU) to the first
//!   [`CONSOLE_PROCESSORS`] (`14`) physical cores with dedicated GPU submission
//!   cores so the remaining physical cores stay uncontended for background
//!   pipeline compilation, DirectStorage decompression, XMA audio and driver
//!   threads, and the title's masks are not passed on: the host's scheduler
//!   spreads those threads over those cores. Every other
//!   thread runs on all the processors the process was started with, so
//!   that compiles and writes do not take processors from the title's
//!   threads while the others idle: the layer's pipeline workers, its
//!   writers and watchers, the emulated console units (storage, XMA), and
//!   the host libraries' threads (the host D3D12's, the card driver's, the
//!   host's thread pool). The process itself is not bound: a thread's mask
//!   must lie inside its process's. A new thread starts with its process's
//!   mask, not its creator's (on Windows; Wine's server does the same), so
//!   each thread is bound by itself, before it runs anything of its own:
//!   - the title's main thread first thing (`spawn_main`'s start, [`title_thread`]);
//!   - every thread a title image creates: the title's `CreateThread` is
//!     this module's, which creates it suspended and binds it ([`CreateThread`]);
//!   - the layer's threads that run title code (the task queues' workers,
//!     delayed deliveries and completions, input callbacks, suspend
//!     routines) as each starts ([`title_thread`]);
//!   - the layer's frame threads as each starts (`kn_gpu::on_frame_thread`).
//!
//!   A mask a title image gives a thread with `SetThreadAffinityMask` (the
//!   video library's, for its own threads: one console processor) is not
//!   passed on either ([`SetThreadAffinityMask`]): it would take the thread
//!   off those cores, or put it on one processor of them.
//!
//!   A thread the card driver starts from the host's own side under Proton
//!   is not a Windows thread: it takes its creator's mask (Linux), which is
//!   all of the process's processors unless a bound thread created it. A host
//!   with fewer than `16` homogeneous cores binds nothing in `fast` mode.
//! - `ccd0`: on dual-CCD / multi-L3 hosts (`>= 2` L3 cache domains, such as
//!   a 12C/24T Ryzen 9 9900X with two equal 32 MB L3 CCDs), binds the title's
//!   threads and the layer's frame threads to the first L3 cache domain to
//!   eliminate cross-CCD Infinity Fabric latency while leaving the other CCD
//!   free for background work.
//! - `title`: the process is not bound, and a mask of console processors is
//!   translated: each console processor is one host core, taken in the
//!   host's order, and the thread may run on every hardware thread of the
//!   cores its mask names. (The call as it was put the five recording
//!   threads on two cores and a half on Windows, which numbers a core's two
//!   hardware threads next to each other: the other hardware thread of a
//!   recording thread's core busy for 76 to 84% of its running time, kernel
//!   traces.) A host that cannot give each console processor
//!   a core of its own gets no placement.
//! - `free`: nothing is bound and no mask is passed on.
//!
//! Independently of affinity binding, `KN_FRAME_PRIORITY` (`highest` by
//! default, `above_normal`, or `normal`) boosts the layer's GPU frame and
//! submission threads (`kn_gpu::on_frame_thread`) via `SetThreadPriority`
//! so game worker threads cannot preempt GPU submission, flight landing,
//! queue value watching, shadow refresh, or frame pacing even on homogeneous
//! CPUs where `bound_to()` is `None`.
#![allow(non_snake_case)]
// Title code calls this through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST,
    THREAD_PRIORITY_NORMAL,
};

use crate::modules::files::host;
use crate::{HleModule, hle_export};

/// `GROUP_AFFINITY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

/// Processors the console gives a title, numbered from 0.
const CONSOLE_PROCESSORS: usize = 14;

/// Why the host has no core for each console processor.
#[derive(Clone, Copy)]
enum NoCores {
    /// The host would not describe its cores.
    NotTold,
    /// Its processors are in more than one group: a thread's mask names
    /// processors of one group only.
    Groups,
    /// It has this many cores of its fastest kind, fewer than the console
    /// has processors.
    Few(usize),
}

/// The host's cores of its fastest kind in the host's order, as the mask of
/// each core's processors: the first [`CONSOLE_PROCESSORS`] of them, one
/// for each console processor.
fn cores() -> &'static Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    static CORES: OnceLock<Result<[u64; CONSOLE_PROCESSORS], NoCores>> = OnceLock::new();
    CORES.get_or_init(|| {
        let cores = host_cores();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are the host's \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| listed(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of the console's {CONSOLE_PROCESSORS} processors \
                 ({}); the title's placement of its threads is not passed on",
                match why {
                    NoCores::NotTold => "it would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

/// `RelationProcessorCore`.
const CORE: u32 = 0;
/// `RelationCache`.
const CACHE: u32 = 2;

/// The host's description of itself by `relation`
/// (`GetLogicalProcessorInformationEx`): of each entry, its bytes.
fn described(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);
    // (In 8-byte words: the entries hold 8-byte masks.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

/// The `n` bytes of `bytes` at `at` as a number.
fn word(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// The host's cores: of each, its efficiency class and its processors.
fn classed_cores() -> Result<Vec<(u8, u64)>, NoCores> {
    /// A `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` of a core with one group:
    /// relationship and size, flags, efficiency class, 20 reserved bytes,
    /// the group count at 30, the group's mask at 32 and its number at 40.
    const ENTRY: usize = 48;
    let mut found = Vec::new();
    for entry in described(CORE).ok_or(NoCores::NotTold)? {
        if entry.len() < ENTRY {
            return Err(NoCores::NotTold);
        }
        if word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
            return Err(NoCores::Groups);
        }
        found.push((entry[9], word(&entry, 32, 8)));
    }
    Ok(found)
}

/// Minimum homogeneous physical core count at which [`Mode::Fast`] reserves
/// cores beyond [`CONSOLE_PROCESSORS`] (`14`) for background compilation,
/// decompression, audio and driver work (e.g. 18C/36T workstation CPU -> 14
/// title/frame cores + 4 uncontended background cores).
const MANY_CORE_HOMOGENEOUS_MIN: usize = 16;

/// Third-level caches in processor group 0: `(size_bytes, processor_mask)`.
fn l3_caches() -> Vec<(u64, u64)> {
    /// A cache's entry: its level at 8, its size at 12, its processors'
    /// mask at 40 and their group at 48.
    const ENTRY: usize = 56;
    described(CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= ENTRY && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(entry, 12, 4), word(entry, 40, 8)))
        .collect()
}

/// Outcome of affinity selection for [`Mode::Fast`] or [`Mode::Ccd0`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selection {
    /// Heterogeneous CPU (hybrid efficiency classes or asymmetric 3D V-Cache):
    /// bind to the faster / larger-L3 cores, isolating background workers on
    /// the remaining processors when present.
    Better { mask: u64 },
    /// `KN_CORES=ccd0` on a multi-L3 CPU (`>= 2` L3 cache domains): bind to
    /// the first L3 cache domain.
    Ccd0 {
        mask: u64,
        l3_domains: usize,
        l3_bytes: u64,
    },
    /// Symmetric Dual-CCD desktop CPU (`12`–`16` physical cores across `>= 2`
    /// equal `>= 16 MiB` L3 CCDs, `6`–`8` cores per CCD, e.g. Ryzen 9 5900X /
    /// 7900X / 9900X `6+6` or 5950X / 7950X / 9950X `8+8`) in [`Mode::Fast`]:
    /// - Zone 1 (`ccd0_mask`): Title simulation/render + `subrender` parallel
    ///   recording threads exclusively share `CCD0`'s single L3 cache.
    /// - Zone 2 (`submit_mask`): When `CCD1+` has `>= 4` physical cores, the
    ///   first `2` physical cores of `CCD1` are dedicated to
    ///   `THREAD_PRIORITY_HIGHEST` D3D12 host submission / `execute_own` /
    ///   copy-queue / FSR FG threads (`frame_thread()`), offloading driver
    ///   submission work off `CCD0` (falls back to `ccd0_mask` if `CCD1+` has
    ///   `< 4` allowed physical cores).
    /// - Zone 3 (`bg_mask`): Remaining physical cores of `CCD1+` (`>= 2` cores
    ///   in 3-zone mode) isolate background PSO / DirectStorage / XMA2 workers
    ///   from both Zone 1 and Zone 2.
    DualCcdSplit {
        ccd0_mask: u64,
        submit_mask: u64,
        bg_mask: u64,
        l3_domains: usize,
        l3_bytes: u64,
        ccd0_cores: usize,
        submit_cores: usize,
        bg_cores: usize,
    },
    /// Homogeneous many-core CPU (`>= 16` physical cores in group 0): bind
    /// title threads to the first [`CONSOLE_PROCESSORS`] (`14`) physical cores,
    /// dedicate `1` (16–17C) or `2` (18C+) physical cores exclusively to host
    /// D3D12 GPU submission & frame-pacer threads (`frame_mask`) so submission
    /// overlaps 100% in parallel without sharing L1/L2/SMT with title workers,
    /// and leave the remaining physical cores uncontended for background work.
    HomogeneousManyCore {
        title_mask: u64,
        frame_mask: u64,
        total_cores: usize,
        title_cores: usize,
        frame_cores: usize,
    },
    /// Homogeneous single-CCD CPU with `< 16` physical cores in `fast` mode:
    /// leave unbound.
    AllAlike { dual_ccd_hint: bool },
    /// Heterogeneous CPU whose fastest core class / cache domain has fewer logical
    /// processors than [`CONSOLE_PROCESSORS`] (`14`) in `fast` mode (e.g. 6P/12T + 8E
    /// or 8P/8T non-SMT + 16E): leave unbound so the title is not starved.
    TooFewFastProcessors { mask: u64 },
    /// `KN_CORES=ccd0` where the process mask already lies inside `CCD0`.
    AlreadyWithinCcd0,
}

fn has_console_capacity(mask: u64) -> bool {
    mask.count_ones() >= CONSOLE_PROCESSORS as u32
}

/// Minimum L3 cache size per CCD (`16 MiB`) and physical core count on `CCD0`
/// (`6` cores, e.g. `6+6` Ryzen 9 9900X) for automatic Dual-CCD split in `fast` mode.
const DUAL_CCD_MIN_L3_BYTES: u64 = 16 << 20;
const DUAL_CCD_MIN_CORES: usize = 6;
const DUAL_CCD_MAX_TOTAL_CORES: usize = 16;
const DUAL_CCD_SUBMIT_CORES: usize = 2;
const DUAL_CCD_MIN_OTHER_CORES_FOR_3ZONE: usize = 4;

/// Pure topology selection for `mode` (`Mode::Fast` or `Mode::Ccd0`), returning
/// `(selection, ccd0_fell_back_to_fast)`.
fn select_affinity(
    mode: Mode,
    cores: &[(u8, u64)],
    caches: &[(u64, u64)],
    allowed: u64,
) -> Option<(Selection, bool)> {
    let fastest = cores.iter().map(|&(class, _)| class).max()?;
    let mut fast_cores: Vec<u64> = cores
        .iter()
        .filter(|&&(class, mask)| class == fastest && mask != 0)
        .map(|&(_, mask)| mask)
        .collect();
    if fast_cores.is_empty() {
        return None;
    }
    fast_cores.sort_unstable_by_key(|mask| mask.trailing_zeros());
    let fast = fast_cores.iter().fold(0u64, |all, &mask| all | mask);

    let mut l3: Vec<(u64, u64)> = caches
        .iter()
        .copied()
        .filter(|&(_, mask)| mask & fast != 0)
        .collect();
    l3.sort_unstable_by_key(|&(_, mask)| (mask & fast).trailing_zeros());

    let mut ccd0_fallback = false;
    if mode == Mode::Ccd0 {
        if l3.len() >= 2 {
            let wanted = l3[0].1 & fast & allowed;
            if wanted == 0 || wanted == allowed {
                return Some((Selection::AlreadyWithinCcd0, false));
            }
            return Some((
                Selection::Ccd0 {
                    mask: wanted,
                    l3_domains: l3.len(),
                    l3_bytes: l3[0].0,
                },
                false,
            ));
        }
        ccd0_fallback = true;
    }

    let largest = l3.iter().map(|&(size, _)| size).max();
    let under = l3
        .iter()
        .filter(|&&(size, _)| Some(size) == largest)
        .fold(0u64, |all, &(_, mask)| all | mask);
    let better = if under & fast != 0 { under & fast } else { fast };
    let wanted = better & allowed;
    if wanted != 0 && wanted != allowed {
        // The title expects 14 logical processors across its seven two-way cores.
        if !has_console_capacity(wanted) {
            return Some((Selection::TooFewFastProcessors { mask: wanted }, ccd0_fallback));
        }
        return Some((Selection::Better { mask: wanted }, ccd0_fallback));
    }

    let allowed_cores: Vec<u64> = fast_cores
        .into_iter()
        .map(|mask| mask & allowed)
        .filter(|&mask| mask != 0)
        .collect();

    // Symmetric Dual-CCD desktop CPUs (`12`–`16` cores across `>= 2` equal
    // `>= 16 MiB` L3 CCDs, e.g. `6+6` Ryzen 9 9900X or `8+8` Ryzen 9 9950X):
    // when CCD1+ has `>= 4` physical cores, form a 3-zone Dual-CCD split:
    //   Zone 1 (`ccd0_mask`): Title + `subrender` exclusively on CCD0's L3
    //   Zone 2 (`submit_mask`): first `2` physical cores of CCD1 for D3D12 submission / frame threads
    //   Zone 3 (`bg_mask`): remaining `>= 2` physical cores of CCD1+ for PSO / DirectStorage / XMA2
    if l3.len() >= 2
        && l3[0].0 >= DUAL_CCD_MIN_L3_BYTES
        && allowed_cores.len() <= DUAL_CCD_MAX_TOTAL_CORES
    {
        let ccd0_mask = l3[0].1 & fast & allowed;
        let other_mask = allowed & !ccd0_mask;
        let ccd0_cores = allowed_cores
            .iter()
            .filter(|&&c| c & ccd0_mask != 0)
            .count();
        let other_cores: Vec<u64> = allowed_cores
            .iter()
            .copied()
            .filter(|&c| c & ccd0_mask == 0)
            .collect();
        if ccd0_mask != 0 && other_mask != 0 && ccd0_cores >= DUAL_CCD_MIN_CORES {
            let ccd1_cores: Vec<u64> = other_cores
                .iter()
                .copied()
                .filter(|&c| c & l3[1].1 != 0)
                .collect();
            let (submit_mask, bg_mask, submit_cores, bg_cores) =
                if other_cores.len() >= DUAL_CCD_MIN_OTHER_CORES_FOR_3ZONE
                    && ccd1_cores.len() >= DUAL_CCD_SUBMIT_CORES
                {
                    let submit = ccd1_cores[..DUAL_CCD_SUBMIT_CORES]
                        .iter()
                        .fold(0u64, |all, &c| all | c);
                    let bg = other_mask & !submit;
                    (
                        submit,
                        bg,
                        DUAL_CCD_SUBMIT_CORES,
                        other_cores.len() - DUAL_CCD_SUBMIT_CORES,
                    )
                } else {
                    (ccd0_mask, other_mask, 0, other_cores.len())
                };
            return Some((
                Selection::DualCcdSplit {
                    ccd0_mask,
                    submit_mask,
                    bg_mask,
                    l3_domains: l3.len(),
                    l3_bytes: l3[0].0,
                    ccd0_cores,
                    submit_cores,
                    bg_cores,
                },
                ccd0_fallback,
            ));
        }
    }

    if allowed_cores.len() >= MANY_CORE_HOMOGENEOUS_MIN {
        let title_mask = allowed_cores[..CONSOLE_PROCESSORS]
            .iter()
            .fold(0u64, |all, &mask| all | mask);
        let extra = allowed_cores.len() - CONSOLE_PROCESSORS;
        let frame_cores = if extra >= 4 { 2 } else { 1 };
        let frame_mask = allowed_cores[CONSOLE_PROCESSORS..CONSOLE_PROCESSORS + frame_cores]
            .iter()
            .fold(0u64, |all, &mask| all | mask);
        if title_mask != 0 && frame_mask != 0 && title_mask != allowed {
            return Some((
                Selection::HomogeneousManyCore {
                    title_mask,
                    frame_mask,
                    total_cores: allowed_cores.len(),
                    title_cores: CONSOLE_PROCESSORS,
                    frame_cores,
                },
                ccd0_fallback,
            ));
        }
    }

    Some((
        Selection::AllAlike {
            dual_ccd_hint: l3.len() >= 2,
        },
        ccd0_fallback,
    ))
}

/// What `KN_CORES` asks for (the module's text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Fast,
    Ccd0,
    Title,
    Free,
}

/// The mode, read when first asked ([`start`]).
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = kn_core::env_var("KN_CORES").ok();
        let trimmed = raw.as_deref().map(str::trim);
        let mode = match trimmed.map(str::to_ascii_lowercase).as_deref() {
            Some("title") => Mode::Title,
            Some("free") => Mode::Free,
            Some("ccd0") => Mode::Ccd0,
            Some("fast" | "") | None => Mode::Fast,
            Some(_) => {
                let other = trimmed.unwrap_or_default();
                tracing::warn!(
                    "thread placement: KN_CORES={other} is none of fast, ccd0, title and free; fast is used"
                );
                Mode::Fast
            }
        };
        if mode == Mode::Free {
            tracing::info!("thread placement: KN_CORES=free; nothing is bound");
        }
        mode
    })
}

/// Parses `KN_FRAME_PRIORITY` (`highest` by default, `above_normal`, or `normal`).
fn parse_frame_priority(raw: Option<&str>) -> Result<i32, &str> {
    let Some(raw) = raw else {
        return Ok(THREAD_PRIORITY_HIGHEST);
    };
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "" | "highest" | "2" => Ok(THREAD_PRIORITY_HIGHEST),
        "above_normal" | "above" | "1" => Ok(THREAD_PRIORITY_ABOVE_NORMAL),
        "normal" | "0" | "off" | "none" => Ok(THREAD_PRIORITY_NORMAL),
        _ => Err(trimmed),
    }
}

fn priority_label(priority: i32) -> &'static str {
    match priority {
        THREAD_PRIORITY_HIGHEST => "THREAD_PRIORITY_HIGHEST",
        THREAD_PRIORITY_ABOVE_NORMAL => "THREAD_PRIORITY_ABOVE_NORMAL",
        THREAD_PRIORITY_NORMAL => "THREAD_PRIORITY_NORMAL",
        _ => "custom",
    }
}

/// Win32 thread priority applied to GPU frame/submission threads (`KN_FRAME_PRIORITY`).
fn frame_priority() -> i32 {
    static PRIORITY: OnceLock<i32> = OnceLock::new();
    *PRIORITY.get_or_init(|| {
        let raw = kn_core::env_var("KN_FRAME_PRIORITY").ok();
        match parse_frame_priority(raw.as_deref()) {
            Ok(p) => p,
            Err(other) => {
                tracing::warn!(
                    "thread placement: KN_FRAME_PRIORITY={other} is none of highest, above_normal and normal; \
                     highest is used"
                );
                THREAD_PRIORITY_HIGHEST
            }
        }
    })
}

/// Reads the mode, computes thread affinity ([`Mode::Fast`] / [`Mode::Ccd0`]),
/// and registers [`frame_thread`] for the layer's GPU frame/submission threads
/// (always registered unless `KN_CORES=free` AND `KN_FRAME_PRIORITY=normal|0`).
/// Called once, before any title code runs.
pub fn start() {
    let current_mode = mode();
    let bound = bound_to();
    let priority = frame_priority();
    if !(current_mode == Mode::Free && priority == THREAD_PRIORITY_NORMAL) {
        if priority != THREAD_PRIORITY_NORMAL {
            tracing::info!(
                priority,
                level = priority_label(priority),
                "thread placement: GPU frame and submission threads boosted to {} ({}) (KN_FRAME_PRIORITY)",
                priority_label(priority),
                priority,
            );
        }
        kn_gpu::on_frame_thread(frame_thread);
        kn_gpu::on_background_thread(background_thread);
        #[cfg(feature = "diagnostics")]
        if bound.is_some() {
            kn_gpu::on_report(report);
        }
    }
    let _ = bound;
}

/// The `(title_mask, frame_mask, bg_mask)` processor sets the title's threads,
/// the layer's GPU frame/submission threads, and isolated background workers
/// are bound to (`bg_mask == 0` when no dedicated background core subset exists).
fn bound_masks() -> Option<(usize, usize, usize)> {
    static BOUND: OnceLock<Option<(usize, usize, usize)>> = OnceLock::new();
    *BOUND.get_or_init(|| match mode() {
        Mode::Fast | Mode::Ccd0 => chosen(mode()),
        Mode::Title | Mode::Free => None,
    })
}

fn bound_to() -> Option<usize> {
    bound_masks().map(|(title_mask, _, _)| title_mask)
}

fn chosen(mode: Mode) -> Option<(usize, usize, usize)> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        tracing::warn!("thread placement: the host would not say the process's processors; nothing is bound");
        return None;
    }
    let Ok(cores) = classed_cores() else {
        tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
        return None;
    };
    let caches = l3_caches();
    let Some((selection, ccd0_fallback)) = select_affinity(mode, &cores, &caches, allowed as u64) else {
        tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
        return None;
    };
    if ccd0_fallback {
        tracing::info!(
            l3_domains = caches.len(),
            "thread placement: KN_CORES=ccd0 requested, but the host does not report multiple L3 cache domains; \
             using fast placement"
        );
    }
    match selection {
        Selection::Better { mask } => {
            let bg_mask = (allowed as u64) & !mask;
            tracing::info!(
                bound = listed(mask),
                bg_reserved = listed(bg_mask),
                free = listed(allowed as u64),
                "thread placement: the title's threads and the layer's frame threads are bound to the host's better \
                 cores as each starts; background workers run on the remaining processors"
            );
            Some((mask as usize, mask as usize, bg_mask as usize))
        }
        Selection::Ccd0 {
            mask,
            l3_domains,
            l3_bytes,
        } => {
            let bg_mask = (allowed as u64) & !mask;
            tracing::info!(
                ccd0 = listed(mask),
                bg_reserved = listed(bg_mask),
                free = listed(allowed as u64),
                l3_domains,
                l3_mb = l3_bytes >> 20,
                "thread placement: KN_CORES=ccd0: binding title and GPU frame threads to the first L3 cache domain \
                 ({} MB, processors {}) to eliminate cross-CCD Infinity Fabric latency; background workers isolated on ({})",
                l3_bytes >> 20,
                listed(mask),
                listed(if bg_mask != 0 { bg_mask } else { allowed as u64 }),
            );
            Some((mask as usize, mask as usize, bg_mask as usize))
        }
        Selection::DualCcdSplit {
            ccd0_mask,
            submit_mask,
            bg_mask,
            l3_domains,
            l3_bytes,
            ccd0_cores,
            submit_cores,
            bg_cores,
        } => {
            if submit_cores > 0 {
                tracing::info!(
                    ccd0_title = listed(ccd0_mask),
                    ccd1_submit = listed(submit_mask),
                    ccd1_bg = listed(bg_mask),
                    ccd0_cores,
                    submit_cores,
                    bg_cores,
                    l3_domains,
                    l3_mb = l3_bytes >> 20,
                    "thread placement: Dual-CCD CPU detected ({l3_domains} x {} MB L3): 3-zone Dual-CCD isolation \
                     active — Zone 1 title & subrender threads on CCD0 ({ccd0_cores} cores, processors {}), Zone 2 \
                     D3D12 submission & frame threads on CCD1 ({submit_cores} cores, processors {}), and Zone 3 \
                     background PSO/DirectStorage/XMA2 workers on CCD1+ ({bg_cores} cores, processors {})",
                    l3_bytes >> 20,
                    listed(ccd0_mask),
                    listed(submit_mask),
                    listed(bg_mask),
                );
            } else {
                tracing::info!(
                    ccd0 = listed(ccd0_mask),
                    ccd1_bg = listed(bg_mask),
                    ccd0_cores,
                    bg_cores,
                    l3_domains,
                    l3_mb = l3_bytes >> 20,
                    "thread placement: Dual-CCD CPU detected ({l3_domains} x {} MB L3): auto-isolating title, \
                     subrender & GPU frame threads on CCD0 ({ccd0_cores} cores, processors {}), and isolating \
                     background PSO/DirectStorage/XMA2 workers onto CCD1+ ({bg_cores} cores, processors {})",
                    l3_bytes >> 20,
                    listed(ccd0_mask),
                    listed(bg_mask),
                );
            }
            Some((ccd0_mask as usize, submit_mask as usize, bg_mask as usize))
        }
        Selection::HomogeneousManyCore {
            title_mask,
            frame_mask,
            total_cores,
            title_cores,
            frame_cores,
        } => {
            let bg_cores = total_cores - title_cores - frame_cores;
            let bg_mask = (allowed as u64) & !(title_mask | frame_mask);
            tracing::info!(
                total_cores,
                title_cores,
                frame_cores,
                bg_cores,
                title_bound = listed(title_mask),
                frame_bound = listed(frame_mask),
                bg_reserved = listed(bg_mask),
                "thread placement: homogeneous many-core CPU ({total_cores} physical cores): 3-zone physical core \
                 isolation active — title threads on {title_cores} cores ({}), GPU submission & frame-pacer threads on \
                 {frame_cores} dedicated cores ({}), and {bg_cores} cores ({}) reserved for background PSO/DirectStorage/audio",
                listed(title_mask),
                listed(frame_mask),
                listed(bg_mask),
            );
            Some((title_mask as usize, frame_mask as usize, bg_mask as usize))
        }
        Selection::AllAlike { dual_ccd_hint } => {
            if dual_ccd_hint {
                tracing::info!(
                    processors = listed(allowed as u64),
                    "thread placement: the host's cores are all alike to the process (multiple equal-sized L3 cache \
                     domains detected; set KN_CORES=ccd0 to pin title + frame threads to CCD0); nothing is bound"
                );
            } else {
                tracing::info!(
                    processors = listed(allowed as u64),
                    "thread placement: the host's cores are all alike to the process; nothing is bound"
                );
            }
            None
        }
        Selection::TooFewFastProcessors { mask } => {
            tracing::info!(
                fastest = listed(mask),
                processors = mask.count_ones(),
                required = CONSOLE_PROCESSORS,
                "thread placement: the fastest host core class has fewer processors than the console title needs; \
                 nothing is bound"
            );
            None
        }
        Selection::AlreadyWithinCcd0 => {
            tracing::info!(
                processors = listed(allowed as u64),
                "thread placement: KN_CORES=ccd0: the process's affinity mask already lies within the first L3 \
                 cache domain; nothing further is bound"
            );
            None
        }
    }
}

/// Whose a bound thread is.
#[derive(Clone, Copy)]
enum Side {
    Title = 0,
    Layer = 1,
    Background = 3,
}

/// Threads bound so far: the title's, the layer's frame threads; and binds
/// the host refused.
static BOUND_THREADS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Binds `thread` to [`bound_masks`]'s title, frame, or background processors, if any.
fn bind(thread: *mut c_void, side: Side) {
    let Some((title_mask, frame_mask, bg_mask)) = bound_masks() else { return };
    let mask = match side {
        Side::Title => title_mask,
        Side::Layer => frame_mask,
        Side::Background => {
            if bg_mask == 0 {
                return;
            }
            bg_mask
        }
    };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BOUND_THREADS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    if (side as usize) < 2 {
        BOUND_THREADS[side as usize].fetch_add(1, Relaxed);
    }
}

fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

/// Binds the calling thread, one that runs title code, where the title's
/// threads run (the module's text). Called first by such a thread.
pub fn title_thread() {
    bind(current_thread(), Side::Title);
}

/// Isolates a background worker thread (post-hold PSO compilers, DirectStorage
/// store/decompression, XMA2 audio decoder) onto the dedicated background cores
/// or secondary CCD (`CCD1`) when available.
pub fn background_thread() {
    bind(current_thread(), Side::Background);
}

/// [`title_thread`] + Win32 thread priority boost for a thread of the layer's
/// that does a frame's work (`kn_gpu::on_frame_thread`).
fn frame_thread() {
    bind(current_thread(), Side::Layer);
    let priority = frame_priority();
    if priority != THREAD_PRIORITY_NORMAL {
        // SAFETY: boosts the calling GPU frame thread's own Win32 scheduling priority.
        unsafe {
            SetThreadPriority(GetCurrentThread(), priority);
        }
    }
}

/// The report's line, when threads were bound since the last one.
#[cfg(feature = "diagnostics")]
fn report() {
    static SAID: Mutex<[u64; 3]> = Mutex::new([0; 3]);
    let now: [u64; 3] = std::array::from_fn(|i| BOUND_THREADS[i].load(Relaxed));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said == now {
        return;
    }
    *said = now;
    tracing::debug!(
        "thread placement: bound to the better cores so far: {} title threads, {} of the layer's frame threads; \
         {} binds refused",
        now[0],
        now[1],
        now[2]
    );
}

/// `CREATE_SUSPENDED`.
const CREATE_SUSPENDED: u32 = 4;

/// A title image's new thread, bound where the title's threads run (the
/// module's text) before it runs: created suspended, bound, then let go
/// unless the title asked for it suspended.
pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);
    if bound_to().is_none() {
        return create(attributes, stack, start, parameter, flags, id);
    }
    let thread = create(attributes, stack, start, parameter, flags | CREATE_SUSPENDED, id);
    if thread.is_null() {
        return thread;
    }
    bind(thread, Side::Title);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

/// What [`SetThreadAffinityMask`] does with a mask asked by a title image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AffinityAction {
    /// Keep [`bound_to`]'s mask (`Mode::Fast` or `Mode::Ccd0` when bound) and report it as the
    /// previous mask.
    KeepBound(usize),
    /// Drop the console mask without calling the host (`Mode::Free`, unbound `Mode::Fast` or
    /// `Mode::Ccd0`, or `Mode::Title` when the host lacks one fast core per console processor)
    /// and report the thread's existing mask.
    DropMask { title_mode: bool },
    /// Translate console processors to the host's mapped core mask (`Mode::Title`).
    Translate(u64),
    /// Pass through to `kernel32!SetThreadAffinityMask` (`mask == 0`, or non-console masks in
    /// `Mode::Title`).
    PassThrough,
}

fn decide_affinity_mask(
    mode: Mode,
    bound: Option<usize>,
    mask: usize,
    place_title: impl FnOnce(u64) -> Placed,
) -> AffinityAction {
    if mask == 0 {
        return AffinityAction::PassThrough;
    }
    match mode {
        Mode::Title => match place_title(mask as u64) {
            Placed::AsItIs => AffinityAction::PassThrough,
            Placed::Host(host) => AffinityAction::Translate(host),
            Placed::Dropped => AffinityAction::DropMask { title_mode: true },
        },
        Mode::Fast | Mode::Ccd0 | Mode::Free => match bound {
            Some(bound) => AffinityAction::KeepBound(bound),
            None => AffinityAction::DropMask { title_mode: false },
        },
    }
}

/// The mask `thread` currently runs on, as `SetThreadAffinityMask` would have returned had it
/// changed it (`0` if `thread` is not a valid thread handle).
fn current_thread_mask(thread: *mut c_void) -> usize {
    let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
    let mut previous = GroupAffinity {
        mask: 0,
        group: 0,
        reserved: [0; 3],
    };
    if get(thread, &mut previous) == 0 {
        0
    } else {
        previous.mask
    }
}

/// A title image's mask for a thread: in [`Mode::Fast`], [`Mode::Ccd0`] and
/// [`Mode::Free`] not passed on (the module's text; the answer is the mask the
/// thread already has); in [`Mode::Title`] translated from console processors
/// to host cores just like [`SetThreadGroupAffinity`].
pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    static SAID: std::sync::Once = std::sync::Once::new();
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    let log_dropped = || {
        SAID.call_once(|| {
            tracing::debug!(
                asked = listed(mask as u64),
                "thread placement: a title image places a thread with SetThreadAffinityMask; not passed on"
            )
        });
    };
    match decide_affinity_mask(mode(), bound_to(), mask, placed) {
        AffinityAction::KeepBound(bound) => {
            log_dropped();
            bound
        }
        AffinityAction::DropMask { title_mode } => {
            if title_mode {
                said(mask as u64, None, true);
            } else {
                log_dropped();
            }
            current_thread_mask(thread)
        }
        AffinityAction::Translate(host_mask) => {
            let previous = set(thread, host_mask as usize);
            said(mask as u64, Some(host_mask), previous != 0);
            previous
        }
        AffinityAction::PassThrough => set(thread, mask),
    }
}

fn host_cores() -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    // (efficiency class, the core's processors)
    let found = classed_cores()?;
    // On a host with two kinds of core, the faster kind (the higher class).
    let fastest = found.iter().map(|core| core.0).max().ok_or(NoCores::NotTold)?;
    let mut masks: Vec<u64> = found.iter().filter(|core| core.0 == fastest && core.1 != 0).map(|core| core.1).collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(NoCores::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

/// The processors of `mask` as text: "8-12", "0-7, 13".
fn listed(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first { format!("{first}") } else { format!("{first}-{}", n - 1) });
    }
    out.join(", ")
}

/// What the layer does with a mask the title places a thread with, in
/// [`Mode::Title`].
enum Placed {
    /// A mask of console processors: these host processors.
    Host(u64),
    /// A mask of console processors on a host with no core for each: the
    /// thread is not placed.
    Dropped,
    /// Not console processors (no processor, or one past the console's:
    /// the title's mask of "all", which it makes from the host's own
    /// count): to the host as it is.
    AsItIs,
}

fn placed(mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match cores() {
        Ok(cores) => Placed::Host(
            (0..CONSOLE_PROCESSORS).filter(|k| mask >> k & 1 == 1).fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => Placed::Dropped,
    }
}

/// Says each mask of console processors the title places threads with once,
/// with what became of it.
fn said(mask: u64, host: Option<u64>, done: bool) {
    static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = listed(mask),
            host = listed(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(console = listed(mask), "thread placement: the title places a thread on console processors; not passed on"),
    }
}

/// The title's placement of a thread: not passed on, or translated from the
/// console's processors to the host's, by the mode (the module's text).
pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    // SAFETY: the title passes a `GROUP_AFFINITY`.
    let asked = unsafe { affinity.read_unaligned() };
    let placed = if mode() == Mode::Title { placed(asked.mask as u64) } else { Placed::Dropped };
    match placed {
        Placed::AsItIs => set(thread, affinity, previous),
        Placed::Host(mask) => {
            // (The group as the title has it: it reads the thread's own
            // first, and the cores are all of group 0.)
            let host = GroupAffinity { mask: mask as usize, ..asked };
            let done = set(thread, &host, previous);
            said(asked.mask as u64, Some(mask), done != 0);
            done
        }
        Placed::Dropped => {
            said(asked.mask as u64, None, true);
            if previous.is_null() {
                return 1;
            }
            // What the thread has, as the call would have told it.
            let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
            get(thread, previous)
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![hle_export!(SetThreadGroupAffinity), hle_export!(SetThreadAffinityMask), hle_export!(CreateThread)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smt_cores(count: usize, class: u8, start_lp: usize) -> Vec<(u8, u64)> {
        (0..count)
            .map(|i| (class, 0b11u64 << (start_lp + i * 2)))
            .collect()
    }

    #[test]
    fn many_core_18c_36t_splits_14_title_2_frame_2_background_cores_in_fast_mode() {
        let cores = smt_cores(18, 0, 0);
        let allowed = (1u64 << 36) - 1;
        let caches = vec![(45 << 20, allowed)];
        let (sel, fallback) = select_affinity(Mode::Fast, &cores, &caches, allowed).unwrap();
        assert!(!fallback);
        let expected_title = (1u64 << 28) - 1;
        let expected_frame = ((1u64 << 32) - 1) ^ expected_title;
        assert_eq!(
            sel,
            Selection::HomogeneousManyCore {
                title_mask: expected_title,
                frame_mask: expected_frame,
                total_cores: 18,
                title_cores: 14,
                frame_cores: 2,
            }
        );
        assert_eq!(listed(expected_title), "0-27");
        assert_eq!(listed(expected_frame), "28-31");
        assert_eq!(listed(allowed & !(expected_title | expected_frame)), "32-35");
    }

    #[test]
    fn many_core_18c_36t_cluster_on_die_supports_both_fast_and_ccd0() {
        let cores = smt_cores(18, 0, 0);
        let allowed = (1u64 << 36) - 1;
        let half0 = (1u64 << 18) - 1;
        let half1 = allowed ^ half0;
        let caches = vec![(22_544_384, half0), (22_544_384, half1)];
        let expected_title = (1u64 << 28) - 1;
        let expected_frame = ((1u64 << 32) - 1) ^ expected_title;

        let (fast_sel, _) = select_affinity(Mode::Fast, &cores, &caches, allowed).unwrap();
        assert_eq!(
            fast_sel,
            Selection::HomogeneousManyCore {
                title_mask: expected_title,
                frame_mask: expected_frame,
                total_cores: 18,
                title_cores: 14,
                frame_cores: 2,
            }
        );

        let (ccd0_sel, fallback) = select_affinity(Mode::Ccd0, &cores, &caches, allowed).unwrap();
        assert!(!fallback);
        assert_eq!(
            ccd0_sel,
            Selection::Ccd0 {
                mask: half0,
                l3_domains: 2,
                l3_bytes: 22_544_384,
            }
        );
    }

    #[test]
    fn ryzen_9_9900x_12c_24t_and_9950x_16c_32t_dual_ccd_auto_split() {
        let cores = smt_cores(12, 0, 0);
        let allowed = (1u64 << 24) - 1;
        let ccd0 = 0x0000_0fff;
        let ccd1 = 0x00ff_f000;
        let ccd1_submit = 0x0000_f000;
        let ccd1_bg = 0x00ff_0000;
        // Even if OS reports CCD1 before CCD0, sorting selects CCD0 (`0-11`),
        // first 2 physical cores of CCD1 (`12-15`) for GPU submission, and
        // remaining 4 physical cores of CCD1 (`16-23`) for background work.
        let caches = vec![(32 << 20, ccd1), (32 << 20, ccd0)];

        let (fast_sel, _) = select_affinity(Mode::Fast, &cores, &caches, allowed).unwrap();
        assert_eq!(
            fast_sel,
            Selection::DualCcdSplit {
                ccd0_mask: ccd0,
                submit_mask: ccd1_submit,
                bg_mask: ccd1_bg,
                l3_domains: 2,
                l3_bytes: 32 << 20,
                ccd0_cores: 6,
                submit_cores: 2,
                bg_cores: 4,
            }
        );
        assert_eq!(listed(ccd0), "0-11");
        assert_eq!(listed(ccd1_submit), "12-15");
        assert_eq!(listed(ccd1_bg), "16-23");
        assert_eq!(ccd0 & ccd1_submit, 0);
        assert_eq!(ccd0 & ccd1_bg, 0);
        assert_eq!(ccd1_submit & ccd1_bg, 0);
        assert_eq!(ccd0 | ccd1_submit | ccd1_bg, allowed);

        let (ccd0_sel, fallback) = select_affinity(Mode::Ccd0, &cores, &caches, allowed).unwrap();
        assert!(!fallback);
        assert_eq!(
            ccd0_sel,
            Selection::Ccd0 {
                mask: ccd0,
                l3_domains: 2,
                l3_bytes: 32 << 20,
            }
        );

        // 16C/32T Dual-CCD Ryzen 9 (8+8, 2 x 32 MB L3) also 3-zone splits:
        // Zone 1 CCD0 `0-15` (8C), Zone 2 CCD1 submit `16-19` (2C), Zone 3 CCD1 bg `20-31` (6C).
        let r9_16c = smt_cores(16, 0, 0);
        let r9_allowed = (1u64 << 32) - 1;
        let r9_caches = vec![(32 << 20, 0x0000_ffff), (32 << 20, 0xffff_0000)];
        let (r9_sel, _) = select_affinity(Mode::Fast, &r9_16c, &r9_caches, r9_allowed).unwrap();
        assert_eq!(
            r9_sel,
            Selection::DualCcdSplit {
                ccd0_mask: 0x0000_ffff,
                submit_mask: 0x000f_0000,
                bg_mask: 0xfff0_0000,
                l3_domains: 2,
                l3_bytes: 32 << 20,
                ccd0_cores: 8,
                submit_cores: 2,
                bg_cores: 6,
            }
        );
        assert_eq!(listed(0x0000_ffff), "0-15");
        assert_eq!(listed(0x000f_0000), "16-19");
        assert_eq!(listed(0xfff0_0000), "20-31");

        // Restricted mask with < 4 physical cores on CCD1+ (`6+2`) falls back cleanly to 2-zone.
        let restricted_allowed = 0x0000_ffff; // 6 cores on CCD0 + 2 cores on CCD1
        let (restricted_sel, _) =
            select_affinity(Mode::Fast, &cores, &caches, restricted_allowed).unwrap();
        assert_eq!(
            restricted_sel,
            Selection::DualCcdSplit {
                ccd0_mask: ccd0,
                submit_mask: ccd0,
                bg_mask: 0x0000_f000,
                l3_domains: 2,
                l3_bytes: 32 << 20,
                ccd0_cores: 6,
                submit_cores: 0,
                bg_cores: 2,
            }
        );

        // Single-CCD 8C/16T (32 MB L3) stays AllAlike unbound across its unified L3.
        let single_8c = smt_cores(8, 0, 0);
        let single_allowed = (1u64 << 16) - 1;
        let single_caches = vec![(32 << 20, single_allowed)];
        let (single_sel, _) =
            select_affinity(Mode::Fast, &single_8c, &single_caches, single_allowed).unwrap();
        assert_eq!(single_sel, Selection::AllAlike { dual_ccd_hint: false });
    }

    #[test]
    fn x3d_and_hybrid_cpus_keep_better_selection() {
        // 16C/32T dual-CCD X3D (96 MB L3 on CCD0, 32 MB L3 on CCD1)
        let x3d_cores = smt_cores(16, 0, 0);
        let x3d_allowed = (1u64 << 32) - 1;
        let x3d_caches = vec![(96 << 20, 0x0000_ffff), (32 << 20, 0xffff_0000)];
        let (x3d_sel, _) =
            select_affinity(Mode::Fast, &x3d_cores, &x3d_caches, x3d_allowed).unwrap();
        assert_eq!(x3d_sel, Selection::Better { mask: 0x0000_ffff });

        // 8P/16T (class 1) + 16E/16T (class 0)
        let mut hybrid_cores = smt_cores(8, 1, 0);
        for i in 0..16 {
            hybrid_cores.push((0, 1u64 << (16 + i)));
        }
        let hybrid_allowed = (1u64 << 32) - 1;
        let hybrid_caches = vec![(36 << 20, hybrid_allowed)];
        let (hybrid_sel, _) =
            select_affinity(Mode::Fast, &hybrid_cores, &hybrid_caches, hybrid_allowed).unwrap();
        assert_eq!(hybrid_sel, Selection::Better { mask: 0x0000_ffff });
    }

    #[test]
    fn fast_mode_does_not_bind_when_the_fastest_class_has_fewer_than_console_processors() {
        let six_performance_cores = (1u64 << 12) - 1;
        let seven_performance_cores = (1u64 << 14) - 1;
        let eight_performance_cores = (1u64 << 16) - 1;

        assert!(!has_console_capacity(six_performance_cores));
        assert!(has_console_capacity(seven_performance_cores));
        assert!(has_console_capacity(eight_performance_cores));

        // 6P/12T (class 1) + 8E/8T (class 0), e.g. i5-13600K or mobile i7-13700H
        let mut small_hybrid = smt_cores(6, 1, 0);
        for i in 0..8 {
            small_hybrid.push((0, 1u64 << (12 + i)));
        }
        let small_allowed = (1u64 << 20) - 1;
        let small_caches = vec![(24 << 20, small_allowed)];
        let (small_sel, _) =
            select_affinity(Mode::Fast, &small_hybrid, &small_caches, small_allowed).unwrap();
        assert_eq!(
            small_sel,
            Selection::TooFewFastProcessors {
                mask: six_performance_cores
            }
        );

        // 8P/8T non-SMT (class 1) + 16E/16T (class 0), e.g. Core Ultra 9 285K
        let mut non_smt_hybrid: Vec<(u8, u64)> = (0..8).map(|i| (1, 1u64 << i)).collect();
        for i in 0..16 {
            non_smt_hybrid.push((0, 1u64 << (8 + i)));
        }
        let non_smt_allowed = (1u64 << 24) - 1;
        let non_smt_caches = vec![(36 << 20, non_smt_allowed)];
        let (non_smt_sel, _) =
            select_affinity(Mode::Fast, &non_smt_hybrid, &non_smt_caches, non_smt_allowed).unwrap();
        assert_eq!(non_smt_sel, Selection::TooFewFastProcessors { mask: 0xff });

        // 7P/14T (class 1) + 8E/8T (class 0) meets CONSOLE_PROCESSORS (14) and binds to P-cores.
        let mut seven_p_hybrid = smt_cores(7, 1, 0);
        for i in 0..8 {
            seven_p_hybrid.push((0, 1u64 << (14 + i)));
        }
        let seven_p_allowed = (1u64 << 22) - 1;
        let seven_p_caches = vec![(30 << 20, seven_p_allowed)];
        let (seven_p_sel, _) =
            select_affinity(Mode::Fast, &seven_p_hybrid, &seven_p_caches, seven_p_allowed).unwrap();
        assert_eq!(
            seven_p_sel,
            Selection::Better {
                mask: seven_performance_cores
            }
        );
    }

    #[test]
    fn set_thread_affinity_mask_drops_console_masks_in_fast_ccd0_and_free_even_when_unbound() {
        // Bound `Mode::Fast` and `Mode::Ccd0` keep returning the bound mask.
        for mode in [Mode::Fast, Mode::Ccd0] {
            assert_eq!(
                decide_affinity_mask(mode, Some(0x0fff), 1 << 4, |_| unreachable!()),
                AffinityAction::KeepBound(0x0fff),
                "{mode:?}"
            );
        }
        // Unbound `Mode::Fast` (uniform CPUs like 7800X3D/9800X3D or small/non-SMT hybrids),
        // unbound `Mode::Ccd0`, and `Mode::Free` must drop console single-processor masks
        // instead of pinning onto raw logical CPUs.
        for mode in [Mode::Fast, Mode::Ccd0, Mode::Free] {
            assert_eq!(
                decide_affinity_mask(mode, None, 1 << 4, |_| unreachable!()),
                AffinityAction::DropMask { title_mode: false },
                "{mode:?}"
            );
        }
        // `mask == 0` still passes through so Win32 reports ERROR_INVALID_PARAMETER.
        for (mode, bound) in [
            (Mode::Fast, Some(0xff)),
            (Mode::Fast, None),
            (Mode::Ccd0, Some(0x0fff)),
            (Mode::Ccd0, None),
            (Mode::Free, None),
            (Mode::Title, None),
        ] {
            assert_eq!(
                decide_affinity_mask(mode, bound, 0, |_| unreachable!()),
                AffinityAction::PassThrough,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn set_thread_affinity_mask_translates_or_drops_in_title_mode() {
        assert_eq!(
            decide_affinity_mask(Mode::Title, None, 1 << 2, |_| Placed::Host(0x30)),
            AffinityAction::Translate(0x30)
        );
        assert_eq!(
            decide_affinity_mask(Mode::Title, None, 1 << 2, |_| Placed::Dropped),
            AffinityAction::DropMask { title_mode: true }
        );
        assert_eq!(
            decide_affinity_mask(Mode::Title, None, 1 << CONSOLE_PROCESSORS, |_| Placed::AsItIs),
            AffinityAction::PassThrough
        );
    }

    #[test]
    fn current_thread_mask_reports_live_non_zero_affinity_and_rejects_null() {
        assert_ne!(current_thread_mask(current_thread()), 0);
        assert_eq!(current_thread_mask(std::ptr::null_mut()), 0);
    }

    #[test]
    fn frame_priority_parsing() {
        assert_eq!(parse_frame_priority(None), Ok(THREAD_PRIORITY_HIGHEST));
        assert_eq!(parse_frame_priority(Some("highest")), Ok(THREAD_PRIORITY_HIGHEST));
        assert_eq!(parse_frame_priority(Some(" 2 ")), Ok(THREAD_PRIORITY_HIGHEST));
        assert_eq!(parse_frame_priority(Some("above_normal")), Ok(THREAD_PRIORITY_ABOVE_NORMAL));
        assert_eq!(parse_frame_priority(Some("1")), Ok(THREAD_PRIORITY_ABOVE_NORMAL));
        assert_eq!(parse_frame_priority(Some("normal")), Ok(THREAD_PRIORITY_NORMAL));
        assert_eq!(parse_frame_priority(Some("0")), Ok(THREAD_PRIORITY_NORMAL));
        assert_eq!(parse_frame_priority(Some("bogus")), Err("bogus"));
    }
}
