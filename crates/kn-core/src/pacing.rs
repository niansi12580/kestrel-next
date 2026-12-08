//! The frame rate asked for (`KN_FRAME_RATE`): one parser for the title's
//! cap, our frame clock and the display modes offered to the title.
//!
//! `KN_FRAME_RATE` fixes the title's `video.frameRateLimit` (the u32 at
//! +0x660 that `frame_settings_apply_display_q` turns into a frame time and
//! the game timer's least step). The environment accepts any rate from 1 to
//! 1000; here `0`, `uncap` and `unlimited` are accepted too, for no cap.
//! The title reads a cap of 0 as 1000 frames a second — its own "no limit",
//! where `frame_us` becomes 1 ms and its limiter waits at most 1 ms — while
//! `uncap` in our clock is a zero interval, every frame wait ending at once.
//!
//! The same value decides which display modes `kn_gpu::dxgi` reports and
//! the interval `kn_gpu::frame` ticks at, so the title is never told 60 Hz
//! while our clock runs at 1 ms. Unset, a malformed value, or a value outside
//! 0..=1000 changes nothing: the title's own setting and interval, as before.
//!
//! Why not pass a huge number instead of 0? The title's own arithmetic treats
//! 0 and 1000 and up alike (1000 frames a second), but only 0 is unambiguously
//! "no limit" in its settings UI; 0 is what the loader's note calls the
//! title's own "no limit" (`darner_loader::frame_rate` in the Blackwall work).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const CONFIGURED_NONE: u32 = u32::MAX;
const CONFIGURED_UNCUT: u32 = 0;

/// Rate configured via `settings.ini` or the live `F10` menu when
/// `KN_FRAME_RATE` is not set in the environment.
static CONFIGURED_RATE: AtomicU32 = AtomicU32::new(CONFIGURED_NONE);

/// A rate asked for through `KN_FRAME_RATE` or the `frame_rate` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rate {
    /// So many frames a second, 1..=1000.
    Fps(u32),
    /// As fast as frames are made: no wait of ours, and the title's own
    /// "no limit" (0) in place of its cap.
    Uncut,
}

impl Rate {
    /// The interval our frame clock ticks at: zero for no wait at all.
    pub fn interval(self) -> Duration {
        match self {
            Rate::Fps(fps) => Duration::from_nanos(1_000_000_000 / u64::from(fps)),
            Rate::Uncut => Duration::ZERO,
        }
    }

    /// The interval in microseconds, the unit `SetFrameIntervalX` takes.
    pub fn interval_us(self) -> u32 {
        match self {
            Rate::Fps(fps) => (1_000_000 / u64::from(fps)) as u32,
            Rate::Uncut => 0,
        }
    }

    /// The value written into the title's frame-rate setting: 0 is its own
    /// "no limit"; 1000 and up are read as the same 1 ms frame time.
    pub fn title(self) -> u32 {
        match self {
            Rate::Fps(fps) => fps,
            Rate::Uncut => 0,
        }
    }
}

/// `60` → 60 a second; `0`, `uncap`, `unlimited` → no cap; anything else,
/// including an empty string, `-1`, `fast` and more than 1000, → `None`.
pub fn parse_rate(spec: &str) -> Option<Rate> {
    let spec = spec.trim();
    if spec.eq_ignore_ascii_case("uncap") || spec.eq_ignore_ascii_case("unlimited") {
        return Some(Rate::Uncut);
    }
    let fps = spec.parse::<u32>().ok()?;
    match fps {
        0 => Some(Rate::Uncut),
        1..=1000 => Some(Rate::Fps(fps)),
        _ => None,
    }
}

/// Records the rate chosen in `settings.ini` or the live `F10` menu (`None`
/// when left at `default`). `KN_FRAME_RATE` in the environment still wins.
pub fn set_configured_rate(rate: Option<Rate>) {
    let raw = match rate {
        None => CONFIGURED_NONE,
        Some(Rate::Uncut) => CONFIGURED_UNCUT,
        Some(Rate::Fps(fps)) => fps,
    };
    CONFIGURED_RATE.store(raw, Ordering::Relaxed);
}

/// The rate chosen in `settings.ini` or the live `F10` menu, if any.
pub fn configured_rate() -> Option<Rate> {
    match CONFIGURED_RATE.load(Ordering::Relaxed) {
        CONFIGURED_NONE => None,
        CONFIGURED_UNCUT => Some(Rate::Uncut),
        fps @ 1..=1000 => Some(Rate::Fps(fps)),
        _ => None,
    }
}

/// `KN_FRAME_RATE` from the environment, if it is set and well formed, else
/// the rate chosen in `settings.ini` or `F10` ([`configured_rate`]).
/// The settings layer warns about a value it cannot use; this is silent so an
/// invalid value is reported once, where the variable is read.
pub fn asked_rate() -> Option<Rate> {
    crate::env_var("KN_FRAME_RATE")
        .ok()
        .and_then(|spec| parse_rate(&spec))
        .or_else(configured_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_parse_and_literal_uncap_is_not_a_number() {
        assert_eq!(parse_rate("30"), Some(Rate::Fps(30)));
        assert_eq!(parse_rate(" 60 "), Some(Rate::Fps(60)));
        assert_eq!(parse_rate("120"), Some(Rate::Fps(120)));
        assert_eq!(parse_rate("240"), Some(Rate::Fps(240)));
        assert_eq!(parse_rate("1000"), Some(Rate::Fps(1000)));
        assert_eq!(parse_rate("0"), Some(Rate::Uncut));
        assert_eq!(parse_rate("uncap"), Some(Rate::Uncut));
        assert_eq!(parse_rate("UNLIMITED"), Some(Rate::Uncut));
        for bad in ["", "-1", "1001", "fast", "16.667", "0.0"] {
            assert_eq!(parse_rate(bad), None, "{bad:?} was accepted");
        }
    }

    #[test]
    fn intervals_and_title_values_follow_the_rate() {
        assert_eq!(Rate::Fps(60).interval(), Duration::from_nanos(16_666_666));
        assert_eq!(Rate::Fps(120).interval(), Duration::from_nanos(8_333_333));
        assert_eq!(Rate::Fps(240).interval(), Duration::from_nanos(4_166_666));
        assert_eq!(Rate::Fps(1000).interval(), Duration::from_millis(1));
        assert_eq!(Rate::Uncut.interval(), Duration::ZERO);
        assert_eq!(Rate::Fps(60).interval_us(), 16_666);
        assert_eq!(Rate::Fps(120).interval_us(), 8_333);
        assert_eq!(Rate::Uncut.interval_us(), 0);
        // The title's own "no limit" is 0, not 1000.
        assert_eq!(Rate::Fps(30).title(), 30);
        assert_eq!(Rate::Fps(240).title(), 240);
        assert_eq!(Rate::Uncut.title(), 0);
    }

    #[test]
    fn configured_rate_round_trips_and_clears() {
        set_configured_rate(Some(Rate::Uncut));
        assert_eq!(configured_rate(), Some(Rate::Uncut));
        set_configured_rate(Some(Rate::Fps(120)));
        assert_eq!(configured_rate(), Some(Rate::Fps(120)));
        set_configured_rate(None);
        assert_eq!(configured_rate(), None);
    }
}
