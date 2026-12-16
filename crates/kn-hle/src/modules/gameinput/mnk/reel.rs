//! The wheel can only own one action. Contextual routes never also emit a
//! game D-pad step. A live reel wins, then reading, then manual reel assist.

mod actions;
mod reading;

use actions::Target;
use kn_game::prompts::WheelHint;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

use super::{PadState, VehicleSeat, lock};

/// Fold a WM_MOUSEWHEEL packet into both consumers without an event queue.
pub(super) fn wheel_packet(previous: u64, delta: i16) -> u64 {
    let step = i32::from(delta);
    let net = (previous as i32).saturating_add(step);
    let run = (previous >> 32) as i32;
    let next = if run.signum() == -step.signum() {
        step
    } else {
        run.saturating_add(step)
    };
    (u64::from(next as u32) << 32) | u64::from(net as u32)
}

static TABLES: OnceLock<(u64, u64)> = OnceLock::new();
static ENABLED: LazyLock<bool> = LazyLock::new(|| !super::var_is("KN_FISHING_WHEEL", "0"));
static TEXT_ENABLED: LazyLock<bool> = LazyLock::new(|| !super::var_is("KN_READING_WHEEL", "0"));
static STATE: LazyLock<Mutex<Reel>> = LazyLock::new(|| Mutex::new(Reel::default()));
static MOVING: AtomicBool = AtomicBool::new(false);

pub(super) fn configure(base: usize, (values, sources): (usize, usize)) {
    if (!*ENABLED && !*TEXT_ENABLED) || !super::mousehook::active() || crate::vr::enabled() {
        return;
    }
    if let (Some(v), Some(s)) = (base.checked_add(values), base.checked_add(sources)) {
        let _ = TABLES.set((v as u64, s as u64));
        if *ENABLED {
            tracing::info!(
                "fishing wheel: automatic reel detection ready; scroll down, Alt for manual assist"
            );
        }
        if *TEXT_ENABLED {
            tracing::info!("reading wheel: automatic text scroll ready; hold F5 for manual assist");
        }
    }
}

// One physical notch (120 units) contributes 1/4 turn over 150 ms. Overlap
// adds speed, not a backlog. Even at 20 FPS a frame advances < 1/4 turn.
const WINDOW_US: u64 = 150_000;
const UNITS_PER_TURN: f64 = 480.0;
const MAX_TURNS_PER_SECOND: f64 = 3.5;

#[derive(Default)]
struct Wind {
    pulses: VecDeque<(u64, u32)>,
    units: u32,
    last: u64,
    turns: f64,
}

impl Wind {
    fn reset(&mut self) {
        self.pulses.clear();
        self.units = 0;
        self.turns = 0.0;
    }

    fn rate(&self) -> f64 {
        (f64::from(self.units) / UNITS_PER_TURN * 1e6 / WINDOW_US as f64).min(MAX_TURNS_PER_SECOND)
    }

    fn step(&mut self, now: u64, raw: i32) -> Option<(f32, f32)> {
        if raw > 0 || now < self.last || now.saturating_sub(self.last) > WINDOW_US {
            self.reset();
        }
        // Integrate by wall time, splitting at packet expirations. No per-poll
        // increment: 125 Hz, 1 kHz and coalesced wheel packets feel alike.
        while let Some(&(end, amount)) = self.pulses.front() {
            let to = end.min(now);
            self.turns += (to - self.last) as f64 * self.rate() * 1e-6;
            self.last = to;
            if end > now {
                break;
            }
            self.units -= amount;
            self.pulses.pop_front();
        }
        self.last = now;
        self.turns = self.turns.fract();
        if raw < 0 {
            // Bound memory and arithmetic even with a free-spinning wheel.
            let amount = raw.unsigned_abs().min(480);
            let end = now.saturating_add(WINDOW_US);
            if let Some((prev, units)) = self.pulses.back_mut()
                && end.saturating_sub(*prev) < 1_000
            {
                let old = *units;
                *units = (*units + amount).min(480);
                self.units += *units - old;
            } else {
                self.pulses.push_back((end, amount));
                self.units += amount;
            }
        }
        if self.units == 0 {
            return None;
        }
        // Stick Y is positive up. Top -> right -> down -> left is clockwise.
        let (x, y) = (self.turns * std::f64::consts::TAU).sin_cos();
        Some((x as f32, y as f32))
    }
}

#[derive(Default)]
struct Reel {
    wind: Wind,
    text: reading::Scroll,
    reading: bool,
    detector: actions::Detector,
    automatic: bool,
    manual: bool,
    last_report: Option<u64>,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Output {
    consume: bool,
    stick: Option<(f32, f32)>,
    vertical: Option<f32>,
}

impl Output {
    pub(super) fn apply(&self, mut pad: PadState) -> PadState {
        // Keep both axes together, even at a cardinal point (one is zero).
        if let Some(stick) = self.stick {
            (pad.right_x, pad.right_y) = stick;
        } else if let Some(y) = self.vertical {
            pad.right_y = y;
        }
        pad
    }

