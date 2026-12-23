//! Manual two-trigger control for on-foot minigames. Keep the two analog
//! values independent of mouse button-up, the frame rate and the reader.
//! This mode is never inferred from a paused camera or a prompt texture.
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use super::{B, KeyState, MENU, PADS, PadState, lock, mnk, mouse};
use crate::mousehook::{self, VehicleSeat};

pub(super) const F5: u8 = 0x74;
const TAP: Duration = Duration::from_millis(350);
const HUD_INTERVAL: Duration = Duration::from_millis(33);
const NOTCH: i32 = 120;
const FULL: i32 = 100 * NOTCH;
// WM_MOUSEWHEEL's low word contains MK_* flags, NOT the VK_* mouse bits.
// Sample them at event time, even if a button is up by the next game poll.
const LEFT: usize = 0x0001;
const RIGHT: usize = 0x0002;
const SHIFT: usize = 0x0004;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
struct Levels([i32; 2]);

impl Levels {
    fn adjust(&mut self, flags: usize, delta: i16) {
        let side = match flags & (LEFT | RIGHT) {
            RIGHT => 0,  // RMB -> LT (left ring)
            LEFT => 1,   // LMB -> RT (right ring)
            _ => return, // no selection or ambiguous chord: keep both
        };
        // Fixed point. Four 30-unit trackpad messages equal a single notch.
        // Clamp each event, so reversing at a limit works immediately.
        let step = if flags & SHIFT != 0 { 1 } else { 5 };
        self.0[side] = (self.0[side] + i32::from(delta) * step).clamp(0, FULL);
    }

    fn percent(self) -> [u8; 2] {
        self.0.map(|v| ((v + NOTCH / 2) / NOTCH) as u8)
    }

    fn apply(self, mut pad: PadState) -> PadState {
        [pad.left_trigger, pad.right_trigger] = self.0.map(|v| v as f32 / FULL as f32);
        pad
    }
}

#[derive(Clone, Copy, Default)]
enum Key {
    #[default]
    Up,
    Timing(Instant),
    Consumed,
}

#[derive(Default)]
struct Dial {
    key: Key,
    levels: Option<Levels>,
}

impl Dial {
    fn poll(&mut self, now: Instant, down: bool, allowed: bool, scrolled: bool) {
        if !allowed {
            self.levels = None;
            self.key = if down { Key::Consumed } else { Key::Up };
            return;
        }
        if down {
            match self.key {
                Key::Up if self.levels.is_some() => {
                    self.levels = None;
                    self.key = Key::Consumed;
                }
                Key::Up if !scrolled => self.key = Key::Timing(now),
                Key::Timing(pressed)
                    if !scrolled && now.saturating_duration_since(pressed) <= TAP =>
                {
                    // Keep timing the tap until release.
                }
                _ => self.key = Key::Consumed,
            }
        } else {
            if let Key::Timing(pressed) = self.key
                && !scrolled
                && now.saturating_duration_since(pressed) <= TAP
            {
                self.levels = Some(Levels::default());
            }
            self.key = Key::Up;
        }
    }

    fn wheel(&mut self, flags: usize, delta: i16) -> bool {
        if let Some(levels) = self.levels.as_mut() {
            levels.adjust(flags, delta);
            return true;
        }
        // Even a quick F5 + scroll is a read gesture, not a tap.
        if matches!(self.key, Key::Timing(_)) {
            self.key = Key::Consumed;
        }
        false
    }
}

#[derive(Default)]
struct Controller {
    dial: Dial,
    displayed: Option<([u8; 2], Instant)>,
}

const WATCH: u8 = 1;
const ACTIVE: u8 = 2;
static FLAGS: AtomicU8 = AtomicU8::new(0);
static STATE: std::sync::LazyLock<Mutex<Controller>> =
    std::sync::LazyLock::new(|| Mutex::new(Controller::default()));

