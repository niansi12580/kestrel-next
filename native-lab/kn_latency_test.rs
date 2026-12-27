// Process-isolated, synthetic D3D12 probes; no input events or title.
#[test]
#[ignore = "live Radeon driver, hidden DXGI swap chain, no frame generation"]
fn kn_amd_direct_presents() {
    use super::super::{generate, kn_latency as al, reflex};
    crate::render::card().expect("AMD D3D12 device");
    let gpu = Gpu::get().expect("D3D12 test device");
    assert_eq!(al::vendor(), al::AMD);
    assert!(al::available() && !al::active());
    generate::ask(0);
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
    let scene = 0x100usize;
    let _held = textures
        .of(
            scene,
            &[3, 0, 0, 0, 3840, 0, 2160, 1 | 1 << 16, 28, 1, 0, 0, 5, 0],
        )
        .unwrap();
    let planes = [plane(&scene, 0)];
    // Simulate repeated changes from F10. Off and preflight must do nothing.
    al::request(false);
    let mut requested = 0;
    for n in 0..72 {
        let on = matches!(n,4..=30|37..=63);
        if n == 4 || n == 31 || n == 37 || n == 64 {
            al::request(on);
        }
        reflex::a_tick(true);
        requested += u64::from(on);
        assert_eq!(al::active(), on);
        assert_eq!(al::totals(), [requested, 0, 0, 0, 0]);
        assert_eq!(reflex::now(), 0);
        // SAFETY: the one plane lives through the call and screen retains its texture.
        unsafe { screen.show(1, planes.as_ptr()) };
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    let s = lock(&screen.0);
    assert_eq!(s.shown, 72);
    assert!(s.whys.is_empty());
    assert_eq!(s.generated.made(), 0);
    assert_eq!(s.chain.as_ref().unwrap().presents.get(), 72);
    assert_eq!(al::totals(), [54, 0, 0, 0, 0]);
    assert!(gpu.complaints().is_empty());
    println!(
        "KN_AL2_DIRECT frames={} accepted_input={} markers=0 changes=4 active={} errors=0",
        s.shown,
        requested,
        al::active()
    );
    drop(s);
    al::shutdown();
    assert!(!al::available() && !al::active());
}

#[test]
#[ignore = "FSR 3.1.6 with live Radeon driver on hidden DXGI output"]
fn kn_amd_interpolated_presents() {
    kn_run_uhd(true);
}

#[test]
#[ignore = "real FSR, menu fallback and toggles on a private hidden swap chain"]
fn kn_amd_transitions() {
    use super::super::{fsr, generate, kn_latency as al, reflex};
    crate::render::card().unwrap();
    assert!(al::available());
    let gpu = Gpu::get().unwrap();
    fsr::install(&gpu.device);
    generate::ask_generator(Some(2));
    generate::ask(1);
    assert_eq!(generate::wanted().unwrap(), 1);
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
    let make = |i, f, k| {
        textures
            .of(
                i,
                &[3, 0, 0, 0, 1280, 0, 720, 1 | 1 << 16, f, 1, 0, 0, k, 0],
            )
            .unwrap()
    };
    let scene = 0x100usize;
    let _held = make(scene, 28, 5);
    let depth = make(0x300, 40, 2);
    let vectors = make(0x400, 34, 5);
    let planes = [plane(&scene, 0)];
    let mut inputs = 0;
    let mut ends = 0;
    let mut last = None;
    for n in 0..116u64 {
        let menu = (35..45).contains(&n);
        let enabled = !(58..78).contains(&n);
        if !menu {
            al::request(enabled);
            reflex::a_tick(true);
            inputs += u64::from(enabled);
            let mut frame = None;
            gpu.run(|l| frame = generate::copied(l, &depth, &vectors, generate::tests::SAID_LARGE));
            let mut input = frame.unwrap();
            input.view = Some(generate::tests::view_at(n as f32 * 0.02));
            generate::recorded(1 << 40 | n, input);
            generate::ran(1 << 40 | n);
        }
        assert_eq!(al::active(), enabled);
        // SAFETY: all inputs belong to this hidden test context.
        unsafe {
            screen.show(1, planes.as_ptr());
        }
        ends += u64::from(enabled);
        std::thread::sleep(std::time::Duration::from_millis(12));
        let totals = al::totals();
        assert_eq!(totals[0], inputs);
        assert_eq!(totals[1], ends);
        if !enabled && let Some(was) = last {
            assert_eq!(was, totals, "a disabled driver still gets markers");
        }
        last = (!enabled).then_some(totals);
    }
    let mut s = lock(&screen.0);
    s.catch_up().unwrap();
    assert_eq!(s.shown, 116);
    assert!(s.whys.is_empty());
    let [ticks, ends, real, extra, failures] = al::totals();
    println!(
        "KN_AL2_TRANSITION ticks={ticks} ends={ends} real={real} generated={extra} errors={failures} menu=10 disabled=20"
    );
    assert_eq!([ticks, ends, failures], [86, 96, 0]);
    assert!(real >= 85 && extra > 0 && extra < 100);
    drop(s);
    al::shutdown();
    assert!(gpu.complaints().is_empty());
}