    pub(super) fn remaining_wheel(&self, configured: i32) -> i32 {
        if self.consume { 0 } else { configured }
    }
}

impl Reel {
    fn advance(&mut self, now: u64, raw: i32, auto: bool, alt: bool, direct: bool) -> Output {
        // Alt is already the manual right-stick modifier. It never arms a
        // sticky mode or claims an unrelated scroll-up on its own.
        self.manual = !auto && alt && (self.manual || raw < 0);
        let consume = auto || self.manual;
        let stick = if consume && !direct {
            self.wind.step(now, raw)
        } else {
            self.wind.reset();
            None
        };
        if auto != self.automatic {
            tracing::info!(active = auto, "fishing wheel: reel bindings");
            self.automatic = auto;
            self.last_report = None;
        }
        if raw < 0
            && stick.is_some()
            && self
                .last_report
                .is_none_or(|t| now.saturating_sub(t) >= 1_500_000)
        {
            tracing::info!(
                automatic = auto,
                units = raw.unsigned_abs(),
                turns_per_s = self.wind.rate(),
                "fishing wheel: winding"
            );
            self.last_report = Some(now);
        }
        Output {
            consume,
            stick,
            vertical: None,
        }
    }

    fn route(
        &mut self,
        now: u64,
        raw: i32,
        target: Target,
        context: &Context,
    ) -> (WheelHint, Output) {
        let fishing = target == Target::Reel;
        let reading = *TEXT_ENABLED && !fishing && (target == Target::Text || context.read_held);
        if self.reading != reading {
            if self.automatic {
                tracing::info!(active = false, "fishing wheel: reel bindings");
            }
            tracing::info!(
                active = reading,
                automatic = target == Target::Text,
                "reading wheel: text controls"
            );
            self.reading = reading;
            self.last_report = None;
            self.text.reset();
            self.wind.reset();
            self.manual = false;
        }
        if reading {
            self.automatic = false;
            let vertical = if context.direct_stick {
                self.text.reset();
                None
            } else {
                self.text.step(now, raw)
            };
            if raw != 0
                && vertical.is_some()
                && self
                    .last_report
                    .is_none_or(|t| now.saturating_sub(t) >= 1_000_000)
            {
                tracing::info!(
                    automatic = target == Target::Text,
                    down = raw < 0,
                    "reading wheel: scroll"
                );
                self.last_report = Some(now);
            }
            return (
                WheelHint::Read,
                Output {
                    consume: true,
                    stick: None,
                    vertical,
                },
            );
        }
        let out = self.advance(
            now,
            raw,
            *ENABLED && fishing,
            *ENABLED && context.alt,
            context.direct_stick,
        );
        let hint = if out.consume {
            WheelHint::Reel
        } else {
            WheelHint::Normal
        };
        (hint, out)
    }

    fn suspend(&mut self) {
        if self.reading {
            tracing::info!(active = false, "reading wheel: text controls");
        }
        self.detector.suspend();
        self.text.reset();
        self.reading = false;
        self.manual = false;
        self.wind.reset();
        self.automatic = false;
        self.last_report = None;
    }
}

pub(super) fn moving() -> bool {
    MOVING.load(Ordering::Relaxed)
}

pub(super) fn active() -> bool {
    kn_game::prompts::wheel_hint() != WheelHint::Normal
}

pub(super) fn can_read() -> bool {
    TABLES.get().is_some() && *TEXT_ENABLED
}

pub(super) fn reading() -> bool {
    kn_game::prompts::wheel_hint() == WheelHint::Read
}

fn publish(hint: WheelHint, moving: bool) {
    if MOVING.load(Ordering::Relaxed) != moving || kn_game::prompts::wheel_hint() != hint {
        MOVING.store(moving, Ordering::Relaxed);
        super::clear_camera_motion();
        super::STICK_DX.store(0, Ordering::Relaxed);
        super::STICK_DY.store(0, Ordering::Relaxed);
    }
    kn_game::prompts::set_wheel_hint(hint);
}

pub(super) fn suspend() {
    if TABLES.get().is_some() {
        let mut state = lock(&STATE);
        state.suspend();
        publish(WheelHint::Normal, false);
    }
}

pub(super) struct Context {
    pub(super) captured_play: bool,
    pub(super) menu: bool,
    pub(super) seat: VehicleSeat,
    pub(super) zoom: bool,
    pub(super) alt: bool,
    pub(super) read_held: bool,
    pub(super) direct_stick: bool,
}

impl Context {
    fn eligible(&self) -> bool {
        self.captured_play
            && !self.zoom
            && self.seat == VehicleSeat::None
            && (!self.menu || self.read_held)
    }
}

pub(super) fn poll(now: u64, raw: i32, context: Context) -> Output {
    let Some(&roots) = TABLES.get() else {
        return Output::default();
    };
    if !context.eligible() {
        suspend();
        return Output::default();
    }
    let mut state = lock(&STATE);
    if !super::mouse_captured() {
        state.suspend();
        publish(WheelHint::Normal, false);
        return Output::default();
    }
    // The title shares this axis with pause and shop menus. Never infer
    // reading from those tables here; only an explicit F5 may override.
    let target = if context.menu {
        state.detector.suspend();
        Target::Game
    } else {
        state.detector.poll(roots, now, raw != 0)
    };
    let (hint, out) = state.route(now, raw, target, &context);
    publish(hint, out.stick.is_some() || out.vertical.is_some());
    out
}

#[cfg(test)]
mod tests;
