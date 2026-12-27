//! Kestrel Native Lab: no game entry point, window or profile writes.
//! Exercise the very same render device, native PSO parser and pack the
//! benchmark process will use; never count a parsed list as compiled work.
use super::{Places, card, compiled, created, desc::Stage, figures, pack::Pack, prepare, start};
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) fn check(places: &Places) -> Result<(), String> {
    let (vendor, device, _) = figures::card_ids().ok_or("No DXGI adapter")?;
    let actual = target(vendor, card::radeon());
    let requested = std::env::var("KN_NATIVE_PACK").map_err(|_| "No selected pack")?;
    if actual != Some(requested.as_str()) || !card::traces() {
        return Err(format!(
            "Pack {requested} does not match {vendor:04x}:{device:04x} ({actual:?}) or DXR 1.1 is unavailable"
        ));
    }
    let list = places.programs.with_extension("pipelines");
    let (entries, sets) = inspect(&places.programs, &list)?;
    let adapter = figures::card_name().unwrap_or_default();
    let ok = ready(places);
    tracing::info!(
        "KN_NATIVE_CHECK backend=darner-152ae6a2 mode=preflight title_started=false vendor={vendor:04x} device={device:04x} pack={requested} programs={entries} pipelines={sets} ready={ok} adapter={adapter}"
    );
    Ok(())
}

pub(super) fn target(vendor: u32, radeon: Option<card::Radeon>) -> Option<&'static str> {
    match (vendor, radeon) {
        (0x1002, Some(card::Radeon::Rdna2)) => Some("amd-rdna2"),
        (0x1002, Some(_)) => Some("amd"),
        (0x10de, None) => Some("nvidia"),
        _ => None,
    }
}

fn inspect(pack: &Path, list: &Path) -> Result<(usize, usize), String> {
    let programs = Pack::open(pack)?;
    let total = programs.programs().count();
    if total == 0 {
        return Err("Empty renderer pack".to_owned());
    }
    let raw = std::fs::read(list).map_err(|e| format!("Pipeline list: {e}"))?;
    let (pipelines, used) = created::list(&raw)?;
    if pipelines.is_empty() || used != raw.len() {
        return Err("Empty or partial pipeline list".to_owned());
    }
    let mut missing = BTreeSet::new();
    for p in &pipelines {
        for (program, stage) in [
            (p.vertex, Stage::Vertex),
            (p.mesh, Stage::Mesh),
            (p.compute, Stage::Compute),
            (p.pixel, Stage::Pixel),
        ] {
            if let Some(id) = program
                && !programs.has(id, stage)
            {
                missing.insert((id, stage as u8));
            }
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "{} missing program/stage pairs in the native pipeline inventory; first: {:?}",
            missing.len(),
            missing.first()
        ));
    }
    Ok((total, pipelines.len()))
}

fn ready(places: &Places) -> bool {
    let Some(folder) = start::folder(places) else {
        return false;
    };
    let Some(c) = card::get() else { return false };
    let Ok(head) = compiled::card(&c.device) else {
        return false;
    };
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    prepare::kn_ready(places, &folder, &program, &head)
}

#[cfg(test)]
mod kn_lab {
    use super::*;
    #[test]
    fn no_cross_vendor_or_cross_generation_pack() {
        use card::Radeon;
        assert_eq!(target(0x1002, Some(Radeon::Rdna2)), Some("amd-rdna2"));
        assert_eq!(target(0x1002, Some(Radeon::Rdna3)), Some("amd"));
        assert_eq!(target(0x1002, Some(Radeon::Later)), Some("amd"));
        assert_eq!(target(0x10de, None), Some("nvidia"));
        assert_eq!(target(0x8086, None), None);
        assert_eq!(target(0x1002, None), None);
    }
}
