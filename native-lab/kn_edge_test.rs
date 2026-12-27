// Exercise the actual FSR 3.x library on synthetic camera motion and an
// analytic screen-space shading ramp. No injected corruption or title data.
#[test]
#[ignore = "requires a D3D12 card and local FSR 3.1.6"]
fn kn_edge_real_fsr_road() {
    let dir = PathBuf::from(std::env::var_os("DARNER_FSR_PATH").expect("local FSR folder"));
    let gpu = Gpu::get().expect("local D3D12 test adapter");
    let lib: &'static Library = Box::leak(Box::new(load(&dir).unwrap().0));
    let offered = versions(lib, &gpu.device, CREATE);
    assert!(offered.iter().any(|s| s == "3.1.6"));
    const SIZE: [u32; 2] = [1280, 720];
    const LEN: usize = 1280 * 720;
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let texture = |flags| generate::texture(&gpu.device, &plain(SIZE, format, flags)).unwrap();
    let copies = copies(&gpu, SIZE);
    let real = texture(D3D12_RESOURCE_FLAG_NONE);
    let into = [texture(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)];
    let s = Said {
        render: SIZE,
        vectors_size: SIZE,
        planes: PLANES,
        fov: DEGREES.to_radians(),
        ..generate::tests::SAID_LARGE
    };
    let made = Generation::of(
        lib,
        &gpu.device,
        For {
            size: SIZE,
            render: SIZE,
            format,
        },
        marks(&s, format, false),
    )
    .unwrap();
    let read = |tex: &ID3D12Resource| {
        let staging = committed(
            &gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            (LEN * 4) as u64,
            D3D12_RESOURCE_FLAG_NONE,
        );
        // SAFETY: full aligned RGBA8 readback with explicit state restoration.
        gpu.run(|l| unsafe {
            old(
                l,
                &[tex],
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            Gpu::records_rows(l, tex, &staging, format, SIZE, 5120, false);
            old(
                l,
                &[tex],
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COMMON,
            );
        });
        gpu.read_buffer(&staging, 0, (LEN * 4) as u64)
    };
    let mut ideal = vec![0u32; LEN];
    for (i, value) in ideal.iter_mut().enumerate() {
        let x = ((i % 1280) as f32 + 0.5) / 640. - 1.;
        let y = ((i / 1280) as f32 + 0.5) / 360. - 1.;
        let v = (196. - 55. * (x * x + y * y)).round() as u32;
        *value = 0xff000000 | v * 0x010101;
    }
    for step in [0., 0.8, 1.6, 2.4] {
        let mut motion = Vec::new();
        for n in 0..4 {
            let road = Road {
                at: [step * n as f32, step * (n as f32 - 1.)],
            };
            let [z, m, _] = road.gives(SIZE);
            motion = m;
            fill(&gpu, &copies.depth, DXGI_FORMAT_R32_FLOAT, SIZE, &z);
            fill(
                &gpu,
                &copies.vectors,
                DXGI_FORMAT_R16G16_FLOAT,
                SIZE,
                &motion,
            );
            fill(&gpu, &real, format, SIZE, &ideal);
            let (view, last) = (road.view(0), road.view(1));
            let inputs = Inputs {
                copies: copies.clone(),
                said: s,
                view: Some(view),
                consumed: Default::default(),
            };
            let work = Work {
                swap_chain: std::ptr::null_mut(),
                picture: &real,
                into: &into,
                inputs: &inputs,
                view: &view,
                earlier: Some(&last),
                milliseconds: 32.,
                reset: n == 0,
                bright: false,
            };
            // SAFETY: offscreen resources stay alive until the queue completes.
            gpu.run(|l| unsafe { made.record(l, &work).unwrap() });
        }
        let raw = read(&into[0]);
        let original = read(&real);
        super::super::super::kn_car::edge_test(&gpu, &s, &real, &copies.vectors, &into[0], None);
        let fixed = read(&into[0]);
        assert_eq!(original, read(&real));
        let unpack = |h: u32| {
            if h & 0x7fff == 0 {
                0.0
            } else {
                f32::from_bits(((h & 0x7fff) + 112 * 1024) << 13)
            }
        };
        let (mut cnt, mut before, mut after, mut changed, mut center) =
            (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut outliers = [0usize; 2];
        let mut absolute = [0u64; 2];
        for (i, m) in motion.iter().enumerate() {
            let (x, y) = (i % 1280, i / 1280);
            let edge = unpack(*m) * 0.5 >= x.min(1279 - x) as f32 + 0.5
                || unpack(*m >> 16) * 0.5 >= y.min(719 - y) as f32 + 0.5;
            let k = 4 * i;
            for (n, v) in [raw[k], fixed[k]].into_iter().enumerate() {
                let delta = v.abs_diff(original[k]);
                outliers[n] += usize::from(delta > 10);
                absolute[n] += u64::from(delta);
            }
            assert_eq!(raw[k + 3], fixed[k + 3]);
            if raw[k] != fixed[k] {
                changed += 1;
                center += u64::from((320..960).contains(&x) && (180..540).contains(&y));
            }
            if edge {
                cnt += 1;
                before += u64::from(raw[k].abs_diff(original[k]));
                after += u64::from(fixed[k].abs_diff(original[k]));
            }
        }
        println!(
            "KN_EDGE_SDK provider={offered:?} step={step} outside={cnt} mean_error_before={:.3} after={:.3} center_changes={center} modified={changed} alpha_ok=true real_ok=true",
            before as f64 / cnt.max(1) as f64,
            after as f64 / cnt.max(1) as f64
        );
        assert_eq!(center, 0);
        println!(
            "KN_EDGE_ALL step={step} abs_mean={:.4}->{:.4} outliers={outliers:?}",
            absolute[0] as f64 / LEN as f64,
            absolute[1] as f64 / LEN as f64
        );
        if step == 0. {
            assert_eq!(changed, 0);
        } else {
            assert!(cnt > 1000 && after <= before && after < cnt);
            assert!(absolute[1] < absolute[0] && outliers[1] * 10 < outliers[0]);
        }
        // Isolate the occlusion *inside* the screen from the screen-edge
        // artifact. Reuse the very same generated frame with a real car ID.
        let at = Road::frame(0);
        let is_car = |x: usize, y: usize| {
            let (_, dist, road) = at.sees((x as f32 + 0.5) / 1280., (y as f32 + 0.5) / 720.);
            !road && dist == 5.
        };
        let mut cols = (0..1280).filter(|&x| is_car(x, 480));
        let mut rows = (0..720).filter(|&y| is_car(640, y));
        let silhouette = windows::Win32::Foundation::RECT {
            left: cols.next().unwrap() as i32,
            right: cols.next_back().unwrap() as i32 + 1,
            top: rows.next().unwrap() as i32,
            bottom: rows.next_back().unwrap() as i32 + 1,
        };
        let words: Vec<_> = raw
            .chunks_exact(4)
            .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            .collect();
        fill(&gpu, &into[0], format, SIZE, &words);
        super::super::super::kn_car::edge_test(
            &gpu,
            &s,
            &real,
            &copies.vectors,
            &into[0],
            Some(silhouette),
        );
        let masked = read(&into[0]);
        assert_eq!(original, read(&real));
        let mut after_mask = [0usize; 3];
        let mut max_error = [0u8; 3];
        let mut sum_error = [0u64; 3];
        for i in 0..LEN {
            let (x, y) = (i % 1280, i / 1280);
            let section = if is_car(x, y) {
                0
            } else if (416..864).contains(&x) && (420..625).contains(&y) {
                1
            } else {
                2
            };
            let k = i * 4;
            assert_eq!(masked[k + 3], raw[k + 3]);
            let d = masked[k].abs_diff(original[k]);
            sum_error[section] += u64::from(d);
            max_error[section] = max_error[section].max(d);
            after_mask[section] += usize::from(d > 10);
        }
        println!(
            "KN_EDGE_MASK step={step} outliers_body_road_other={after_mask:?} peak={max_error:?} abs_sum={sum_error:?}"
        );
        assert_eq!(
            after_mask, [0; 3],
            "large errors in the marked camera fixture"
        );
        assert_eq!(max_error[0], 0, "vehicle interior changed");
        if step == 0. {
            assert_eq!(raw, masked, "changed a stationary pixel");
        }
        if (step == 1.6 || step == 2.4)
            && let Some(folder) = std::env::var_os("KN_LAB_PREVIEW_DIR")
        {
            let base = PathBuf::from(folder);
            let prefix = if step == 1.6 { "edge" } else { "fast" };
            for (name, data) in [
                ("before", raw),
                ("after", fixed),
                ("target", original),
                ("masked", masked),
            ] {
                std::fs::write(base.join(format!("{prefix}-{name}.rgba")), data).unwrap();
            }
        }
    }
    let issues = gpu.complaints();
    assert!(issues.is_empty(), "{}", issues.join(" | "));
}
