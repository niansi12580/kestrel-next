//! Public Windows release setup. Reads only a pack built on this PC and,
//! if available, the local Classic pipeline descriptions. No shader bytes,
//! save, driver cache, or PC program belong in the distributable ZIP.
use super::{card, created, desc::Stage, kn_preflight, pack::Pack};
use std::{fs, io::Write, path::Path};

pub fn adapter() -> Result<(), String> {
    let (kind, vendor, device, memory) = card::kn_probe()?;
    println!(
        "KN_ADAPTER pack={kind} vendor={vendor:04x} device={device:04x} vram_mib={} title_started=false",
        memory >> 20
    );
    Ok(())
}

// VICPSOS1: the same compute-only entries as prepare::alone + created::of_compute.
// A brand new installation has no prior draws. Learn graphics states locally
// during play, rather than requiring or shipping someone else's cache.
fn compute(programs: impl Iterator<Item = (u64, Stage)>) -> (Vec<u8>, usize) {
    let mut data = created::TAG.to_vec();
    let mut n = 0;
    for (hash, stage) in programs {
        if stage == Stage::Compute {
            data.extend_from_slice(&11u32.to_le_bytes());
            data.extend_from_slice(&[1, 5]);
            data.extend_from_slice(&hash.to_le_bytes());
            data.push(0);
            n += 1;
        }
    }
    (data, n)
}

fn prior(path: &Path, pack: &Pack) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 << 20 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let (rows, used) = created::list(&bytes).ok()?;
    if used != bytes.len() || rows.is_empty() {
        return None;
    }
    let mut has_draw = false;
    for p in &rows {
        for (id, stage) in [
            (p.vertex, Stage::Vertex),
            (p.mesh, Stage::Mesh),
            (p.compute, Stage::Compute),
            (p.pixel, Stage::Pixel),
        ] {
            if let Some(hash) = id {
                if !pack.has(hash, stage) {
                    return None;
                }
                has_draw |= stage != Stage::Compute;
            }
        }
    }
    has_draw.then_some(bytes)
}

pub fn inventory(input: &Path, to: &Path, old: Option<&Path>) -> Result<(), String> {
    let pack = Pack::open(input)?;
    let programs = pack.programs().count();
    if programs < 20_000
        || !pack.programs().any(|(_, s)| s == Stage::Pixel)
        || !pack.programs().any(|(_, s)| s == Stage::Mesh)
    {
        return Err("Incomplete renderer pack. Check the supported game files.".into());
    }
    let from = old.and_then(|path| prior(path, &pack));
    let (data, kind) = match from {
        Some(data) => (data, "local"),
        None => {
            let (data, n) = compute(pack.programs());
            if n == 0 {
                return Err("There are no compute shaders in this pack.".into());
            }
            (data, "compute")
        }
    };
    drop(pack);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(to)
        .map_err(|e| e.to_string())?;
    file.write_all(&data)
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    let (programs, pipelines) = kn_preflight::inspect(input, to)?;
    println!(
        "KN_INVENTORY kind={kind} programs={programs} pipelines={pipelines} title_started=false"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kn_windows_compute_catalog_is_a_real_native_list() {
        let (bytes, n) = compute(
            [
                (17, Stage::Pixel),
                (23, Stage::Compute),
                (41, Stage::Compute),
            ]
            .into_iter(),
        );
        let (rows, used) = created::list(&bytes).unwrap();
        assert_eq!((n, rows.len(), used), (2, 2, bytes.len()));
        assert_eq!(
            rows.iter().map(|p| p.compute).collect::<Vec<_>>(),
            [Some(23), Some(41)]
        );
        assert!(rows.iter().all(|p| p.graphics.is_none()));
    }

    #[test]
    fn kn_windows_empty_catalog_never_claims_a_draw() {
        let (bytes, n) = compute([(11, Stage::Vertex)].into_iter());
        assert_eq!(n, 0);
        assert_eq!(bytes, created::TAG);
    }
}
