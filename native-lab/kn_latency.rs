//! Native device-specific latency controls. AMD's wait belongs immediately
//! before input, not on the queue or the independent thread pacing presents.
#[path = "kn_amd.rs"]
mod amd;
use super::{card, figures, reflex};
use amd::{Driver, Marker};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

pub(crate) const AMD: u32 = 0x1002;
pub(crate) const NVIDIA: u32 = 0x10de;
pub(crate) const INTEL: u32 = 0x8086;
pub(crate) const AMD_KEY: &str = "antilag2";
pub(crate) const INTEL_KEY: &str = "xell_status";
static PCI: AtomicU32 = AtomicU32::new(0);
static REQUEST: AtomicBool = AtomicBool::new(true);
static DEVICE: Mutex<Option<Arc<Driver>>> = Mutex::new(None);
const EMPTY: u8 = 0;
const READY: u8 = 1;
const ACTIVE: u8 = 2;
const FAILED: u8 = 3;
const STOPPED: u8 = 4;
static PHASE: AtomicU8 = AtomicU8::new(EMPTY);
static TICKS: AtomicU64 = AtomicU64::new(0);
static SUBMITS: AtomicU64 = AtomicU64::new(0);
static REAL: AtomicU64 = AtomicU64::new(0);
static INTERPOLATED: AtomicU64 = AtomicU64::new(0);
static LAST_US: AtomicU64 = AtomicU64::new(0);
static FAILURES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn vendor() -> u32 {
    PCI.load(Acquire)
}

fn key_for(id: u32) -> Option<&'static str> {
    match id {
        AMD => Some(AMD_KEY),
        NVIDIA => Some("reflex"),
        INTEL => Some(INTEL_KEY),
        _ => None,
    }
}
pub(crate) fn menu_key() -> Option<&'static str> {
    key_for(vendor())
}
pub(crate) fn request(on: bool) {
    REQUEST.store(on, Release);
}
pub(crate) fn requested() -> bool {
    REQUEST.load(Acquire)
}
pub(crate) fn available() -> bool {
    matches!(PHASE.load(Acquire), READY | ACTIVE)
}
pub(crate) fn active() -> bool {
    PHASE.load(Acquire) == ACTIVE
}
pub(crate) fn xell() -> bool {
    reflex::kn_xell()
}
fn may_wait(wanted: bool, intel_owner: bool) -> bool {
    wanted && !intel_owner
}

/// Called after D3D12 adapter selection, not based on the display or the
/// order Windows enumerates adapters in a hybrid laptop.
pub(super) fn attach() {
    let Some((id, _, _)) = figures::card_ids() else {
        return;
    };
    PCI.store(id, Release);
    if id != AMD || PHASE.load(Acquire) != EMPTY {
        return;
    }
    let Some(card) = card::get() else { return };
    match Driver::open(&card.device) {
        Ok(api) => {
            *DEVICE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(api));
            PHASE.store(READY, Release);
            tracing::info!(
                "KN_NATIVE_AL2 driver=ready requested={} active=false sdk=dx12-v2",
                requested()
            );
        }
        Err(why) => {
            PHASE.store(FAILED, Release);
            tracing::warn!("KN_NATIVE_AL2 driver=unavailable active=false reason={why}");
        }
    }
}

pub(super) fn preflight() {
    let name = menu_key().unwrap_or("unavailable");
    tracing::info!(
        "KN_NATIVE_LATENCY build=vendor-v1 vendor={:04x} control={name} al2_available={} al2_requested={} active=false title_started=false",
        vendor(),
        available(),
        vendor() == AMD && requested()
    );
}

