// OpenXR stays in darner-pc. Keep the input crate independent of the
// loader, D3D and the session thread, like the native host callbacks.
use crate::pad::PadState;
use std::sync::OnceLock;

pub struct KnVr {
    pub controllers: bool,
    pub pad: fn(PadState) -> (PadState, bool),
    pub head: fn(usize) -> Option<(f32, f32)>,
    pub rumble: fn(u16, u16),
}

static VR: OnceLock<KnVr> = OnceLock::new();

pub fn kn_vr_register(vr: KnVr) -> bool {
    VR.set(vr).is_ok()
}

pub(crate) fn reading(all: PadState, wanted: bool) -> (PadState, bool) {
    match VR.get().filter(|i| wanted && i.controllers) {
        Some(i) => (i.pad)(all),
        None => (all, false),
    }
}

pub(crate) fn head(block: usize, live: bool) -> Option<(f32, f32)> {
    let v = VR.get()?;
    if !live || block == 0 || !crate::frame::pads_are_the_games() {
        return None;
    }
    (v.head)(block).filter(|(dh, dp)| dh.is_finite() && dp.is_finite())
}

pub(crate) fn motors(speeds: (u16, u16)) {
    if let Some(vr) = VR.get().filter(|i| i.controllers) {
        (vr.rumble)(speeds.0, speeds.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "fresh process, owns the one-time input callbacks"]
    fn kn_vr_input_boundary() {
        use std::sync::atomic::{AtomicU32, Ordering::*};
        static RUMBLE: AtomicU32 = AtomicU32::new(0);
        let pad = PadState {
            buttons: crate::pad::X,
            ..Default::default()
        };
        let merged = PadState {
            buttons: pad.buttons | crate::pad::A,
            ..pad
        };
        assert_eq!(reading(pad, true), (pad, false));
        assert!(kn_vr_register(KnVr {
            controllers: true,
            pad: |p| (
                PadState {
                    buttons: p.buttons | crate::pad::A,
                    ..p
                },
                true
            ),
            head: |_| Some((0.2, -0.1)),
            rumble: |a, b| RUMBLE.store((u32::from(a) << 16) | u32::from(b), Release),
        }));
        assert_eq!(reading(pad, false), (pad, false));
        assert_eq!(reading(pad, true), (merged, true));
        assert_eq!(head(0, true), None);
        assert_eq!(head(1, false), None);
        crate::rumble::set(1., 0.5);
        assert_eq!(RUMBLE.load(Acquire), 0xffff7fff);
        crate::rumble::stop();
        assert_eq!(RUMBLE.load(Acquire), 0);
        crate::rumble::set(1., 1.);
        assert_eq!(RUMBLE.load(Acquire), 0);
        println!("KN_VR_INPUT joined=true mute=true channels=2 stopped=true");
    }
}
