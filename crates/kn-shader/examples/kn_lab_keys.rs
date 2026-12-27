//! Private lab helper: print only v0.30.2 shader cache keys for a single
//! adapter. Does not load any title code, create a device or write to cache.
//! Keep in step with kn_gpu::shader_cache and check the manifest before use.
use kn_shader::emit;
use std::{
    io::{self, Write},
    path::PathBuf,
};
fn host_values(hash: &mut blake3::Hasher) {
    hash.update(b"kestrel-next-shader-abi-v1");
    hash.update(&emit::loop_limit().to_le_bytes());
    hash.update(&emit::view_heap_limit().to_le_bytes());
    hash.update(&emit::view_title_limit().to_le_bytes());
    hash.update(&[
        u8::from(emit::host_uses_wave32()),
        u8::from(emit::bvh_fences_enabled()),
        u8::from(emit::heap_first_lane()),
    ]);
    hash.update(&emit::host_float_bits().to_le_bytes());
    hash.update(&[u8::from(emit::host_nvidia())]);
    hash.update(&emit::host_max_wave().to_le_bytes());
    for program in emit::heap_nonuniform_programs() {
        hash.update(&program.to_le_bytes());
    }
    for name in kn_shader::SWITCHES {
        hash.update(name.as_bytes());
        hash.update(b"=");
        if let Some(value) = std::env::var_os(name) {
            hash.update(value.as_encoded_bytes());
        }
        hash.update(&[0]);
    }
    if let Some(value) = emit::no_live_quads_key() {
        hash.update(b"LARP_NO_LIVE_QUADS=");
        hash.update(value.as_bytes());
        hash.update(&[0]);
    }
    hash.update(&emit::shader_opt().to_le_bytes());
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let at = PathBuf::from(args.next().ok_or("expected isolated control cache")?);
    let profile = args.next().ok_or("expected adapter profile")?;
    let (amd, rdna2, wave, name) = match profile.to_str() {
        Some("amd") => (true, false, 64, "amd-wave64"),
        Some("amd-rdna2") => (true, true, 64, "rdna2-wave64"),
        Some("nvidia") => (false, false, 32, "other-wave32"),
        _ => return Err("not a supported Lab adapter".into()),
    };
    let learned =
        std::fs::read_to_string(at.join("shaders/no-live-quads-learned.txt")).unwrap_or_default();
    emit::set_learned_no_live_quads(
        learned
            .lines()
            .filter_map(|s| u64::from_str_radix(s.trim(), 16).ok())
            .collect(),
    );
    emit::set_host_amd(amd);
    emit::set_host_nvidia(!amd);
    emit::set_host_rdna2(rdna2);
    emit::set_host_max_wave(wave);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(1_000_000 - 2 - (1 << 17) - (1 << 18));
    let mut signature = blake3::Hasher::new();
    host_values(&mut signature);
    let m = emit::key::manifest();
    let expected = m
        .profiles
        .iter()
        .find(|p| p.name == name)
        .ok_or("no host profile")?;
    let revisions = emit::key::revisions_digest();
    if m.sources != kn_shader::SOURCES
        || expected.signature != signature.finalize().to_hex().as_str()
        || expected.revisions != revisions
    {
        return Err("host or shader revision mismatch; skipping control cache seed".into());
    }
    let mut build = blake3::Hasher::new();
    build.update(b"translator by revisions\0");
    build.update(revisions.as_bytes());
    host_values(&mut build);
    let key = build.finalize();
    let data = std::fs::read(at.join("pipelines/created-shaders.bin"))?;
    let mut rest = data
        .strip_prefix(b"VICPSHD1")
        .ok_or("invalid shader index")?;
    let mut handle = io::BufWriter::new(io::stdout().lock());
    let mut n = 0;
    while !rest.is_empty() {
        let (bytes, tail) = rest.split_first_chunk::<4>().ok_or("truncated size")?;
        let (c, after) = tail
            .split_at_checked(u32::from_le_bytes(*bytes) as usize)
            .ok_or("short record")?;
        rest = after;
        let mask = emit::rules_for(c);
        let mode = [
            u8::from(emit::host_uses_wave32()),
            u8::from(emit::differs_by_diagnostics(c)),
        ];
        let learned = [u8::from(emit::learned_takes(c))];
        for id in ["shader.dxil", "shader-quad-mask.dxil"] {
            let mut h = blake3::Hasher::new();
            h.update(id.as_bytes())
                .update(&[0])
                .update(&2u32.to_le_bytes());
            h.update(key.as_bytes())
                .update(&mode)
                .update(&mask)
                .update(&learned)
                .update(c);
            writeln!(handle, "{}", h.finalize().to_hex())?;
        }
        n += 1;
    }
    handle.flush()?;
    eprintln!("Control: {n} containers; {name} verified against manifest");
    Ok(())
}
