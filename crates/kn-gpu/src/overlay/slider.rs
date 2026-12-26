//! Discrete, in-row controls. The span hit map uses the exact rasterised
//! track bounds. A slider owns no state and never interprets translated text.
use super::{ACCENT_LEFT, Canvas, Look, MARK, lerp_rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// Ordered grades: "low" fills one division rather than looking off.
    Grades,
    /// Includes the two endpoints (e.g. off/on, -1/0/1).
    Range,
    /// Exclusive categories, not a measure of how good a preset is.
    Tabs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slider {
    /// Identity of the row at presentation time, independent of scroll position.
    pub id: u16,
    pub scale: Scale,
    pub steps: u8,
    /// None for an unranked title value or custom preset. Not step zero.
    pub at: Option<u8>,
    pub editing: bool,
    pub locked: bool,
}

impl Slider {
    pub const COLUMNS: u16 = 17;

    /// Map local horizontal travel to a real stop. Never wrap on drag.
    pub fn stop(self, fraction: f32) -> Option<usize> {
        if self.locked || self.steps == 0 || !fraction.is_finite() {
            return None;
        }
        let u = fraction.clamp(0., 1.);
        let n = usize::from(self.steps) - 1;
        Some(
            match self.scale {
                Scale::Range => (u * n as f32).round() as usize,
                Scale::Grades | Scale::Tabs => (u * self.steps as f32) as usize,
            }
            .min(n),
        )
    }
}

impl Canvas {
    pub(super) fn slider(&mut self, look: Look, bar: Slider, bounds: [u32; 4], selected: bool) {
        let [left, y0, right, y1] = bounds;
        let w = right.saturating_sub(left);
        if w < 4 || y1 <= y0 || bar.steps == 0 {
            return;
        }
        let px = |v| look.px(v).max(1);
        let cy = (y0 + y1) / 2;
        let focus = selected || bar.editing;
        let dim = if focus { [45, 85, 106] } else { [38, 59, 79] };
        let (low, high) = if bar.locked {
            ([109, 113, 145], [176, 178, 210])
        } else if focus {
            ([16, 181, 219], ACCENT_LEFT)
        } else {
            ([13, 143, 187], [46, 206, 232])
        };
        let radius = (px(3) as f32).min(4. * look.scale);
        let height = px(if focus { 9 } else { 8 });
        let top = cy.saturating_sub(height / 2);
        let bottom = top + height;
        let current = bar.at.filter(|&n| n < bar.steps);
        let stops = bar.steps as u32;
        let x = |i: u32, count: u32| left + (i * w + count / 2) / count.max(1);
        if bar.scale != Scale::Range || current.is_none() {
            // Empty segments signal custom / unknown; do not invent a grade.
            let gap = px(3);
            for i in 0..stops {
                let a = x(i, stops) + if i == 0 { 0 } else { gap / 2 };
                let b = x(i + 1, stops).saturating_sub(if i + 1 == stops { 0 } else { gap - gap / 2 });
                let on = current.is_some_and(|k| match bar.scale {
                    Scale::Tabs => i == k as u32,
                    _ => i <= k as u32,
                });
                let ink = if on {
                    lerp_rgb(low, high, (i + 1) as f32 / stops as f32)
                } else {
                    dim
                };
                self.round_rect(a, top, b, bottom, radius, ink, None);
                if focus && current == Some(i as u8) && !bar.locked {
                    let center = a + b.saturating_sub(a) / 2;
                    let r = px(2);
                    self.round_rect(
                        center.saturating_sub(r),
                        cy.saturating_sub(r),
                        center + r,
                        cy + r,
                        r as f32,
                        MARK,
                        None,
                    );
                }
            }
            return;
        }

        let n = stops.saturating_sub(1);
        let k = current.unwrap_or(0) as u32;
        let handle = px(if focus { 7 } else { 5 }).min(w / 2);
        let pos = x(k, n).clamp(left + handle, right - handle);
        self.round_rect(left, top, right, bottom, radius, dim, None);
        if k > 0 {
            self.round_rect(left, top, pos, bottom, radius, low, None);
            let inner = left + px(3);
            if pos > inner {
                self.fill_horiz_gradient(inner, top, pos, bottom, low, high);
            }
        }
        // Stop ticks are cut into the track, not through the handle.
        for i in 1..n {
            let t = x(i, n);
            let tick = if i < k { [20, 108, 140] } else { [84, 113, 136] };
            self.fill(t, top, t + px(1), bottom, tick);
        }
        let ink = if bar.locked {
            high
        } else if focus {
            MARK
        } else if k == 0 {
            [148, 175, 197]
        } else {
            [127, 232, 251]
        };
        self.round_rect(
            pos - handle,
            cy.saturating_sub(handle),
            pos + handle,
            cy + handle,
            handle as f32,
            ink,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_hits_every_stop_and_clamps_without_wrapping() {
        for scale in [Scale::Grades, Scale::Range, Scale::Tabs] {
            for steps in 1..=32 {
                let b = Slider {
                    id: 0,
                    scale,
                    steps: steps as u8,
                    at: None,
                    editing: false,
                    locked: false,
                };
                assert_eq!(b.stop(-1.), Some(0));
                assert_eq!(b.stop(1.3), Some(steps - 1));
                for i in 0..steps {
                    let x = match scale {
                        Scale::Range => i as f32 / (steps - 1).max(1) as f32,
                        _ => (i as f32 + 0.5) / steps as f32,
                    };
                    assert_eq!(b.stop(x), Some(i));
                }
                assert_eq!(b.stop(f32::NAN), None);
                assert_eq!(Slider { locked: true, ..b }.stop(0.5), None);
                assert_eq!(Slider { steps: 0, ..b }.stop(0.5), None);
            }
        }
    }
}
