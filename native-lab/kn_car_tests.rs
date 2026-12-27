use super::*;
use crate::render::generate::tests::SAID_LARGE;
use crate::render::testgpu::{Gpu, committed};
use windows::Win32::Foundation::RECT;

#[test]
#[ignore = "isolated D3D12 test matching the local 4K/FSR balanced profile"]
fn kn_rear_full_grid_reprojection() {
    let gpu = Gpu::get().expect("local D3D12 GPU");
    const R: [u32; 2] = [2224, 1248];
    const D: [u32; 2] = [3840, 2160];
    let mut car = Car::new(
        &gpu.device,
        For {
            size: D,
            render: R,
            format: RGBA,
        },
    )
    .unwrap();
    let create = |size, format, flags| {
        generate::texture(&gpu.device, &generate::plain(size, format, flags)).unwrap()
    };
    let scene = create(D, RGBA, D3D12_RESOURCE_FLAG_NONE);
    let output = create(D, RGBA, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let vectors = create(R, VEC, D3D12_RESOURCE_FLAG_NONE);
    let depth = create(
        R,
        DXGI_FORMAT_R32G8X24_TYPELESS,
        D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    );
    let count = D[0] as usize * D[1] as usize;
    let staging = committed(
        &gpu.device,
        D3D12_HEAP_TYPE_DEFAULT,
        count as u64 * 4,
        D3D12_RESOURCE_FLAG_NONE,
    );
    let home = D3D12_RESOURCE_STATE_COMMON;
    let send = |t: &ID3D12Resource, fmt, size: [u32; 2], words: &[u32]| {
        let pitch = (size[0] * 4).div_ceil(256) * 256;
        assert_eq!(words.len() * 4, (pitch * size[1]) as usize);
        // SAFETY: aligned u32 backing remains alive for the synchronous upload.
        let bytes = unsafe {
            std::slice::from_raw_parts(words.as_ptr().cast(), std::mem::size_of_val(words))
        };
        gpu.write_buffer(&staging, 0, bytes);
        gpu.run(|l| unsafe {
            old(l, &[t], home, D3D12_RESOURCE_STATE_COPY_DEST);
            Gpu::records_rows(l, t, &staging, fmt, size, pitch, true);
            old(l, &[t], D3D12_RESOURCE_STATE_COPY_DEST, home);
        });
    };
    let read = |t: &ID3D12Resource| {
        // SAFETY: display rows are 256-byte aligned; GPU completion precedes reading.
        gpu.run(|l| unsafe {
            old(l, &[t], home, D3D12_RESOURCE_STATE_COPY_SOURCE);
            Gpu::records_rows(l, t, &staging, RGBA, D, D[0] * 4, false);
            old(l, &[t], D3D12_RESOURCE_STATE_COPY_SOURCE, home);
        });
        gpu.read_buffer(&staging, 0, (count * 4) as u64)
    };
    // SAFETY: both planes are private textures of this offscreen fixture.
    let dsv: ID3D12DescriptorHeap = unsafe {
        gpu.device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                NumDescriptors: 1,
                ..Default::default()
            })
    }
    .unwrap();
    let view = unsafe { dsv.GetCPUDescriptorHandleForHeapStart() };
    unsafe {
        gpu.device.CreateDepthStencilView(
            &depth,
            Some(&D3D12_DEPTH_STENCIL_VIEW_DESC {
                Format: DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
                ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
                ..Default::default()
            }),
            view,
        );
    }
    let s = Said {
        render: R,
        vectors_size: R,
        vectors_scale: [32., 112.],
        inverted: true,
        fov: 1.,
        ..SAID_LARGE
    };
    let draw =
        |data: &mut [u32], x: std::ops::Range<usize>, ys: std::ops::Range<usize>, val: u32| {
            for y in ys {
                let row = y * 3840;
                data[row + x.start..row + x.end].fill(val);
            }
        };
    let mut reference = vec![0xff909090u32; count];
    let mut made = reference.clone();
    let pitch = (R[0] as usize).div_ceil(64) * 64;
    let mut mv = vec![0xbc000000u32; pitch * R[1] as usize]; // y = -112 render px
    for (i, left) in [703usize, 735].into_iter().enumerate() {
        let rect = RECT {
            left: left as i32,
            top: 625,
            right: (left + 754) as i32,
            bottom: 1020,
        };
        gpu.run(|l| unsafe {
            old(l, &[&depth], home, D3D12_RESOURCE_STATE_DEPTH_WRITE);
            let flags = D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL;
            l.ClearDepthStencilView(view, flags, 0.01, 0, None);
            l.ClearDepthStencilView(view, flags, 0.20, 0x42, Some(&[rect]));
            old(l, &[&depth], D3D12_RESOURCE_STATE_DEPTH_WRITE, home);
        });
        mv.fill(0xbc000000);
        for y in 625..1020 {
            let x = y * pitch + left;
            mv[x..x + 754].fill(0x0000bc00); // x = -32 render px
        }
        // Screen exits: 192 render pixels horizontally, 112 vertically.
        // The center strip has vertical motion only.
        for row in mv.chunks_exact_mut(pitch) {
            row[..180].fill(0xbc004600);
            row[2044..2224].fill(0xbc00c600);
        }
        send(&vectors, VEC, R, &mv);
        reference.fill(0xff909090);
        let x = left * 3840 / 2224..(left + 754) * 3840 / 2224;
        draw(&mut reference, x.clone(), 1082..1765, 0xff305992);
        draw(&mut reference, x.clone(), 1660..1765, 0xff292929);
        draw(
            &mut reference,
            x,
            1765..1880,
            if i == 0 { 0xff101010 } else { 0xff212121 },
        );
        draw(&mut reference, 2280..2312, 1765..1880, 0xffdfdfdf);
        // A transverse dark marking is visible one half road-step below
        // its true interpolated position. It must survive the wake repair.
        if i == 1 {
            draw(&mut reference, 1980..2140, 1984..1994, 0xff848484);
        }
        send(&scene, RGBA, D, &reference);
        made.copy_from_slice(&reference);
        for band in [1390..1440, 1680..1740, 1790..1840] {
            draw(&mut made, 1520..2210, band, 0xffdcdcdc);
        }
        for x in [0..144, 3696..3840] {
            draw(&mut made, x, 900..1750, 0x64262626);
        }
        draw(&mut made, 450..3250, 2080..2160, 0x64262626);
        // Same shade on both samples. Only the right one has real support
        // on the moving asphalt. The other is a false dark wake.
        draw(&mut made, 1680..1880, 1888..1896, 0x64848484);
        draw(&mut made, 1980..2140, 1888..1896, 0x64848484);
        // Negative controls: an interior detail wholly inside both
        // exposures and one with vertical motion but no horizontal exit.
        draw(&mut made, 1830..1960, 380..440, 0x643d3d3d);
        draw(&mut made, 350..368, 1000..1050, 0x643d3d3d);
        send(&output, RGBA, D, &made);
        car.collect = i == 1;
        gpu.run(|l| car.draw(l, &s, &depth, &vectors, &scene, &output, i == 0));
    }
    let saved = read(&scene);
    let fixed = read(&output);
    let mut damaged = [0usize; 3];
    for (i, (xs, ys)) in [
        (0..144, 900..1750),
        (3696..3840, 900..1750),
        (450..3250, 2080..2160),
    ]
    .into_iter()
    .enumerate()
    {
        for y in ys {
            for x in xs.clone() {
                let at = 4 * (y * 3840 + x);
                damaged[i] += usize::from(fixed[at..at + 4] != [144, 144, 144, 100]);
            }
        }
    }
    for (xs, ys) in [(1830..1960, 380..440), (350..368, 1000..1050)] {
        for y in ys {
            for x in xs.clone() {
                let at = 4 * (y * 3840 + x);
                assert_eq!(
                    fixed[at..at + 4],
                    [61, 61, 61, 100],
                    "valid interpolation replaced"
                );
            }
        }
    }
    println!("KN_EDGE_GRID remaining={damaged:?} alpha_preserved=true interior_preserved=true");
    assert_eq!(damaged, [0; 3]);
    let mut wake = [0usize; 2];
    for y in 1888..1896 {
        for (j, (span, want)) in [(1680..1880, 144u8), (1980..2140, 132u8)]
            .into_iter()
            .enumerate()
        {
            for x in span {
                let at = 4 * (y * 3840 + x);
                wake[j] += usize::from(fixed[at..at + 3].iter().any(|v| v.abs_diff(want) > 1));
                assert_eq!(fixed[at + 3], 100);
            }
        }
    }
    println!(
        "KN_WAKE_GRID false_remaining={}/1600 real_marking_damaged={}/1280",
        wake[0], wake[1]
    );
    assert_eq!(wake, [0; 2]);
    let mut wrong = [0; 3];
    for (index, band) in [1390..1440, 1680..1740, 1790..1840].into_iter().enumerate() {
        for y in band {
            for x in 1520..2210 {
                let at = 4 * (y * 3840 + x);
                let expected = if index == 2 { 0x21 } else { saved[at] };
                if fixed[at].abs_diff(expected) > 18 {
                    wrong[index] += 1;
                }
            }
        }
    }
    let mut paint_damage = 0;
    for y in 1790..1840 {
        for x in 2280..2312 {
            if fixed[4 * (y * 3840 + x)] != 0xdf {
                paint_damage += 1;
            }
        }
    }
    // SAFETY: byte view of a live vector with exactly count elements.
    assert_eq!(saved, unsafe {
        std::slice::from_raw_parts(reference.as_ptr().cast::<u8>(), count * 4)
    });
    assert_eq!(fixed[..3840 * 128 * 4], saved[..3840 * 128 * 4]);
    println!(
        "KN_GRID_MATCH 2224x1248 -> 3840x2160 motion=-32/-112 measured=110400 remaining={wrong:?} road_damage={paint_damage}/1600 real_ok=true"
    );
    assert_eq!(paint_damage, 0, "damaged road stripe");
    assert_eq!(wrong, [0, 0, 0]);
    assert!(gpu.complaints().is_empty());
}

