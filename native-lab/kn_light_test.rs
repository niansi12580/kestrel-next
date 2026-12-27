// A road point was hidden by a car; the surrounding history is the deep
// shade at the car's rim. The current road is evenly lit. Compare on D3D12.
#[test]
#[ignore = "requires D3D12 and the local Windows SDK DXC"]
fn kn_uncovered_road_and_foliage() {
    let gpu = Gpu::get().expect("D3D12 test adapter");
    let new = ours().expect("new light resolve");
    let shared = include_str!("../../../../../../shaders/replace/view_heap_layout.hlsli");
    let nearby = include_str!("../../../../../../shaders/replace/light_nearby.hlsli");
    let program = include_str!("../../../../../../shaders/replace/34fb51b8a0312e82.compute.hlsl");
    const LEAF_GATE: &str = "if (surfaceClass == LEAVES) // KN_LEAF_HISTORY";
    assert_eq!(program.matches(LEAF_GATE).count(), 1);
    let before = program
        .replace(LEAF_GATE, "")
        .replace("#include \"view_heap_layout.hlsli\"", shared)
        .replace("#include \"light_nearby.hlsli\"", nearby);
    let old = compiled("cs_6_6", &format!("#define DARNER_PACK_TABLES\n{before}"))
        .expect("previous light resolve");
    // Check the actual GPU bytecode, as well as the two tabled reference
    // compiles. Never use a fallback pack from another installation.
    use super::super::desc::Stage;
    use super::super::pack::Pack;
    let pair = ["KN_LAB_PREVIOUS_PACK", "HUSTLER_TEST_PACK"].map(|key| {
        let path = std::path::PathBuf::from(std::env::var_os(key).expect(key));
        assert!(path.is_absolute());
        let pack = Pack::open(&path).unwrap();
        pack.program(0x34fb_51b8_a031_2e82, Stage::Compute)
            .unwrap()
            .code
            .to_vec()
    });
    assert_ne!(pair[0], pair[1]);
    for kind in [OTHER, 1, 2, LEAVES] {
        let s = Scene::of(
            SIZE,
            |_, _| Now {
                light: 1.,
                kind,
                ..NOW
            },
            |x, _| Before {
                kind,
                light: 0.1,
                away: if x / 2 == 10 { 20. } else { 10. },
                ..BEFORE
            },
        );
        let was = s.run(&gpu, &old, 1).0;
        let now = s.run(&gpu, &new, 1).0;
        let [installed, candidate] = pair.each_ref().map(|c| s.run(&gpu, c, 1).0);
        for (side, outputs, expected) in [
            ("previous", &installed, &was),
            ("candidate", &candidate, &now),
        ] {
            assert_eq!(outputs.len(), WRITTEN.len());
            for (index, (actual, reference)) in outputs.iter().zip(expected).enumerate() {
                assert!(
                    actual == reference,
                    "{side}: GPU pack differs on material {kind}, output {index}"
                );
            }
        }
        println!(
            "KN_ROAD_BINDINGS previous=true candidate=true kind={kind} outputs={}",
            candidate.len()
        );
        let (a, b) = (s.says(&was, [20, 10]), s.says(&now, [20, 10]));
        println!(
            "KN_ROAD_TEST kind={kind} before={:.5}/{} after={:.5}/{} valid_unchanged={} outputs={}",
            a.0,
            a.1,
            b.0,
            b.1,
            s.says(&was, [10, 10]) == s.says(&now, [10, 10]),
            now.len()
        );
        assert_eq!(s.says(&was, [10, 10]), s.says(&now, [10, 10]));
        if kind == LEAVES {
            assert_eq!(was, now, "the leaf stabilizer changed");
            assert_eq!(b.1, 8);
        } else {
            assert!(
                a.0 < 0.4 && a.1 >= 2,
                "fixture did not reproduce the old artefact"
            );
            about(b, 1., 1, "newly visible road");
        }
    }
    assert!(gpu.complaints().is_empty());
}
