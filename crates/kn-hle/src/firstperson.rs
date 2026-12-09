//! Native first-person camera state (`kn_game::hooks::FirstPerson`):
//! controlled by `settings.ini` (`first_person`), the F10 settings menu, or
//! `F7`, and integrated with the title's native view-mode cycle (`V` / pad
//! View button), driver head-bone vehicle attachment, and pause-menu Camera
//! settings unlock (`apps/kestrel-next` `hooks/fp_port.rs`).

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static VIEW_TRACKED: AtomicBool = AtomicBool::new(false);
static VIEW_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Sets whether the `first_person` option is enabled (`crate::settings`, `F7`).
pub fn set(on: bool) {
    if !on {
        VIEW_ACTIVE.store(false, Ordering::Release);
    }
    ON.store(on, Ordering::Release);
}

/// Whether the `first_person` option is enabled.
pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// Resets live `camViewModeManager` tracking before a title starts.
pub fn reset_view_tracking() {
    VIEW_TRACKED.store(false, Ordering::Release);
    VIEW_ACTIVE.store(false, Ordering::Release);
}

/// Records whether `camViewModeManager` is currently in view mode `2`
/// (first-person) on the game thread (`fp_port`).
pub fn set_view_active(active: bool) {
    VIEW_ACTIVE.store(active, Ordering::Release);
    VIEW_TRACKED.store(true, Ordering::Release);
}

/// Whether the rendered gameplay camera is currently in first-person view:
/// follows the live `camViewModeManager` state when tracked (so cycling back
/// to third-person via `V` / pad View uses third-person FOV), falling back to
/// [`on`] before the first tracked camera tick.
pub fn view_active() -> bool {
    if !on() {
        false
    } else if VIEW_TRACKED.load(Ordering::Acquire) {
        VIEW_ACTIVE.load(Ordering::Acquire)
    } else {
        true
    }
}

/// First person, with the game camera on the player (not a cut scene, a
/// loading scene that shows the player from outside, or cycled out to
/// third-person via `V` / pad View): VR's hands and aim on the controllers
/// apply then only.
pub fn on_player() -> bool {
    view_active() && crate::vehicle::camera_on_player()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_option_and_live_view_cycle_state() {
        reset_view_tracking();
        set(false);
        assert!(!on());
        assert!(!view_active());
        assert!(!on_player());

        set(true);
        assert!(on());
        assert!(view_active(), "falls back to option before view manager runs");
        assert!(on_player());

        // Cycled out to third-person via V / pad View while option remains on.
        set_view_active(false);
        assert!(on());
        assert!(!view_active());
        assert!(!on_player());

        // Cycled back into first-person.
        set_view_active(true);
        assert!(view_active());
        assert!(on_player());

        // Turning option off via F7 / menu clears active state immediately.
        set(false);
        assert!(!on());
        assert!(!view_active());
        assert!(!on_player());
        reset_view_tracking();
    }
}