#[test]
fn the_observed_profile_fits_and_bad_inputs_do_not() {
    let of = For {
        size: [3840, 2160],
        format: RGBA,
        render: [2224, 1248],
    };
    let s = Said {
        render: of.render,
        vectors_size: of.render,
        fov: 1.0,
        ..SAID_LARGE
    };
    assert!(layout(of) && usable(&s, of));
    assert!(!layout(For {
        format: DXGI_FORMAT_R16G16B16A16_FLOAT,
        ..of
    }));
    assert!(!layout(For {
        size: [5120, 2160],
        ..of
    }));
    assert!(!usable(
        &Said {
            vectors_size: [0, 0],
            ..s
        },
        of
    ));
    assert!(!usable(
        &Said {
            vectors_scale: [1., f32::NAN],
            ..s
        },
        of
    ));
    assert!(!usable(&Said { fov: 0., ..s }, of));
}

#[test]
#[ignore = "requires D3D12 with RGBA8 typed UAV loads; run alone"]
fn a_false_road_stripe_on_the_bumper_is_removed_without_writing_real_frames() {
    let gpu = Gpu::get().expect("local GPU required");
    const SIZE: [u32; 2] = [256, 144];
    const PITCH: u32 = 4 * SIZE[0];
    const LEN: u64 = (PITCH * SIZE[1]) as u64;
    let of = For {
        size: SIZE,
        format: RGBA,
        render: SIZE,
    };
    let mut car = Car::new(&gpu.device, of).unwrap();
    let tex = |format, flags| {
        generate::texture(&gpu.device, &generate::plain(SIZE, format, flags)).unwrap()
    };
    let real = tex(RGBA, D3D12_RESOURCE_FLAG_NONE);
    let output = tex(RGBA, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let motion = tex(VEC, D3D12_RESOURCE_FLAG_NONE);
    let depth = tex(
        DXGI_FORMAT_R32G8X24_TYPELESS,
        D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    );
    let buffer = committed(
        &gpu.device,
        D3D12_HEAP_TYPE_DEFAULT,
        LEN,
        D3D12_RESOURCE_FLAG_NONE,
    );
    let home = D3D12_RESOURCE_STATE_COMMON;
    let write = |t: &ID3D12Resource, fmt, at: &dyn Fn(u32, u32) -> u32| {
        let bytes: Vec<u8> = (0..SIZE[1])
            .flat_map(|y| (0..SIZE[0]).flat_map(move |x| at(x, y).to_le_bytes()))
            .collect();
        gpu.write_buffer(&buffer, 0, &bytes);
        // SAFETY: texture, buffer and complete rows agree with the copy.
        gpu.run(|l| unsafe {
            old(l, &[t], home, D3D12_RESOURCE_STATE_COPY_DEST);
            Gpu::records_rows(l, t, &buffer, fmt, SIZE, PITCH, true);
            old(l, &[t], D3D12_RESOURCE_STATE_COPY_DEST, home);
        });
    };
    let read = |t: &ID3D12Resource| {
        // SAFETY: the read-back is of one full RGBA8 picture; run waits for completion.
        gpu.run(|l| unsafe {
            old(l, &[t], home, D3D12_RESOURCE_STATE_COPY_SOURCE);
            Gpu::records_rows(l, t, &buffer, RGBA, SIZE, PITCH, false);
            old(l, &[t], D3D12_RESOURCE_STATE_COPY_SOURCE, home);
        });
        gpu.read_buffer(&buffer, 0, LEN)
    };
    let clear_shape = |id: u8, offset: i32| {
        // SAFETY: both planes of a private D32S8 texture, no game involved.
        unsafe {
            let heap: ID3D12DescriptorHeap = gpu
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                    NumDescriptors: 1,
                    ..Default::default()
                })
                .unwrap();
            let view = heap.GetCPUDescriptorHandleForHeapStart();
            gpu.device.CreateDepthStencilView(
                &depth,
                Some(&D3D12_DEPTH_STENCIL_VIEW_DESC {
                    Format: DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
                    ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                }),
                view,
            );
            gpu.run(|l| {
                old(l, &[&depth], home, D3D12_RESOURCE_STATE_DEPTH_WRITE);
                let flags = D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL;
                l.ClearDepthStencilView(view, flags, 0.01, 0, None);
                let rect = RECT {
                    left: 84 + offset,
                    top: 76,
                    right: 172 + offset,
                    bottom: 118,
                };
                l.ClearDepthStencilView(view, flags, 0.20, id, Some(&[rect]));
                old(l, &[&depth], D3D12_RESOURCE_STATE_DEPTH_WRITE, home);
            });
        }
    };
    let clear = |vehicle: bool| clear_shape(if vehicle { 0x42 } else { 0x41 }, 0);
    let s = Said {
        render: SIZE,
        vectors_size: SIZE,
        vectors_scale: [1., 1.],
        inverted: true,
        fov: 1.,
        ..SAID_LARGE
    };
    let body = |x, y| (84..172).contains(&x) && (76..118).contains(&y);
    let scene = |x, y| {
        if body(x, y) {
            0xff22aaccu32
        } else {
            0xff222222
        }
    };
    let stripe = |x, y| {
        if (98..158).contains(&x) && (108..115).contains(&y) {
            0xffeeeeee
        } else {
            scene(x, y)
        }
    };
    let marked = |p: &[u8]| {
        (108..115)
            .flat_map(|y| (98..158).map(move |x| 4 * (256 * y + x)))
            .filter(|&i: &usize| p[i..i + 3] == [238, 238, 238])
            .count()
    };
    write(&real, RGBA, &scene);
    write(&motion, VEC, &|x, y| {
        if body(x, y) { 0 } else { 0xcc000000 }
    });
    write(&output, RGBA, &stripe);
    let start = read(&output);
    let original = read(&real);
    let frame =
        |car: &mut Car, reset| gpu.run(|l| car.draw(l, &s, &depth, &motion, &real, &output, reset));
    clear(true);
    frame(&mut car, true);
    assert_eq!(read(&output), start, "first frame must only prime history");
    frame(&mut car, false);
    let guarded = read(&output);
    println!(
        "Kestrel chase: artificial bumper stripe {} -> {}; unchanged native: {}; unrelated corner preserved: {}",
        marked(&start),
        marked(&guarded),
        original == read(&real),
        start[..4096] == guarded[..4096]
    );
    assert_eq!(marked(&start), 420);
    assert_eq!(marked(&guarded), 0, "the generated bumper was not repaired");
    assert_eq!(read(&real), original, "real image changed");
    assert_eq!(&guarded[..4096], &start[..4096]);
    clear(false);
    write(&output, RGBA, &stripe);
    frame(&mut car, true);
    frame(&mut car, false);
    assert_eq!(
        read(&output),
        start,
        "a pedestrian must not be selected as the car"
    );
    // Three adjacent displays: a bright afterimage on the trunk, on the lower
    // bumper and inside the contact shadow. An actual lane stripe passes under
    // the car at x=160..164. It must not be repainted as shadow. All reference
    // samples here are linear array coordinates, not visible game pixels.
    let mut test = |dx: i32, road: u32, role: u8| {
        let body_at = |x: u32, y: u32, shift: i32| {
            (84 + shift..172 + shift).contains(&(x as i32)) && (76..118).contains(&y)
        };
        let mono = |n: u32| 0xff000000u32 | n * 0x10101;
        let picture = |x: u32, y: u32, shift: i32, shade: u32| {
            if body_at(x, y, shift) {
                if (108..113).contains(&y) {
                    mono(40)
                } else {
                    mono(80)
                }
            } else if (84 + shift..172 + shift).contains(&(x as i32)) && (118..129).contains(&y) {
                if (160..164).contains(&x) {
                    mono(212)
                } else {
                    mono(shade)
                }
            } else {
                mono(144)
            }
        };
        let glitch = |x: u32, y: u32| {
            (100..156).contains(&x)
                && ((91..99).contains(&y) || (108..113).contains(&y) || (120..127).contains(&y))
        };
        let sample = |x, y| {
            if glitch(x, y) {
                mono(180)
            } else {
                picture(x, y, -dx / 2, 25)
            }
        };
        for pass in 0..3 {
            let shift = (pass - 2) * dx;
            clear_shape(role, shift);
            write(&real, RGBA, &|x, y| {
                picture(x, y, shift, if pass == 1 { 14 } else { 36 })
            });
            write(&motion, VEC, &|x, y| {
                if body_at(x, y, shift) {
                    if dx == 8 { 0x0000c800 } else { 0 }
                } else {
                    road
                }
            });
            write(&output, RGBA, &sample);
            let real_before = read(&real);
            car.collect = pass == 2;
            frame(&mut car, pass == 0);
            car.collect = false;
            assert_eq!(read(&real), real_before, "source frame was written");
        }
        let after = read(&output);
        // Read aggregate test counters only after the fixture's queue has retired.
        gpu.run(|l| unsafe {
            old(l, &[&car.bounds], home, D3D12_RESOURCE_STATE_COPY_SOURCE);
            Gpu::records_rows(l, &car.bounds, &buffer, UINT, [16, 1], 256, false);
            old(l, &[&car.bounds], D3D12_RESOURCE_STATE_COPY_SOURCE, home);
        });
        let data = gpu.read_buffer(&buffer, 0, 64);
        let stats: Vec<u32> = data
            .chunks_exact(4)
            .map(|a| u32::from_le_bytes(a.try_into().unwrap()))
            .collect();
        println!("KN_REAR_COUNTERS stencil={role:02x} counts={stats:?}");
        if role == 0x42 {
            assert!(stats[6] > 0 && stats[7] > 0 && stats[12] > 0 && stats[13] > 0);
        } else {
            assert_eq!(stats[6] + stats[7] + stats[12] + stats[13], 0);
        }
        let count = |ya: u32, yb: u32, threshold: u8| {
            (ya..yb)
                .flat_map(|y| (100..156).map(move |x| 4 * (256 * y + x) as usize))
                .filter(|&i| after[i] > threshold)
                .count()
        };
        let ghosts = [count(91, 99, 90), count(108, 113, 50), count(120, 127, 53)];
        let paint = (120..127)
            .flat_map(|y| (160..164).map(move |x| 4 * (256 * y + x) as usize))
            .filter(|&i| after[i] < 200)
            .count();
        let side = (0..144)
            .flat_map(|y| (0..24).map(move |x| 4 * (256 * y + x) as usize))
            .filter(|&i| after[i] != 144)
            .count();
        println!(
            "KN_REAR_TEST dx={dx} road={road:08x} stencil={role:02x} trunk={} bumper={} shadow={} paint_damage={paint} outside_damage={side}",
            ghosts[0], ghosts[1], ghosts[2]
        );
        (ghosts, paint, side)
    };
    let straight = test(0, 0xcc000000, 0x42); // road -16 px
    let corner = test(8, 0xce000000, 0x42); // body -8 px, road -24 px
    let slow = test(0, 0xc0000000, 0x42); // road -2 px
    let person = test(0, 0xcc000000, 0x41);
    let empty = test(0, 0xcc000000, 0);
    assert_eq!(person, ([448, 280, 392], 0, 0));
    assert_eq!(empty, person);
    for check in [straight, corner, slow] {
        assert_eq!(
            check,
            ([0, 0, 0], 0, 0),
            "rear or contact shadow still wrong"
        );
    }
    let issues = gpu.complaints();
    assert!(issues.is_empty(), "{}", issues.join(" | "));
}
