// A real FSR 3.1.6 context and native presentation loop, without a game.
// The window has no WS_VISIBLE and never receives focus.
#[cfg(test)]
#[test]
#[ignore = "run alone on the AMD test device with the local FSR SDK"]
fn kn_uhd_two_planes_and_vehicle_pipeline() {
    kn_run_uhd(false);
}

#[cfg(test)]
fn kn_run_uhd(latency: bool) {
    use super::super::{fsr, generate};
    use super::super::{kn_latency as al, reflex};
    crate::render::card().expect("the local render device");
    assert!(crate::engine::budget::kn_hud());
    let gpu = Gpu::get().expect("a D3D12 device");
    if latency {
        assert_eq!(al::vendor(), al::AMD);
        assert!(al::available() && !al::active());
        al::request(true);
    }
    fsr::install(&gpu.device);
    generate::ask_generator(Some(2));
    generate::ask(1);
    assert_eq!(generate::wanted().unwrap(), 1);
    const SIZE: [u32; 2] = [3840, 2160];
    const RENDER: [u32; 2] = [2224, 1248];
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(
        &gpu.device,
        gpu.queue.clone(),
        textures.clone(),
        Box::new(Never),
        hidden,
        |_| Vec::new(),
    )
    .unwrap();
    let make = |object: usize, size: [u32; 2], format, flags| {
        textures
            .of(
                object,
                &[
                    3,
                    0,
                    0,
                    0,
                    size[0],
                    0,
                    size[1],
                    1 | 1 << 16,
                    format,
                    1,
                    0,
                    0,
                    flags,
                    0,
                ],
            )
            .unwrap()
    };
    let (scene, ui) = (0x100usize, 0x200usize);
    let _held = [make(scene, SIZE, 28, 5), make(ui, SIZE, 28, 5)];
    let depth = make(0x300, RENDER, 20, 2);
    let vectors = make(0x400, RENDER, 34, 5);
    let planes = [plane(&scene, 0), plane(&ui, 0)];
    let clock = std::time::Instant::now();
    for n in 0..32u64 {
        if latency {
            reflex::a_tick(true);
            assert!(al::active());
            assert_eq!(reflex::now(), 0);
        }
        let mut frame = None;
        let said = generate::Said {
            render: RENDER,
            vectors_size: RENDER,
            ..generate::tests::SAID_LARGE
        };
        gpu.run(|l| frame = generate::copied(l, &depth, &vectors, said));
        let mut input = frame.unwrap();
        input.view = Some(generate::tests::view_at(n as f32 * 0.01));
        generate::recorded(1 << 40 | n, input);
        generate::ran(1 << 40 | n);
        // Simulate one frame where the game prematurely folded the HUD into the world:
        // no intermediate frame for it and none across the transition back.
        let count = if n == 17 { 1 } else { 2 };
        // SAFETY: synthetic buffers remain alive until all screen lists retire.
        unsafe { screen.show(count, planes.as_ptr()) };
        std::thread::sleep(std::time::Duration::from_millis(24));
    }
    let mut screen = lock(&screen.0);
    if latency {
        screen.catch_up().unwrap();
        let [ticks, ends, real, extra, failures] = al::totals();
        let to_dxgi = screen.chain.as_ref().unwrap().presents.get();
        println!(
            "KN_AL2_FSR ticks={ticks} render_end={ends} dxgi={to_dxgi} real={real} generated={extra} refused={failures}"
        );
        assert_eq!([ticks, ends, failures], [32, 32, 0]);
        assert_eq!(real + extra, to_dxgi);
        assert!(real >= 28 && extra >= 20 && extra <= screen.generated.made());
    }
    println!(
        "KN_UHD_PROBE shown={} overlay={} generated={} vehicle={} elapsed={:?} errors={:?}",
        screen.shown,
        screen.covered,
        screen.generated.made(),
        screen.generated.kn_resolved(),
        clock.elapsed(),
        screen.whys
    );
    assert!(screen.whys.is_empty(), "{:?}", screen.whys);
    assert_eq!(
        (screen.shown, screen.covered, screen.generated.made()),
        (32, 31, 29)
    );
    assert!(
        screen.generated.kn_resolved() >= 27,
        "vehicle postprocess never ran"
    );
    println!(
        "KN_UHD_COUNTERS delayed_samples={}",
        screen.generated.kn_samples()
    );
    assert!(
        screen.generated.kn_samples() > 0,
        "the counter readback did not retire"
    );
    let issues = gpu.complaints();
    assert!(issues.is_empty(), "{}", issues.join(" | "));
    if latency {
        drop(screen);
        al::shutdown();
        assert!(!al::available() && !al::active());
    }
}
