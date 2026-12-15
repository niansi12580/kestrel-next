//! Opt-outs for the 0.20.2 desktop changes. Select the shader by the
//! adapter that owns the device, never by the launcher's GPU inventory.
use crate::amdgen::AmdGen;

fn switch(input: Option<&str>) -> bool {
    match input.map(str::trim) {
        None | Some("") => true,
        Some(s) => s == "1" || s.eq_ignore_ascii_case("auto"),
    }
}

pub(crate) fn allowed(key: &str) -> bool {
    switch(kn_core::env_var(key).ok().as_deref())
}

fn rays(generation: Option<AmdGen>, dual: bool, wine: bool, vr: bool, enabled: bool) -> bool {
    enabled && dual && generation == Some(AmdGen::Rdna3) && !wine && !vr
}

pub(crate) fn configure(generation: Option<AmdGen>, dual: bool) {
    let active = rays(
        generation,
        dual,
        crate::host::on_wine(),
        crate::vr::enabled(),
        allowed("KN_DRIVE_RAYS"),
    );
    kn_shader::emit::set_host_drive_rays(active);
    tracing::info!(drive_rays = active, "driving: per-program value placement");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drive_defaults_only_on_native_rdna3_dual_wave_desktop() {
        for hardware in [
            None,
            Some(AmdGen::Rdna1),
            Some(AmdGen::Rdna2),
            Some(AmdGen::Rdna3),
            Some(AmdGen::Rdna4),
        ] {
            for bits in 0..16 {
                let enabled = bits & 1 != 0;
                let dual = bits & 2 != 0;
                let wine = bits & 4 != 0;
                let vr = bits & 8 != 0;
                assert_eq!(
                    rays(hardware, dual, wine, vr, enabled),
                    hardware == Some(AmdGen::Rdna3) && bits == 3
                );
            }
        }
    }
    #[test]
    fn explicit_off_or_unknown_never_forces_a_feature() {
        for raw in [None, Some(""), Some("1"), Some(" auto ")] {
            assert!(switch(raw));
        }
        for raw in ["0", "off", "no", " 0 ", "?", "2"] {
            assert!(!switch(Some(raw)));
        }
    }
}
