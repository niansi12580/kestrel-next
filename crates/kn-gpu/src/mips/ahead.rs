//! Bounded mip destination preparation, inspired by LarpCity #6457.
//! The submitter retains all copies, barriers, descriptor updates and
//! lifetime decisions. Only device-local texture creation can move.
//! An expired, failed or late request leaves the synchronous path intact.
use super::{Hosted, Op};
use crate::cardmem::Figures;
use std::sync::atomic::{
    AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

const CAPACITY: usize = 128;
const MAX_AGE: Duration = Duration::from_millis(40);
// The queue is atomically taken in full under OPS. Once taken, ignore
// all remaining requests for that batch. Never make a second texture
// for a drain already doing its work just because the worker woke late.
static BATCH: AtomicU64 = AtomicU64::new(0);
struct Job {
    batch: u64,
    at: Instant,
    target: Weak<Hosted>,
}
static WORKER: OnceLock<Option<SyncSender<Job>>> = OnceLock::new();
static QUEUED: AtomicU64 = AtomicU64::new(0);
static FULL: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static PRESSURE: AtomicU64 = AtomicU64::new(0);
static READY: AtomicU64 = AtomicU64::new(0);
static LOST: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);

// Default on for native, non-VR Windows sessions. Unknown explicit
// values fail closed. Check the selected runtime, not the display GPU.
fn enabled(value: Option<&str>, wine: bool, vr: bool) -> bool {
    !wine
        && !vr
        && value.is_none_or(|s| {
            let s = s.trim();
            s == "1" || s.eq_ignore_ascii_case("auto") || s.eq_ignore_ascii_case("on") || s.eq_ignore_ascii_case("true")
        })
}

// Only the winning initializer publishes a count. A loser drops a never
// submitted COM reference on the worker. A real failure (Some(None)) on
// the ordinary path is just as final as an ordinary success.
pub(crate) fn publish<T>(slot: &OnceLock<Option<T>>, value: T, account: impl FnOnce(&T)) -> bool {
    let mut won = false;
    slot.get_or_init(|| {
        account(&value);
        won = true;
        Some(value)
    });
    won
}

fn enough(card: Option<Figures>, system: Option<(u64, u64)>) -> bool {
    let (Some(f), Some((ram, commit))) = (card, system) else {
        return false;
    };
    f.target().saturating_sub(f.used) >= f.reserve().max(384 << 20) && ram >= 1536 << 20 && commit >= 3 << 30
}

impl Job {
    fn current(&self) -> bool {
        self.batch == BATCH.load(Acquire) && self.at.elapsed() <= MAX_AGE
    }
}

pub(crate) fn taken() {
    if matches!(WORKER.get(), Some(Some(_))) {
        BATCH.fetch_add(1, Release);
    }
}

fn make(job: Job) {
    if !job.current() {
        SKIPPED.fetch_add(1, Relaxed);
        return;
    }
    let Some(hosted) = job.target.upgrade().filter(|h| !h.settled()) else {
        SKIPPED.fetch_add(1, Relaxed);
        return;
    };
    if !enough(crate::cardmem::figures(), crate::host::available_memory())
        || !crate::cardmem::may_grow(2 * crate::texheap::BLOCK)
    {
        PRESSURE.fetch_add(1, Relaxed);
        return;
    }
    if hosted.settled() || !job.current() {
        SKIPPED.fetch_add(1, Relaxed);
        return;
    }
    let result = match hosted.place_ahead() {
        Some(true) => &READY,
        Some(false) => &LOST,
        None => &FAILED,
    };
    result.fetch_add(1, Relaxed);
}

fn start() -> Option<SyncSender<Job>> {
    let (tx, rx) = sync_channel(CAPACITY);
    let worker = std::thread::Builder::new().name("kn-mip-ahead".into()).spawn(move || {
        crate::host::background_thread();
        for job in rx {
            make(job);
        }
    });
    if let Err(e) = worker {
        tracing::warn!("mip ahead: creation stays on demand ({e})");
        return None;
    }
    tracing::info!(
        capacity = CAPACITY,
        max_age_ms = MAX_AGE.as_millis() as u64,
        "mip ahead: background texture preparation enabled"
    );
    Some(tx)
}

fn offer(tx: &SyncSender<Job>, ops: &[Op]) {
    let batch = BATCH.load(Relaxed);
    let at = Instant::now();
    let mut previous = None;
    for op in ops {
        let hosted = match op {
            Op::Upload { into, .. } | Op::Copy { into, .. } => into,
            Op::Shows { hosted, .. } => hosted,
        };
        let ptr = Arc::as_ptr(hosted);
        if previous == Some(ptr) || hosted.settled() {
            continue;
        }
        previous = Some(ptr);
        let job = Job {
            batch,
            at,
            target: Arc::downgrade(hosted),
        };
        if tx.try_send(job).is_err() {
            FULL.fetch_add(1, Relaxed);
            // Leave the rest of this burst to the ordinary submitter.
            break;
        }
        QUEUED.fetch_add(1, Relaxed);
    }
}

