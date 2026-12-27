#[cfg(test)]
#[test]
#[ignore = "process-isolated Native D3D12 present path, hidden window, synthetic planes"]
fn kn_vr_present_queue() {
    use super::super::{generate, kn_latency as al, reflex, vr, vr::offscreen as xr};
    let gpu = Gpu::get().expect("D3D12 12.1");
    assert!(crate::kn_vr_requested());
    assert!(crate::engine::budget::kn_hud());
    xr::enable();
    generate::ask_generator(Some(2));
    generate::ask(1);
    al::request(true);
    reflex::set(Some(2.));
    assert_eq!(generate::wanted(), Ok(0));
    assert!(!al::requested() && !al::active() && reflex::now() == 0);
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let every = Every::default();
    let screen = Screen::new(
        &gpu.device,
        gpu.queue.clone(),
        textures.clone(),
        Box::new(every.clone()),
        hidden,
        |_| Vec::new(),
    )
    .unwrap();
    let (scene, over, large) = (0x100usize, 0x200usize, 0x300usize);
    let size = [64, 32];
    let pattern = |r: u32| move |x: u32, _: u32| if x < 32 { 0xff00_0000 | r } else { 0xff00_ff00 };
    let world = texture(&gpu, &textures, scene, size, 28, pattern(255));
    let _hud = texture(&gpu, &textures, over, size, 28, |x, y| {
        if x < 12 && y < 7 { 0xffff_0000 } else { 0 }
    });
    let _ten = texture(&gpu, &textures, large, [32, 24], 24, |_, _| 0xffff_ffff);
    let depth = texture(&gpu, &textures, 0x400, size, 41, |_, _| 0.2f32.to_bits());
    let vectors = texture(&gpu, &textures, 0x500, size, 34, |_, _| 0);
    let ds = textures
        .of(0x600, &[3, 0, 0, 0, 64, 0, 32, 1 | 1 << 16, 20, 1, 0, 0, 2, 0])
        .unwrap();
    let dispatch = |n: u64, d: &Tex| {
        let mut f = None;
        let said = generate::Said {
            render: size,
            vectors_size: size,
            reset: n == 1,
            ..generate::tests::SAID_SMALL
        };
        gpu.run(|l| f = generate::copied(l, d, &vectors, said));
        let mut input = f.expect("VR reads depth even when there is no frame generation");
        assert!(input.kn_frame.is_some());
        input.view = Some(generate::tests::view_at(n as f32 * 0.01));
        input.kn_frame = vr::stamp(said, input.view);
        generate::recorded(n, input);
    };
    let show = |p: &[Plane]| {
        // SAFETY: resources and plane descriptors live for the call.
        unsafe {
            screen.show(p.len() as u32, p.as_ptr());
        }
        let state = lock(&screen.0);
        assert!(state.whys.is_empty(), "{:?}", state.whys);
    };
    let both = || show(&[plane(&scene, 0), plane(&over, 0)]);
    dispatch(1, &depth);
    generate::ran(1);
    both();
    let first = xr::last();
    xr::check(&first, 1, size, true, true, true);
    xr::verify_copies(&gpu, &first, true);
    xr::eyes(&gpu, &first, true);
    fill(&gpu, &world.resource, size, 28, pattern(95));
    fill(&gpu, &depth.resource, size, 41, |_, _| 0.02f32.to_bits());
    dispatch(2, &depth);
    // An unrelated list ran: neither an unsubmitted depth nor last
    // frame's depth is allowed in this menu picture.
    generate::ran(99);
    both();
    xr::check(&xr::last(), 2, size, false, false, false);
    generate::ran(2);
    both();
    let far = xr::last();
    xr::check(&far, 3, size, true, true, true);
    xr::verify_copies(&gpu, &far, false);
    xr::eyes(&gpu, &far, false);
    xr::verify_copies(&gpu, &first, true);
    vr::set_live_hud_panel(false);
    dispatch(4, &ds);
    generate::ran(4);
    both();
    xr::check(&xr::last(), 4, size, true, true, false);
    assert_eq!(xr::depth_type(&xr::last()), DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS);
    vr::set_live_hud_panel(true);
    // Change the swapchain size and format while the reader still holds
    // both old frames. No copy may retain a DXGI back buffer.
    show(&[plane(&large, 0)]);
    xr::check(&xr::last(), 5, [32, 24], false, false, false);
    for n in 6..=28u64 {
        dispatch(n, &depth);
        generate::ran(n);
        if n % 4 == 0 {
            show(&[plane(&scene, 0)]);
        } else {
            both();
        }
        xr::check(&xr::last(), n, size, true, n % 4 != 0, n % 4 != 0);
    }
    xr::verify_copies(&gpu, &first, true);
    xr::verify_copies(&gpu, &far, false);
    assert!(xr::pool_size() <= 4 && xr::stall_count() == 0);
    let total = lock(&every.0).len();
    assert_eq!(total, 28);
    let mut state = lock(&screen.0);
    state.settle().unwrap();
    assert_eq!(state.generated.made(), 0);
    assert!(state.front.is_none() && state.whys.is_empty());
    drop(state);
    let issues = gpu.complaints();
    assert!(issues.is_empty(), "{}", issues.join(" | "));
    println!(
        "KN_VR_PRESENT real={total} generated=0 depth=R32+D32S8 hud=separate switch_10bit=true menu=flat old_pixels_immutable=true slots={} misses={} issues={} debug={}",
        xr::pool_size(),
        xr::stall_count(),
        issues.len(),
        gpu.device.cast::<ID3D12InfoQueue>().is_ok()
    );
    xr::eye_pair(&first, &far);
    for flat in [false, true] {
        vr::xr_mock::exercise(&gpu, &first, flat);
        let messages = gpu.complaints();
        assert!(messages.is_empty(), "{}", messages.join(" | "));
    }
    xr::disable();
}

