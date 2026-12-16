//! One wheel notch is a short push on the document's vertical stick.
//! Time rather than poll count keeps it visible even on slower machines.

const NOTCH: i32 = 120;
const PUSH_US: u64 = 80_000;
const CAP_US: u64 = 200_000;
const PARTIAL_US: u64 = 150_000;

#[derive(Default)]
pub(super) struct Scroll {
    part: i32,
    direction: i32,
    last_turn: u64,
    until: u64,
}

impl Scroll {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn step(&mut self, now: u64, raw: i32) -> Option<f32> {
        if now < self.last_turn {
            self.reset();
        }
        if raw != 0 {
            let direction = raw.signum();
            if direction != self.direction {
                // Reverse at once: even a partial opposite input stops inertia.
                self.reset();
            } else if now.saturating_sub(self.last_turn) > PARTIAL_US {
                self.part = 0;
            }
            self.direction = direction;
            self.last_turn = now;
            let total = self.part.saturating_add(raw);
            self.part = total % NOTCH;
            let n = (total / NOTCH).unsigned_abs();
            if n != 0 {
                self.until = self
                    .until
                    .max(now)
                    .saturating_add(u64::from(n) * PUSH_US)
                    .min(now.saturating_add(CAP_US));
            }
        }
        (now < self.until).then_some(self.direction as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_notches_are_timed_and_not_sticky() {
        let mut s = Scroll::default();
        for direction in [1, -1] {
            assert_eq!(s.step(0, direction * NOTCH), Some(direction as f32));
            assert_eq!(s.step(PUSH_US - 1, 0), Some(direction as f32));
            assert_eq!(s.step(PUSH_US, 0), None);
            assert_eq!(s.step(200_000, 0), None);
        }
    }

    #[test]
    fn precise_wheels_accumulate_and_expire_idle_remainders() {
        let mut s = Scroll::default();
        for n in 0..7 {
            assert_eq!(s.step(n * 8_000, 15), None);
        }
        assert_eq!(s.step(56_000, 15), Some(1.0));
        assert_eq!(s.step(57_000, -1), None);
        assert_eq!(s.step(60_000, -119), Some(-1.0));
        s.reset();
        assert_eq!(s.step(0, 100), None);
        assert_eq!(s.step(PARTIAL_US + 1, 20), None);
    }

    #[test]
    fn reversal_cancels_a_burst_and_huge_spins_are_bounded() {
        let mut s = Scroll::default();
        assert_eq!(s.step(0, i32::MIN), Some(-1.0));
        assert_eq!(s.step(4_000, NOTCH), Some(1.0));
        assert_eq!(s.step(4_000 + PUSH_US, 0), None);
        assert_eq!(s.step(100_000, i32::MAX), Some(1.0));
        assert_eq!(s.step(100_000 + CAP_US, 0), None);
        assert_eq!(s.step(500_000, -240), Some(-1.0));
        assert_eq!(s.step(500_000 + 2 * PUSH_US - 1, 0), Some(-1.0));
        assert_eq!(s.step(500_000 + 2 * PUSH_US, 0), None);
    }
}
