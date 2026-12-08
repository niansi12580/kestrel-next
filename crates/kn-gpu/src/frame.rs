//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
//!
//! `KN_FRAME_RATE` (`kn_core::pacing`, the one parser the settings and
//! the display modes read too) puts our interval in place of the title's:
//! `0`/`uncap`/`unlimited` is a zero interval, so every wait ends at once and
//! the run is limited by the frame's work, not by a 60 Hz tick; a number is
//! that rate. Unset, the title's own interval paces as before.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
static LAST_TITLE_LENGTH: AtomicU32 = AtomicU32::new(0);
/// When the last frame began, for even pacing ([`even_pacing`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `KN_EVEN_PACING=1`: frames begin at least one interval apart, never
/// sooner to catch up (see [`wait`]). Off unless set. (Zelbrad/VIda-LARP 6426a77.)
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = kn_core::env_var("KN_EVEN_PACING").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("frame pacing: even (a frame begins at least one interval after the last, never sooner to catch up)");
        }
        on
    })
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// `KN_FRAME_RATE` from the environment, read once so the hot wait loop never
/// queries the OS environment block.
fn env_asked() -> Option<kn_core::pacing::Rate> {
    static ASKED: std::sync::OnceLock<Option<kn_core::pacing::Rate>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let rate = kn_core::env_var("KN_FRAME_RATE")
            .ok()
            .and_then(|spec| kn_core::pacing::parse_rate(&spec))?;
        let interval = rate.interval();
        tracing::info!(
            ?interval,
            asked = ?rate,
            "frame interval of ours in place of the title's (KN_FRAME_RATE)"
        );
        Some(rate)
    })
}

/// `KN_FRAME_RATE` (or the configured `frame_rate` setting): the interval
/// asked for in place of the title's (zero: no wait at all). `kn_core::pacing`
/// is the parser the title's setting and the display modes use, so all three
/// take the same number.
fn asked() -> Option<Duration> {
    env_asked()
        .or_else(kn_core::pacing::configured_rate)
        .map(|rate| rate.interval())
}

/// The interval a `SetFrameIntervalX` takes: the one asked for through
/// `KN_FRAME_RATE` (or `frame_rate`) when set, else the title's (`length` 0 is
/// its 60 Hz default).
fn interval_for(length: u32, asked: Option<Duration>) -> Duration {
    asked.unwrap_or(match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    })
}

/// Updates the active clock interval after a live `F10` `frame_rate` change.
pub fn apply_asked_rate() {
    let mut guard = clock();
    let Some(c) = guard.as_mut() else {
        return;
    };
    let interval = interval_for(LAST_TITLE_LENGTH.load(Ordering::Relaxed), asked());
    if c.interval == interval {
        return;
    }
    let first = LAST
        .iter()
        .map(|t| t.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    *c = Clock {
        start: Instant::now(),
        interval,
        first,
    };
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    LAST_TITLE_LENGTH.store(length, Ordering::Relaxed);
    let asked_by_title = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    let interval = interval_for(length, asked());
    tracing::info!(?interval, title = ?asked_by_title, "frame interval");
    // A new interval starts from now, after the last tick handed out.
    let first = LAST
        .iter()
        .map(|t| t.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    *clock() = Some(Clock {
        start: Instant::now(),
        interval,
        first,
    });
    S_OK
}

/// The clock's interval now (a sixtieth before the title set one, unless
/// overridden by `KN_FRAME_RATE`).
fn clock_interval() -> Duration {
    clock()
        .as_ref()
        .map_or_else(|| asked().unwrap_or(SIXTIETH), |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: asked().unwrap_or(SIXTIETH),
        first: 0,
    });
    if c.interval.is_zero() {
        // No wait: every wait ends at once, on a tick of its own.
        let tick = last(kind).load(Ordering::Relaxed) + 1;
        return (tick, Duration::ZERO);
    }
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    kn_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait) = next_tick(kind);
    let interval = clock_interval();
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < interval {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    let even = origin && even_pacing() && !interval.is_zero() && limit >= interval;
    if even {
        // Even pacing (`KN_EVEN_PACING=1`): a frame begins one interval after the last one
        // began, or at once if it is late, but never sooner. On the grid a late frame is
        // followed by one begun at once to catch up (presents 14 ms apart after 45 ms ones at a
        // 33 ms cap), which frame generation shows as a judder.
        let begun = *LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        wait = begun.map_or(Duration::ZERO, |b| (b + interval).saturating_duration_since(now));
    } else if limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        if !limit.is_zero() {
            std::thread::sleep(limit);
        }
        TIMEOUT
    } else {
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if even {
            // The begin kept on the even schedule when on time (the sleep's few hundred
            // microseconds over do not add up), moved to now when late.
            let now = Instant::now();
            let mut begun = LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner());
            let target = begun.map_or(now, |b| b + interval);
            *begun = Some(if now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now });
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        kn_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::stall::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use kn_core::pacing::Rate;

    #[test]
    fn the_switch_sets_the_interval_and_zero_is_no_wait() {
        // Unset: the title's, with its 0 meaning a sixtieth.
        assert_eq!(interval_for(0, None), SIXTIETH);
        assert_eq!(interval_for(16_667, None), Duration::from_micros(16_667));
        // A rate: ours in place of the title's, whatever it asked for.
        assert_eq!(
            interval_for(0, Some(Rate::Fps(60).interval())),
            Duration::from_nanos(16_666_666)
        );
        assert_eq!(
            interval_for(33_333, Some(Rate::Fps(120).interval())),
            Duration::from_nanos(8_333_333)
        );
        // No cap: no wait, even when the title asks for 33,333 us.
        assert_eq!(interval_for(0, Some(Rate::Uncut.interval())), Duration::ZERO);
        assert_eq!(interval_for(33_333, Some(Rate::Uncut.interval())), Duration::ZERO);
    }

    #[test]
    fn a_zero_interval_never_waits() {
        *clock() = Some(Clock {
            start: Instant::now(),
            interval: Duration::ZERO,
            first: 0,
        });
        let (tick, wait) = next_tick(0);
        assert_eq!(wait, Duration::ZERO, "a zero interval slept");
        assert!(tick >= 1);
        *clock() = None;
    }
}