#[cfg(test)]
#[test]
#[ignore = "4K synthetic planes on the local hardware, no game or runtime"]
fn kn_vr_present_uhd() {
    use super::super::{generate, vr::offscreen as xr};
    let gpu = Gpu::get().expect("D3D12");
    xr::enable();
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
    let make = |id: usize, wh: [u32; 2], fmt, flags| {
        textures
            .of(
                id,
                &[3, 0, 0, 0, wh[0], 0, wh[1], 1 | 1 << 16, fmt, 1, 0, 0, flags, 0],
            )
            .unwrap()
    };
    let (scene, hud) = (0x1100usize, 0x1200usize);
    let canvas = [3840, 2160];
    let render = [2224, 1248];
    let _colour = make(scene, canvas, 28, 5);
    let _overlay = make(hud, canvas, 28, 5);
    let depth = make(0x1300, render, 20, 2);
    let vectors = make(0x1400, render, 34, 5);
    let planes = [plane(&scene, 0), plane(&hud, 0)];
    let said = generate::Said {
        render,
        vectors_size: render,
        ..generate::tests::SAID_LARGE
    };
    for n in 1..=8u64 {
        let mut inputs = None;
        gpu.run(|list| inputs = generate::copied(list, &depth, &vectors, said));
        let mut input = inputs.unwrap();
        input.view = Some(generate::tests::view_at(n as f32));
        input.kn_frame = super::super::vr::stamp(said, input.view);
        generate::recorded(n, input);
        generate::ran(n);
        let panel = n != 4;
        // SAFETY: the frame holds all planes and their live textures.
        unsafe { screen.show(if panel { 2 } else { 1 }, planes.as_ptr()) }
        xr::check_4k(n, render, panel);
    }
    let mut state = lock(&screen.0);
    state.settle().unwrap();
    assert!(state.whys.is_empty() && state.front.is_none() && state.generated.made() == 0);
    let issues = gpu.complaints();
    assert!(issues.is_empty(), "{}", issues.join(" | "));
    assert!(xr::pool_size() <= 2 && xr::stall_count() == 0);
    println!(
        "KN_VR_UHD output=3840x2160 render=2224x1248 real={} separate={} fg=0 pool={} issues=0",
        state.shown,
        state.covered,
        xr::pool_size()
    );
    xr::disable();
}
