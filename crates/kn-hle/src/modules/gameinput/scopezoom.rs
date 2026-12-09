//! The mouse wheel's notches as D-pad up / down presses while a rifle's scope
//! is up (`scroll_scope_zoom` in `controls.ini`).
//!
//! Each notch of [`NOTCH`] units is one press, held for [`HOLD_US`] so the
//! title's input poll sees it, with [`GAP_US`] between notches the same way so
//! two notches do not run together into one long hold. Partial detents from a
//! smooth wheel add up until they make a notch, and die away after
//! [`SETTLE_US`] idle so a stray fraction does not add to the next turn. A
//! turn the other way drops what was queued for the first.

/// One wheel detent (`WHEEL_DELTA`).
pub(super) const NOTCH: i32 = 120;
pub(super) const HOLD_US: u64 = 80_000;
pub(super) const GAP_US: u64 = 50_000;
pub(super) const SETTLE_US: u64 = 150_000;
/// Queued notches at most: scopes have a handful of stops.
pub(super) const MOST: i32 = 8;

#[derive(Debug, Default)]
pub(super) struct ScopeZoom {
    /// Wheel units below [`NOTCH`] waiting for the rest of a detent.
    part: i32,
    last_turn: u64,
    /// Notches still to send, positive up (zoom in), negative down (zoom out).
    queued: i32,
    /// What is held now (`1` up, `-1` down, `0` between presses), and until when.
    held: i8,
    until: u64,
}

impl ScopeZoom {
    pub(super) const fn new() -> Self {
        Self { part: 0, last_turn: 0, queued: 0, held: 0, until: 0 }
    }

    pub(super) fn reset(&mut self) {
        *self = Self::new();
    }

    /// Feeds `wheel` units received since the last poll and gives `(dpad_up, dpad_down)`
    /// for `now` (microseconds, monotonic).
    pub(super) fn poll(&mut self, wheel: i32, now: u64) -> (bool, bool) {
        if wheel != 0 {
            if self.part != 0 && now.saturating_sub(self.last_turn) > SETTLE_US {
                self.part = 0;
            }
            self.last_turn = now;
            if (self.part > 0 && wheel < 0) || (self.part < 0 && wheel > 0) {
                self.part = 0;
            }
            let total = self.part.saturating_add(wheel);
            let notches = total / NOTCH;
            self.part = total % NOTCH;
            if notches != 0 {
                if (self.queued > 0 && notches < 0) || (self.queued < 0 && notches > 0) {
                    self.queued = 0;
                }
                if (self.held > 0 && notches < 0) || (self.held < 0 && notches > 0) {
                    self.held = 0;
                    self.until = 0;
                }
                self.queued = self.queued.saturating_add(notches).clamp(-MOST, MOST);
            }
        } else if self.part != 0 && now.saturating_sub(self.last_turn) > SETTLE_US {
            self.part = 0;
        }

        if self.held != 0 && now >= self.until {
            self.held = 0;
            self.until = if self.queued != 0 { now + GAP_US } else { 0 };
        }
        if self.held == 0 && self.queued != 0 && now >= self.until {
            self.held = if self.queued > 0 { 1 } else { -1 };
            self.queued -= i32::from(self.held);
            self.until = now + HOLD_US;
        }
        (self.held > 0, self.held < 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_notch_up_holds_up_and_down_holds_down() {
        let mut z = ScopeZoom::new();
        assert_eq!(z.poll(NOTCH, 1_000), (true, false));
        assert_eq!(z.poll(0, 1_000 + HOLD_US - 1), (true, false));
        assert_eq!(z.poll(0, 1_000 + HOLD_US), (false, false));

        assert_eq!(z.poll(-NOTCH, 200_000), (false, true));
        assert_eq!(z.poll(0, 200_000 + HOLD_US), (false, false));
    }

    #[test]
    fn two_notches_leave_a_gap_between_their_presses() {
        let mut z = ScopeZoom::new();
        let t = 1_000;
        assert_eq!(z.poll(2 * NOTCH, t), (true, false));
        assert_eq!(z.poll(0, t + HOLD_US), (false, false));
        assert_eq!(z.poll(0, t + HOLD_US + GAP_US - 1), (false, false));
        assert_eq!(z.poll(0, t + HOLD_US + GAP_US), (true, false));
        assert_eq!(z.poll(0, t + 2 * HOLD_US + GAP_US), (false, false));
    }

    #[test]
    fn partial_detents_add_up_to_a_notch_and_expire_when_idle() {
        let mut z = ScopeZoom::new();
        assert_eq!(z.poll(50, 1_000), (false, false));
        assert_eq!(z.poll(50, 20_000), (false, false));
        assert_eq!(z.poll(20, 40_000), (true, false));
        assert_eq!(z.poll(0, 40_000 + HOLD_US), (false, false));

        assert_eq!(z.poll(90, 300_000), (false, false));
        assert_eq!(z.poll(90, 300_000 + SETTLE_US + 1), (false, false));
    }

    #[test]
    fn turning_the_other_way_cancels_queued_steps_and_presses_at_once() {
        let mut z = ScopeZoom::new();
        assert_eq!(z.poll(3 * NOTCH, 1_000), (true, false));
        assert_eq!(z.poll(-NOTCH, 10_000), (false, true));
        assert_eq!(z.poll(0, 10_000 + HOLD_US), (false, false));
        assert_eq!(z.poll(0, 10_000 + HOLD_US + GAP_US), (false, false));
    }

    #[test]
    fn a_fast_spin_caps_the_queue() {
        let mut z = ScopeZoom::new();
        let mut ups = 0;
        let mut t = 1_000;
        if z.poll(50 * NOTCH, t).0 {
            ups += 1;
        }
        for _ in 0..30 {
            t += HOLD_US;
            assert_eq!(z.poll(0, t), (false, false));
            t += GAP_US;
            if z.poll(0, t).0 {
                ups += 1;
            }
        }
        assert_eq!(ups, MOST);
    }

    #[test]
    fn reset_clears_a_held_press_and_any_remainder() {
        let mut z = ScopeZoom::new();
        assert_eq!(z.poll(2 * NOTCH + 60, 1_000), (true, false));
        z.reset();
        assert_eq!(z.poll(60, 2_000), (false, false));
    }
}
