//! Interface between the Native input crate and the offline Kestrel tools.
use crate::{frame, mouselook, pad::PadState};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
pub struct KnAim {
    pub enabled: fn() -> bool,
    pub poll: fn(bool, bool, bool),
    pub turn: fn(usize, bool, (f32, f32)) -> Option<(f32, f32)>,
}
static AIM: OnceLock<KnAim> = OnceLock::new();
static RMB: AtomicBool = AtomicBool::new(false);
pub fn kn_register(input: KnAim) {
    let _ = AIM.set(input);
}
pub fn kn_look_ready() -> bool {
    mouselook::installed()
}
pub fn kn_map() -> bool {
    mouselook::map_active()
}
pub fn kn_wheel() -> bool {
    mouselook::radial_wheel_active()
}
pub fn kn_blocked() -> bool {
    mouselook::menu_or_paused().is_some()
}
pub fn kn_stick() -> bool {
    mouselook::kn_override()
}
fn sample_at(
    pad: PadState,
    mouse: bool,
    focus: bool,
    captured: bool,
    car: bool,
    routed: bool,
) -> (bool, bool, bool) {
    let allow = focus && !car && !routed && pad.right_x.abs().max(pad.right_y.abs()) <= 0.7;
    (mouse && captured && allow, pad.left_trigger >= 0.35, allow)
}
pub(crate) fn sample(pad: PadState, mouse: bool, focus: bool) {
    let Some(i) = AIM.get() else { return };
    if !(i.enabled)() {
        RMB.store(false, Ordering::Release);
        return;
    }
    let (held, trigger, allow) = sample_at(
        pad,
        mouse,
        focus,
        mouselook::captured(),
        crate::vehicle::player_in_vehicle(),
        kn_stick(),
    );
    RMB.store(held, Ordering::Release);
    (i.poll)(held, trigger, allow);
}
pub(crate) fn assisted(block: usize, motion: (f32, f32)) -> Option<(f32, f32)> {
    let i = AIM.get()?;
    if !(i.enabled)() || !frame::is_the_games() || kn_stick() || kn_map() || kn_blocked() || kn_wheel() {
        return None;
    }
    (i.turn)(block, RMB.load(Ordering::Acquire), motion).filter(|(h, p)| h.is_finite() && p.is_finite())
}
#[test]
fn kn_story_mouse_and_trigger_gates() {
    let mut p = PadState::default();
    let ok = |p| sample_at(p, true, true, true, false, false);
    assert_eq!(ok(p), (true, false, true));
    assert_eq!(
        sample_at(p, true, true, false, false, false),
        (false, false, true)
    );
    p.left_trigger = 0.35;
    assert_eq!(sample_at(p, false, true, true, false, false), (false, true, true));
    for flags in [(false, false, false), (true, true, false), (true, false, true)] {
        assert_eq!(
            sample_at(p, true, flags.0, true, flags.1, flags.2),
            (false, true, false)
        );
    }
    p.right_y = 0.70;
    assert_eq!(ok(p), (true, true, true));
    p.right_y = -0.71;
    assert_eq!(ok(p), (false, true, false));
}