/// Called once during host creation, never under the mip queue lock.
pub(crate) fn prepare() {
    let value = kn_core::env_var("KN_MIP_AHEAD").ok();
    let wine = crate::host::on_wine();
    let vr = crate::vr::enabled();
    if enabled(value.as_deref(), wine, vr) {
        WORKER.get_or_init(start);
    } else {
        tracing::info!(wine, vr, "mip ahead: synchronous texture preparation");
    }
}

#[cfg(test)]
pub(crate) fn worker_started() -> bool {
    matches!(WORKER.get(), Some(Some(_)))
}

pub(crate) fn enqueue(ops: &[Op]) {
    if let Some(Some(tx)) = WORKER.get() {
        offer(tx, ops);
    }
}

pub(crate) fn report() {
    if !crate::perf_flags::pacing_trace() || !matches!(WORKER.get(), Some(Some(_))) {
        return;
    }
    tracing::info!(
        queued = QUEUED.swap(0, Relaxed),
        full_or_offline = FULL.swap(0, Relaxed),
        skipped = SKIPPED.swap(0, Relaxed),
        pressure = PRESSURE.swap(0, Relaxed),
        made = READY.swap(0, Relaxed),
        lost = LOST.swap(0, Relaxed),
        failed = FAILED.swap(0, Relaxed),
        "mip ahead window"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_desktop_defaults_on_and_explicit_opt_out_is_honored() {
        for value in [None, Some("auto"), Some("1"), Some(" ON "), Some("true")] {
            assert!(enabled(value, false, false));
            assert!(!enabled(value, true, false));
            assert!(!enabled(value, false, true));
        }
        for value in ["0", "off", " Off ", "false", "", "unknown"] {
            assert!(!enabled(Some(value), false, false));
        }
    }

    #[test]
    fn queue_is_bounded_deduplicated_and_does_not_hold_destinations() {
        let (tx, rx) = sync_channel(2);
        let a = Hosted::for_test();
        let b = Hosted::for_test();
        let c = Hosted::for_test();
        offer(
            &tx,
            &[
                Op::Shows {
                    handle: 1,
                    hosted: a.clone(),
                },
                Op::Shows {
                    handle: 2,
                    hosted: a.clone(),
                },
                Op::Shows {
                    handle: 3,
                    hosted: b.clone(),
                },
                Op::Shows {
                    handle: 4,
                    hosted: c.clone(),
                },
            ],
        );
        drop(a);
        assert!(rx.try_recv().unwrap().target.upgrade().is_none());
        assert!(Arc::ptr_eq(&b, &rx.try_recv().unwrap().target.upgrade().unwrap()));
        assert!(rx.try_recv().is_err());
        assert!(!c.settled());
        drop(rx);
        offer(
            &tx,
            &[Op::Shows {
                handle: 4,
                hosted: c.clone(),
            }],
        );
        assert!(!c.settled());
    }

    #[test]
    fn already_taken_and_timed_out_requests_never_allocate() {
        let h = Hosted::for_test();
        let expired = Job {
            batch: BATCH.load(Acquire),
            at: Instant::now() - MAX_AGE - Duration::from_millis(1),
            target: Arc::downgrade(&h),
        };
        let taken = Job {
            batch: BATCH.load(Acquire).wrapping_sub(1),
            at: Instant::now(),
            target: Arc::downgrade(&h),
        };
        for job in [expired, taken] {
            assert!(!job.current());
            make(job);
            assert!(!h.settled());
        }
    }

    #[test]
    fn a_tight_or_unknown_budget_leaves_the_drains_unchanged() {
        let card = |mib: u64| {
            Some(Figures {
                budget: 8 << 30,
                used: mib << 20,
                system: 8 << 30,
            })
        };
        let plenty = Some((4 << 30, 8 << 30));
        assert!(enough(card(5200u64), plenty));
        assert!(!enough(None, plenty));
        assert!(!enough(card(8000), plenty));
        assert!(!enough(card(4096), None));
        assert!(!enough(card(4096), Some((1 << 30, 8 << 30))));
        assert!(!enough(card(4096), Some((4 << 30, 2 << 30))));
    }

    #[test]
    fn late_publisher_never_replaces_failure_and_releases_its_resource() {
        let cell = OnceLock::new();
        cell.set(None).unwrap();
        let item = Arc::new(7);
        assert!(!publish(&cell, item.clone(), |_| panic!("already settled")));
        assert_eq!(cell.get(), Some(&None));
        assert_eq!(Arc::strong_count(&item), 1);
    }

    #[test]
    fn speculative_race_with_a_normal_drain_accounts_only_the_winner() {
        for _ in 0..128 {
            let cell = OnceLock::new();
            let barrier = std::sync::Barrier::new(2);
            let total = AtomicU64::new(0);
            let (won, actual) = std::thread::scope(|scope| {
                let worker = scope.spawn(|| {
                    barrier.wait();
                    publish(&cell, 1, |_| {
                        total.fetch_add(1, Relaxed);
                    })
                });
                barrier.wait();
                let actual = *cell.get_or_init(|| {
                    total.fetch_add(1, Relaxed);
                    Some(2)
                });
                (worker.join().unwrap(), actual)
            });
            assert_eq!(total.load(Relaxed), 1);
            assert_eq!(actual, Some(if won { 1 } else { 2 }));
        }
    }
}