impl Controller {
    fn publish(&mut self, now: Instant) {
        let flags = if self.dial.levels.is_some() {
            ACTIVE
        } else if !matches!(self.dial.key, Key::Up) {
            WATCH
        } else {
            0
        };
        FLAGS.store(flags, Ordering::Release);
        match self.dial.levels {
            Some(levels) => {
                let pct = levels.percent();
                if self.displayed.is_some_and(|(old, at)| {
                    old == pct || now.saturating_duration_since(at) < HUD_INTERVAL
                }) {
                    return;
                }
                if self.displayed.is_none() {
                    tracing::info!(
                        "trigger pressure: on; right mouse + wheel = LT, left mouse + wheel = RT"
                    );
                }
                kn_gpu::overlay::set_trigger_pressure(Some(pct));
                self.displayed = Some((pct, now));
                tracing::info!(lt_pct = pct[0], rt_pct = pct[1], "trigger pressure: levels");
            }
            None if self.displayed.take().is_some() => {
                kn_gpu::overlay::set_trigger_pressure(None);
                tracing::info!("trigger pressure: off; both triggers released");
            }
            None => {}
        }
    }
}

pub(super) fn active() -> bool {
    FLAGS.load(Ordering::Acquire) == ACTIVE
}

pub(super) fn wheel(wparam: usize) -> bool {
    if FLAGS.load(Ordering::Acquire) == 0 {
        return false;
    }
    lock(&STATE).dial.wheel(wparam, (wparam >> 16) as i16)
}

pub(super) fn suspend() {
    if FLAGS.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut s = lock(&STATE);
    s.dial = Dial::default();
    s.publish(Instant::now());
}

fn pad_takeover(pads: &[Option<PadState>; PADS]) -> bool {
    pads.iter().flatten().any(|pad| {
        pad.left_trigger > 0.10 || pad.right_trigger > 0.10 || pad.buttons & (B | MENU) != 0
    })
}

fn cancel_key(keys: &[KeyState]) -> bool {
    // Default back / exit, pause, radial wheel or an Alt shortcut.
    keys.iter().any(|k| {
        matches!(
            k.virtual_key,
            0x08 | 0x09 | 0x1B | 0x12 | 0xA4 | 0xA5 | b'X'
        )
    })
}

pub(super) fn update(keys: &[KeyState], pads: &[Option<PadState>; PADS], native_focus: bool) {
    let down = keys.iter().any(|k| k.virtual_key == F5);
    if !down && FLAGS.load(Ordering::Acquire) == 0 {
        return;
    }
    let native = mnk::enabled();
    let captured = if native {
        native_focus && mnk::mouse_captured()
    } else {
        !super::HOST_PAD_USED.load(Ordering::Relaxed)
            && mouse::mnk_enabled()
            && mouse::mouse_captured()
            && super::host::focused()
    };
    let allowed = captured
        && !cancel_key(keys)
        && !pad_takeover(pads)
        && !crate::vr::enabled()
        && !crate::settings::is_open()
        && !kn_gpu::pipeline::holding_input()
        && !mousehook::is_map_active()
        && !mousehook::cached_radial_wheel_active()
        && !mousehook::is_menu_or_paused()
        && mousehook::vehicle_seat() == VehicleSeat::None
        && (!down
            || if native {
                mnk::f5_available(keys)
            } else {
                mouse::f5_available()
            });
    let pending_wheel = if native {
        mnk::wheel_pending()
    } else {
        mouse::wheel_pending()
    };
    let now = Instant::now();
    let mut s = lock(&STATE);
    let was_active = s.dial.levels.is_some();
    s.dial.poll(now, down, allowed, pending_wheel);
    if was_active && s.dial.levels.is_none() {
        // A selector still held on exit is not a new fire or aim click.
        if native {
            mnk::swallow_selectors()
        } else {
            mouse::swallow_selectors()
        }
    }
    s.publish(now);
}

pub(super) fn apply(mut pad: PadState) -> PadState {
    if let Some(levels) = lock(&STATE).dial.levels {
        return levels.apply(pad);
    }
    // Capture could have been lost after the caller selected this route.
    pad.left_trigger = 0.0;
    pad.right_trigger = 0.0;
    pad
}

#[cfg(test)]
mod tests;
