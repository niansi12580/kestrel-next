//! Before any DXGI factory: only a *candidate* needs slInit. Never make
//! runtime choices from the display driving the desktop. The actual device
//! LUID and SDK support queries are authoritative (notably on Optimus).

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Request {
    Auto,
    Streamline,
    Ngx,
}

impl Request {
    pub(super) fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            None | Some("") => Self::Auto,
            Some(s) if s.eq_ignore_ascii_case("auto") => Self::Auto,
            Some(s) if s.eq_ignore_ascii_case("streamline") => Self::Streamline,
            _ => Self::Ngx,
        }
    }
}

#[derive(Default)]
struct Exclusions {
    wine: bool,
    vr: bool,
    xess: bool,
    fsr: bool,
    locked_off: bool,
}

impl Exclusions {
    fn allows(&self, requested: Request, present: impl FnOnce() -> bool) -> bool {
        if requested == Request::Ngx || self.wine || self.vr || self.xess || self.fsr || self.locked_off {
            return false;
        }
        // Explicit selection may retry when the PnP enumeration is unavailable.
        // It never overrides the check for the actual D3D12 adapter.
        requested == Request::Streamline || present()
    }
}

fn vendor_present(list: &[u16]) -> bool {
    list.split(|&v| v == 0).any(|entry| {
        const PREFIX: &[u8] = br"PCI\VEN_10DE&";
        entry.len() >= PREFIX.len()
            && entry
                .iter()
                .zip(PREFIX)
                .all(|(&u, b)| u <= 127 && (u as u8).eq_ignore_ascii_case(b))
    })
}

#[cfg(windows)]
fn candidate() -> bool {
    // Includes a discrete render-only chip even when the screen is on the iGPU.
    #[link(name = "cfgmgr32")]
    unsafe extern "system" {
        fn CM_Get_Device_ID_List_SizeW(size: *mut u32, filter: *const u16, flags: u32) -> u32;
        fn CM_Get_Device_ID_ListW(filter: *const u16, list: *mut u16, size: u32, flags: u32) -> u32;
    }
    const FLAGS: u32 = 0x200 | 0x100; // CM_GETIDLIST_FILTER_CLASS | PRESENT
    let class = windows::core::w!("{4d36e968-e325-11ce-bfc1-08002be10318}");
    let mut n = 0;
    // SAFETY: a terminated display-class GUID, a writable size, then that
    // many WCHARs. A hot-plug between calls simply skips the optional route.
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut n, class.as_ptr(), FLAGS) != 0 || !(2..=1_048_576).contains(&n) {
            return false;
        }
        let mut devices = vec![0u16; n as usize];
        CM_Get_Device_ID_ListW(class.as_ptr(), devices.as_mut_ptr(), n, FLAGS) == 0 && vendor_present(&devices)
    }
}

#[cfg(not(windows))]
fn candidate() -> bool {
    false
}

fn env_is(key: &str, values: &[&str]) -> bool {
    kn_core::env_var(key).is_ok_and(|v| values.iter().any(|s| v.trim().eq_ignore_ascii_case(s)))
}

pub(super) fn requested() -> Option<Request> {
    let requested = Request::parse(kn_core::env_var("KN_NVIDIA_FG").ok().as_deref());
    let blocked = Exclusions {
        wine: crate::host::on_wine(),
        vr: crate::vr::enabled(),
        xess: crate::xefg::on(),
        fsr: env_is("KN_FSR_FG_PROXY", &["1"]) || env_is("KN_FRAME_GENERATOR", &["fsr", "2"]),
        locked_off: env_is("KN_FRAME_GENERATION", &["off", "0"]) || env_is("KN_UPSCALER", &["off", "0"]),
    };
    blocked.allows(requested, candidate).then_some(requested)
}

