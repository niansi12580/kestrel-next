//! The swap chain exists before the first playable frame. Arm the tested
//! FidelityFX path here, not when F10 asks for the first generated frame:
//! replacing a live DXGI chain would invalidate outstanding back buffers.
use crate::amdgen::AmdGen;
use crate::dlssfg::{self, Generator};
use crate::ffx;
use std::sync::OnceLock;

pub(super) const TESTED_SWAP: &str = "3.1.7";
const TESTED_FG: &str = "3.1.6";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Auto,
    Force,
    Off,
}

impl Mode {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            None | Some("") => Self::Auto,
            Some(v) if v.eq_ignore_ascii_case("auto") => Self::Auto,
            Some("1") => Self::Force,
            _ => Self::Off,
        }
    }
}

#[derive(Debug)]
struct Route {
    generation: Option<AmdGen>,
    wine: bool,
    vr: bool,
    xess: bool,
    fsr_upscale: bool,
    fsr_available: bool,
    fixed_off: bool,
}

impl Route {
    fn eligible(&self) -> bool {
        self.generation == Some(AmdGen::Rdna3)
            && !self.wine
            && !self.vr
            && !self.xess
            && self.fsr_upscale
            && self.fsr_available
            && !self.fixed_off
    }
}

fn providers_match(
    fg: &[(u64, String)],
    swaps: &[(u64, String)],
    fg_pref: Option<&str>,
    swap_pref: Option<&str>,
) -> bool {
    // Follow the runtime's actual first match, not just membership. Don't
    // automatically opt into an untested provider after a driver update.
    let fg_pref = fg_pref.unwrap_or("3.1");
    let pick_fg = fg.iter().find(|(_, name)| name.contains(fg_pref));
    let pick_swap = swaps.iter().find(|(_, name)| match swap_pref {
        Some(p) if !p.trim().is_empty() => name.contains(p.trim()),
        _ => name.starts_with('3'),
    });
    pick_fg.is_some_and(|(_, name)| name == TESTED_FG)
        && pick_swap.is_some_and(|(_, name)| name == TESTED_SWAP)
}

fn choose(mode: Mode, auto: impl FnOnce() -> bool) -> bool {
    match mode {
        Mode::Auto => auto(),
        Mode::Force => true,
        Mode::Off => false,
    }
}

fn automatic() -> bool {
    let generation = crate::host::host_amd_gen();
    if generation != Some(AmdGen::Rdna3) {
        return false;
    }
    let route = Route {
        generation,
        wine: crate::host::on_wine(),
        vr: crate::vr::enabled() || crate::vr::active(),
        xess: crate::xefg::on(),
        fsr_upscale: crate::dlss::told() == crate::dlss::FSR,
        fsr_available: matches!(dlssfg::offered(), Ok((Generator::Fsr, 1))),
        // A saved "off" can be changed in F10; a launcher lock cannot.
        fixed_off: kn_core::env_var("KN_FRAME_GENERATION")
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("off") || v.trim() == "0"),
    };
    if !route.eligible() {
        tracing::info!(?route, "FSR pacing: automatic AMD path not selected");
        return false;
    }
    let pref = super::default_fg_version_query(
        kn_core::env_var("KN_FSR_FG_VERSION").ok().as_deref(),
        super::LIVE_VERSION_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).as_deref(),
        true,
        generation,
    );
    let fg = ffx::versions(ffx::CREATE_FRAMEGENERATION);
    let swaps = ffx::versions(ffx::CREATE_FGSWAPCHAIN_WRAP_DX12);
    let selected = providers_match(
        &fg,
        &swaps,
        pref.as_deref(),
        kn_core::env_var("KN_FSR_SWAPCHAIN_VERSION").ok().as_deref(),
    );
    tracing::info!(?generation, ?pref, selected, "FSR pacing: checked AMD frame generation and swap chain providers");
    selected
}

pub(super) fn selection() -> (Mode, bool) {
    static DECISION: OnceLock<(Mode, bool)> = OnceLock::new();
    *DECISION.get_or_init(|| {
        let mode = Mode::parse(kn_core::env_var("KN_FSR_FG_PROXY").ok().as_deref());
        let selected = choose(mode, automatic);
        tracing::info!(?mode, selected, "FSR pacing: swap chain selection (KN_FSR_FG_PROXY)");
        (mode, selected)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native() -> Route {
        Route {
            generation: Some(AmdGen::Rdna3),
            wine: false,
            vr: false,
            xess: false,
            fsr_upscale: true,
            fsr_available: true,
            fixed_off: false,
        }
    }

    #[test]
    fn explicit_choices_bypass_detection() {
        for raw in [None, Some(""), Some("auto"), Some(" AuTo ")] {
            assert_eq!(Mode::parse(raw), Mode::Auto);
            assert!(choose(Mode::parse(raw), || true));
            assert!(!choose(Mode::parse(raw), || false));
        }
        assert!(choose(Mode::parse(Some(" 1 ")), || panic!()));
        for raw in ["0", "off", "false", "invalid"] {
            assert!(!choose(Mode::parse(Some(raw)), || panic!()));
        }
    }

    #[test]
    fn rdna3_is_armed_before_f10_but_never_for_fixed_off_or_another_path() {
        assert!(native().eligible());
        for generation in [None, Some(AmdGen::Rdna1), Some(AmdGen::Rdna2), Some(AmdGen::Rdna4)] {
            assert!(!Route { generation, ..native() }.eligible());
        }
        assert!(!Route { fixed_off: true, ..native() }.eligible());
        assert!(!Route { wine: true, ..native() }.eligible());
        assert!(!Route { vr: true, ..native() }.eligible());
        assert!(!Route { xess: true, ..native() }.eligible());
        assert!(!Route { fsr_upscale: false, ..native() }.eligible());
        assert!(!Route { fsr_available: false, ..native() }.eligible());
    }

    #[test]
    fn require_the_actual_tested_provider_pair_before_transferring_ownership() {
        let fg = [(4, "4.0.2".to_owned()), (1, TESTED_FG.to_owned())];
        let swaps = [(8, "4.0.0".to_owned()), (2, TESTED_SWAP.to_owned())];
        assert!(providers_match(&fg, &swaps, None, None));
        assert!(providers_match(&fg, &swaps, Some("3.1"), Some(" 3.1.7 ")));
        assert!(!providers_match(&fg, &swaps, Some("4."), None));
        assert!(!providers_match(&fg, &swaps, None, Some("4.0")));
        assert!(!providers_match(&[], &swaps, None, None));
        assert!(!providers_match(&fg, &[], None, None));
        let unknown = [(3, "3.1.8".to_owned()), (2, TESTED_SWAP.to_owned())];
        assert!(!providers_match(&fg, &unknown, None, None));
    }
}
