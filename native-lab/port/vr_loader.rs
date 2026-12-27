// This standalone build ships exactly one loader. Verify it while holding
// the file non-writable, and never search the working directory or PATH.
fn checked_loader() -> Result<(std::fs::File, PathBuf), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let here = exe.canonicalize().map_err(|e| e.to_string())?;
    let p = here
        .parent()
        .ok_or("unknown Native folder")?
        .join("openxr_loader.dll");
    Ok((check_file(&p)?, p))
}

fn check_file(p: &Path) -> Result<std::fs::File, String> {
    use std::io::Read;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const DIGEST: &str = "b18c497855c167a198f474b2aaa628c2ce8d368b7c0b33d27ca81111a2d215dd";
    let meta = std::fs::symlink_metadata(p).map_err(|e| format!("OpenXR loader: {e}"))?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > 16 << 20 {
        return Err("unexpected OpenXR loader".into());
    }
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(p)
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    (&mut f)
        .take((16 << 20) + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if blake3::hash(&buf).to_hex().as_str() != DIGEST {
        return Err("OpenXR loader differs from the verified Kestrel build".into());
    }
    let info = darner_pe::ImageInfo::parse(&buf).map_err(|e| e.to_string())?;
    for symbol in [
        "xrGetInstanceProcAddr",
        "xrCreateInstance",
        "xrEnumerateInstanceExtensionProperties",
        "xrEnumerateApiLayerProperties",
    ] {
        if !info.is_dll()
            || !info
                .exports
                .iter()
                .any(|e| e.name.as_deref() == Some(symbol) && e.rva.is_some())
        {
            return Err(format!("Missing Khronos loader export: {symbol}"));
        }
    }
    Ok(f)
}

fn load_openxr_entry() -> Result<xr::Entry, String> {
    let (_held, path) = checked_loader()?;
    // SAFETY: the file at the absolute path is the pinned Khronos loader.
    unsafe { xr::Entry::load_from(&path, &()) }.map_err(|e| e.to_string())
}

/// Check only the classic runtime's declared interfaces against the
/// current *local* Native entry point. No title code is executed here.
fn compatible(image: &darner_pe::ImageInfo) -> Result<usize, String> {
    use std::io::{Read, Seek, SeekFrom};
    let h = classic::hooks(crate::title::BUILD).ok_or("Missing KN camera build")?;
    let bindings = [
        h.perspective,
        h.camera_apply,
        h.shot_vector,
        h.palette_build,
        h.palette_build_too,
        h.gun_attach,
        h.bone_matrix,
        h.game_timer.map(|g| g.update),
    ];
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut file = std::fs::File::open(exe).map_err(|e| e.to_string())?;
    for (i, entry) in bindings.iter().enumerate() {
        let expected = entry.as_ref().ok_or("Missing classic VR interface")?;
        let offset = image
            .rva_to_file_offset(u32::try_from(expected.rva).map_err(|_| "VR build mismatch")?)
            .ok_or("VR interface outside local build")?;
        let mut bytes = vec![0; expected.entry.len()];
        file.seek(SeekFrom::Start(offset.into()))
            .map_err(|e| e.to_string())?;
        file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.is_empty() || bytes != expected.entry {
            return Err(format!("Incompatible Kestrel VR interface {}", i + 1));
        }
    }
    Ok(bindings.len())
}

pub(crate) fn check(image: &darner_pe::ImageInfo) -> Result<(), String> {
    if enabled() {
        let _held = checked_loader()?;
        if active() || crate::story::requested() || native::wanted().unwrap_or(0) != 0 {
            return Err(
                "OpenXR preflight must be offline, without a session, tools or frame generation".into(),
            );
        }
        let n = compatible(image)?;
        tracing::info!(
            "KN_NATIVE_VR loader=verified runtime_started=false headset_session=false title_started=false fg=off tools=off profile=isolated exports=4 interfaces={n}"
        );
    }
    Ok(())
}
