// Keep HUD and world apart at 4K too. Freeze at allocation time: a later
// in-menu change must never change the number of buffers in the block.
fn kn_hud_requested(mode: &str, output: &str, generator: &str, frames: &str) -> bool {
    matches!(mode, "play" | "check")
        && output == "3840x2160"
        && generator == "fsr"
        && frames == "2x"
}

pub(crate) fn kn_hud() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let value = |name| std::env::var(name).unwrap_or_default();
        kn_hud_requested(
            &value("KN_NATIVE_LAB"),
            &value("DARNER_RESOLUTION"),
            &value("DARNER_FRAME_GENERATOR"),
            &value("DARNER_FRAME_GENERATION"),
        )
    })
}

pub(crate) fn kn_plane(output: (u32, u32)) -> bool {
    output != INTERFACE || kn_hud()
}

#[cfg(test)]
mod kn_lab_hud {
    use super::*;

    #[test]
    fn matching_4k_world_and_hud_need_two_pairs_of_full_buffers() {
        let need = |separate| bytes_with_plane(3840, 2160, INTERFACE, separate);
        assert_eq!(need(false), Some(64 << 20));
        assert_eq!(need(true), Some(128 << 20));
        let used = 4 * 30 * 17 * SQUARE_BYTES;
        let bytes = u64::from(need(true).unwrap());
        assert!(bytes >= used && bytes - used < STEP);
        assert_eq!(bytes_with_plane(0, 2160, INTERFACE, true), None);
        assert_eq!(
            bytes_with_plane(2560, 1440, INTERFACE, true),
            Some(94 << 20)
        );
    }

    #[test]
    fn only_the_locked_fsr_4k_pair_opts_in() {
        let asks = kn_hud_requested;
        assert!(asks("play", "3840x2160", "fsr", "2x"));
        assert!(asks("check", "3840x2160", "fsr", "2x"));
        assert!(!asks("play", "3840x2160", "fsr", "off"));
        assert!(!asks("play", "3840x2160", "dlss", "2x"));
        assert!(!asks("play", "2560x1440", "fsr", "2x"));
        assert!(!asks("", "3840x2160", "fsr", "2x"));
    }
}