// Never hold this lock across any driver call. In particular the input wait
// may need the next Present to make progress. Each callback takes a strong
// reference independent of shutdown on the exit thread.
fn device() -> Option<Arc<Driver>> {
    DEVICE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn failed(what: &str, hr: windows::core::HRESULT) {
    FAILURES.fetch_add(1, Relaxed);
    if PHASE
        .fetch_update(AcqRel, Acquire, |p| {
            matches!(p, READY | ACTIVE).then_some(FAILED)
        })
        .is_ok()
    {
        tracing::warn!("KN_NATIVE_AL2 active=false failed={what} hr={hr:?} fallback=normal");
    }
}

fn report(event: &str) {
    tracing::info!(
        "KN_NATIVE_AL2_SAMPLE event={event} requested={} active={} input_ticks={} render_end={} real={} generated={} update_us={} errors={}",
        requested(),
        active(),
        TICKS.load(Relaxed),
        SUBMITS.load(Relaxed),
        REAL.load(Relaxed),
        INTERPOLATED.load(Relaxed),
        LAST_US.load(Relaxed),
        FAILURES.load(Relaxed)
    );
}

/// Called once on the simulation thread via the existing engine tick.
/// A failure disables further waits; the very next tick tells the driver off.
pub(super) fn before_input() {
    if vendor() != AMD {
        return;
    }
    let phase = PHASE.load(Acquire);
    let run = matches!(phase, READY | ACTIVE) && may_wait(requested(), xell());
    if !run && !matches!(phase, ACTIVE | FAILED) {
        return;
    }
    let Some(driver) = device() else { return };
    if !run {
        if phase == FAILED {
            // Retire once, even when switching the failed provider off is
            // itself refused. The Arc also protects in-flight presents.
            let _ = DEVICE.lock().unwrap_or_else(PoisonError::into_inner).take();
            return;
        }
        if PHASE
            .compare_exchange(ACTIVE, READY, AcqRel, Acquire)
            .is_ok()
        {
            if let Err(hr) = driver.update(false) {
                failed("disable", hr);
            } else {
                report("disabled");
            }
        }
        return;
    }
    let start = Instant::now();
    if let Err(hr) = driver.update(true) {
        failed("input", hr);
        return;
    }
    LAST_US.store(start.elapsed().as_micros() as u64, Relaxed);
    let ticks = TICKS.fetch_add(1, Relaxed) + 1;
    if PHASE
        .compare_exchange(READY, ACTIVE, AcqRel, Acquire)
        .is_ok()
    {
        report("enabled");
    } else if ticks == 16 || ticks.is_multiple_of(240) {
        report("sample");
    }
}

// NO_SWAP_CHAIN: our presenter, not an AMD swap-chain proxy, is responsible
// for marking *actual* intermediate vs real DXGI calls. Never count frames
// just because generation was requested. No frame-type packets in direct mode.
fn signal(marker: Marker, counter: &AtomicU64, what: &str) {
    if !active() || xell() {
        return;
    }
    let Some(driver) = device() else { return };
    if let Err(hr) = driver.mark(marker) {
        failed(what, hr);
        return;
    }
    counter.fetch_add(1, Relaxed);
}

pub(super) fn submitted() {
    signal(Marker::Submitted, &SUBMITS, "render_end");
}
pub(super) fn presenting(generated: bool) {
    signal(
        Marker::Present { generated },
        if generated { &INTERPOLATED } else { &REAL },
        "present",
    );
}

pub(crate) fn shutdown() {
    if vendor() != AMD {
        return;
    }
    let phase = PHASE.swap(STOPPED, AcqRel);
    if phase == STOPPED {
        return;
    }
    let retiring = DEVICE.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(retiring);
    if TICKS.load(Relaxed) > 0 {
        report("closed");
    }
}

#[cfg(test)]
pub(crate) fn preview(id: u32, supported: bool) {
    assert!(DEVICE.lock().unwrap().is_none());
    PCI.store(id, Release);
    PHASE.store(if supported && id == AMD { READY } else { EMPTY }, Release);
}

#[cfg(test)]
pub(super) fn totals() -> [u64; 5] {
    [&TICKS, &SUBMITS, &REAL, &INTERPOLATED, &FAILURES].map(|a| a.load(Acquire))
}

#[cfg(test)]
#[test]
fn kn_lab_low_latency_belongs_to_the_rendering_adapter() {
    assert_eq!(key_for(AMD), Some("antilag2"));
    assert_eq!(key_for(NVIDIA), Some("reflex"));
    assert_eq!(key_for(INTEL), Some("xell_status"));
    assert_eq!(key_for(0), None);
    assert_eq!(key_for(0x1414), None);
    assert!(may_wait(true, false));
    assert!(!may_wait(true, true));
    assert!(!may_wait(false, false));
}