// The exact, separate production runtime set. Never search PATH, game
// directories, development SDK folders, or load download-on-demand plugins.
const FILES: [(&str, &str); 7] = [
    (
        "nvngx_dlss.dll",
        "8c4d2fa8a4cf25425e2b583428b02d19e29ff5c8eaf0a0eda74269e80c361c90",
    ),
    (
        "nvngx_dlssg.dll",
        "85fc2614078d4260a6965c932892b1ef2d7337d2757c4a0cbb809e5688769930",
    ),
    (
        "sl.common.dll",
        "a2882a9dcd34982a5b146caa4050c7627df418644028043eb605036ace1ba899",
    ),
    (
        "sl.dlss_g.dll",
        "5498852464e53dbc7d20ec0a58dfd8658f6cc73b8860ba8a6a812c3e62674ed6",
    ),
    (
        "sl.interposer.dll",
        "8567e1a4a0b0162c622c225747a6ccf3cddc936bf15b50eb67290f531745e321",
    ),
    (
        "sl.pcl.dll",
        "f636f59fa4064828391034eb0d8db376ed8235c747fe4af835e967af7f7d1c50",
    ),
    (
        "sl.reflex.dll",
        "d805657ffece2b29ddb963707ffa2f70a51f73d6a434ee89a13b5c32bc69ae68",
    ),
];

pub(super) fn folder() -> Result<PathBuf, String> {
    let dir = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("no binary folder")?
        .join("streamline");
    verify_files(&dir)?;
    Ok(dir)
}

fn verify_files(dir: &Path) -> Result<(), String> {
    for &(name, expected) in &FILES {
        let mut file = std::fs::File::open(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
        let mut digest = blake3::Hasher::new();
        digest.update_reader(&mut file).map_err(|e| format!("{name}: {e}"))?;
        if digest.finalize().to_hex().as_str() != expected {
            return Err(format!("not the packaged production runtime: {name}"));
        }
    }
    Ok(())
}

pub(super) fn verified_production() -> Result<PathBuf, String> {
    let dir = folder()?;
    for (name, _) in FILES {
        super::verify_signature(&dir.join(name))?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detection_is_a_hint_not_a_vendor_override() {
        let pnp = |v: &str| vendor_present(&v.encode_utf16().collect::<Vec<_>>());
        assert!(pnp("PCI\\VEN_8086&DEV_1\0PCI\\ven_10de&DEV_2\0\0"));
        assert!(!pnp("PCI\\VEN_1002&DEV_10DE\0\0"));
        assert!(!pnp("ROOT\\PCI\\VEN_10DE&DEV_1\0\0"));
        assert!(!pnp("PCI\\VEN_10DE0&DEV_1\0\0"));
        assert!(!pnp(""));
        assert_eq!(Request::parse(None), Request::Auto);
        assert_eq!(Request::parse(Some(" sTrEamLiNe ")), Request::Streamline);
        assert_eq!(Request::parse(Some("ngx")), Request::Ngx);
        assert_eq!(Request::parse(Some("unknown")), Request::Ngx);
        assert!(Exclusions::default().allows(Request::Auto, || true));
        assert!(!Exclusions::default().allows(Request::Auto, || false));
        assert!(!Exclusions::default().allows(Request::Ngx, || panic!()));
        for x in [
            Exclusions {
                wine: true,
                ..Default::default()
            },
            Exclusions {
                vr: true,
                ..Default::default()
            },
            Exclusions {
                xess: true,
                ..Default::default()
            },
            Exclusions {
                fsr: true,
                ..Default::default()
            },
            Exclusions {
                locked_off: true,
                ..Default::default()
            },
        ] {
            assert!(!x.allows(Request::Auto, || panic!()));
            assert!(!x.allows(Request::Streamline, || panic!()));
        }
    }

    #[test]
    fn incomplete_or_modified_runtime_falls_back_before_loading() {
        let dir = std::env::temp_dir().join(format!("kn-sl-check-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        assert!(verify_files(&dir).unwrap_err().contains(FILES[0].0));
        let path = dir.join(FILES[0].0);
        std::fs::write(&path, b"not a runtime").unwrap();
        assert!(verify_files(&dir).unwrap_err().contains("not the packaged"));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "requires official Streamline production folder next to the test exe"]
    fn installed_runtime_is_pinned_and_signed() {
        verified_production().unwrap();
        eprintln!(
            "Streamline runtime: all seven BLAKE3 pins and signatures verified, NVIDIA in PnP: {}",
            candidate()
        );
    }
}
