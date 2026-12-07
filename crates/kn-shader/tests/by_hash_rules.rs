//! Rules by hash for single programs, read directly from their data files so
//! adding regression tests here does not change `larp_shader::SOURCES`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    WaveWide,
    LanePairs,
    ConsoleBranches,
    WaveWideMade,
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = include!("../src/emit/by_hash/whole.rs");
const STRIPPED_GONE: &[u64] = include!("../src/emit/by_hash/stripped_gone.rs");

#[test]
fn see_through_tiled_shadows_are_lane_pairs() {
    let programs: [(u64, &str); 3] = [
        (0xab54_55fc_6abb_804f, "CS_ShadowRenderTiledCascadesAlpha"),
        (0x31d7_0320_7b51_549a, "CS_ShadowRenderTiledMiscAlpha"),
        (0x1d44_a723_bdeb_bf27, "CS_ShadowRenderTiledMiscHairAlpha"),
    ];
    for (hash, name) in programs {
        let rule = WHOLE.iter().find(|e| e.0 == hash).map(|e| e.1);
        assert_eq!(rule, Some(Rule::LanePairs), "{name} ({hash:016x})");
        assert!(
            STRIPPED_GONE.contains(&hash),
            "{name} ({hash:016x}): its stripped form is not gone"
        );
    }
}
