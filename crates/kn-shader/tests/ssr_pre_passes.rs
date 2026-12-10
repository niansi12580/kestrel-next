//! The rules by hash of the screen-space reflections' ray pre-passes, read from
//! the data files as `emit::by_hash` reads them (`include!`).
//!
//! Here, not in `src/emit/by_hash.rs`: that file is among the translator's sources
//! (`kn_shader::SOURCES`), and a test added to it would change the key of every kept
//! translation. The data files are not.

const IDLE_LDS_READS: &[u64] = include!("../src/emit/by_hash/idle_lds_reads.rs");
const STRIPPED_GONE: &[u64] = include!("../src/emit/by_hash/stripped_gone.rs");

#[test]
fn ssr_ray_pre_passes_are_in_stripped_gone_and_idle_lds_reads() {
    let programs: [(u64, &str); 2] = [
        (0x7168dd781ca7efb9, "CS_RayPrePass_Opaque_SSR"),
        (0xd2b169b82f67ec5b, "CS_RayPrePass_Alpha"),
    ];
    for (hash, name) in programs {
        assert!(
            IDLE_LDS_READS.contains(&hash),
            "{name} ({hash:016x}) missing from idle_lds_reads.rs"
        );
        assert!(
            STRIPPED_GONE.contains(&hash),
            "{name} ({hash:016x}) missing from stripped_gone.rs"
        );
    }
}
