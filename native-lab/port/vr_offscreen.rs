//! Test-only headset sink. Never loads XR, a game image or a player profile.
use super::*;
use crate::render::testgpu::{Gpu, committed};
pub(in crate::render) fn enable() {
    assert!(enabled());
    assert!(std::env::var("KN_NATIVE_LAB").as_deref() == Ok("check"));
    assert!(!active() && held(&PREPARED).is_none() && !crate::story::requested());
    assert!(adapter().is_none());
    ACTIVE.store(true, Ordering::Release);
    SHOWING.store(true, Ordering::Release);
    set_live_mode_immersive(true);
    set_live_hud_panel(true);
    assert!(stereo() && interface_wanted());
}

pub(in crate::render) fn disable() {
    stopped();
    assert!(!receives() && held(&PUBLISHED).is_none() && held(&SLOTS).is_empty());
}

pub(in crate::render) fn last() -> Picture {
    held(&PUBLISHED).clone().expect("submitted frame")
}

pub(in crate::render) fn check(p: &Picture, n: u64, size: [u32; 2], depth: bool, bare: bool, interface: bool) {
    assert_eq!(p.serial, n);
    assert_eq!([p.width, p.height], size);
    assert_eq!(
        [
            p.depth.is_some(),
            p.frame.is_some(),
            p.bare.is_some(),
            p.interface.is_some()
        ],
        [depth, depth, bare, interface],
        "serial {n}"
    );
    if let Some(f) = p.frame {
        assert_eq!(f.render, size);
        assert!(f.near > 0. && f.far > f.near && f.fov.is_finite());
    }
}

fn pixels(g: &Gpu, t: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2]) -> Vec<[u8; 4]> {
    let pitch = size[0] * 4;
    assert_eq!(pitch % 256, 0);
    let len = (pitch * size[1]) as usize;
    let out = committed(
        &g.device,
        D3D12_HEAP_TYPE_READBACK,
        len as u64,
        D3D12_RESOURCE_FLAG_NONE,
    );
    g.copy_rows(t, &out, format, size, pitch, false);
    // SAFETY: copy_rows waited for its fence; the mapping has exactly len bytes.
    unsafe {
        let mut p = std::ptr::null_mut();
        out.Map(0, None, Some(&mut p)).unwrap();
        let v = std::slice::from_raw_parts(p.cast::<[u8; 4]>(), len / 4).to_vec();
        out.Unmap(0, None);
        v
    }
}

pub(in crate::render) fn verify_copies(g: &Gpu, p: &Picture, first: bool) {
    let fmt = DXGI_FORMAT_R8G8B8A8_UNORM;
    let size = [64, 32];
    let a = pixels(g, &p.texture, fmt, size);
    let b = pixels(g, p.bare.as_ref().unwrap(), fmt, size);
    let c = pixels(g, &p.interface.as_ref().unwrap().0, fmt, size);
    let z = pixels(g, &p.depth.as_ref().unwrap().texture, DXGI_FORMAT_R32_FLOAT, size);
    let r = if first { 255 } else { 95 };
    for i in 0..2048 {
        let col = if i % 64 < 32 { [r, 0, 0] } else { [0, 255, 0] };
        let corner = i % 64 < 12 && i / 64 < 7;
        assert_eq!(b[i][..3], col, "bare pixel {i}");
        assert_eq!(c[i], if corner { [0, 0, 255, 255] } else { [0; 4] }, "HUD {i}");
        assert_eq!(a[i][..3], if corner { [0, 0, 255] } else { col }, "colour {i}");
        assert_eq!(
            f32::from_le_bytes(z[i]),
            if first { 0.2 } else { 0.02 },
            "depth {i}"
        );
    }
}

pub(in crate::render) fn eyes(g: &Gpu, p: &Picture, near: bool) {
    let fmt = DXGI_FORMAT_R8G8B8A8_UNORM;
    let size = [512, 128];
    let out = native::texture(
        &g.device,
        &native::plain(size, fmt, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET),
    )
    .unwrap();
    let mut drawing = view::View::new(&g.device, &g.queue, fmt).unwrap();
    let (common, eyes) = screen_eyes(p, (256, 128), settings()).unwrap();
    drawing.draw(p, &common, &out, &eyes, 0, None).unwrap();
    drawing.idle();
    let px = pixels(g, &out, fmt, size);
    let row = &px[64 * 512..65 * 512];
    let boundary = |start: usize| row[start..start + 256].iter().position(|c| c[1] > c[0]).unwrap();
    let (a, b) = (boundary(0), boundary(256));
    assert!(
        a.abs_diff(b) > 1 && (a > b) == near,
        "near={near} left={a} right={b}"
    );
    if let Some(d) = std::env::var_os("KN_LAB_PREVIEW_DIR") {
        let k = if near { "near" } else { "far" };
        std::fs::write(
            PathBuf::from(d).join(format!("vr-eyes-{k}-512x128.rgba")),
            px.as_flattened(),
        )
        .unwrap();
    }
    println!(
        "KN_VR_EYES near={near} left_edge={a} right_edge={b} pixels={} valid_crossing=true",
        px.len()
    );
}

pub(in crate::render) fn depth_type(p: &Picture) -> DXGI_FORMAT {
    p.depth.as_ref().unwrap().view_format
}
pub(in crate::render) fn stall_count() -> u64 {
    DROPPED.load(Ordering::Relaxed)
}
pub(in crate::render) fn pool_size() -> usize {
    held(&SLOTS).len()
}
pub(in crate::render) fn check_4k(frame: u64, render: [u32; 2], panel: bool) {
    let p = last();
    assert_eq!(p.serial, frame);
    assert_eq!([p.width, p.height], [3840, 2160]);
    assert_eq!(p.frame.unwrap().render, render);
    assert_eq!(depth_type(&p), DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS);
    assert_eq!(p.bare.is_some(), panel);
    assert_eq!(p.interface.is_some(), panel);
    assert!(p.frame.unwrap().axes.is_some());
}

pub(in crate::render) fn eye_pair(first: &Picture, second: &Picture) {
    if !sixdof::alternating() {
        return;
    }
    let mut l = first.clone();
    let mut r = second.clone();
    l.frame.as_mut().unwrap().eye = Some(0);
    r.frame.as_mut().unwrap().eye = Some(1);
    published(Some(l));
    if sixdof::pairing() {
        assert!(held(&EYE_PICTURES)[0].is_none() && held(&PAIR_LEFT).is_some());
    }
    published(Some(r));
    let eyes = held(&EYE_PICTURES).clone();
    let (l, r) = (eyes[0].as_ref().unwrap(), eyes[1].as_ref().unwrap());
    assert_eq!(l.serial + 1, r.serial);
    assert_eq!(l.frame.unwrap().eye, Some(0));
    assert_eq!(r.frame.unwrap().eye, Some(1));
    published(Some(first.clone()));
    assert!(held(&EYE_PICTURES).iter().all(Option::is_none) && held(&PAIR_LEFT).is_none());
    println!(
        "KN_VR_PAIR stereo={:?} serial_gap=1 reset=clean",
        settings().stereo
    );
}

#[test]
#[ignore = "process-isolated synthetic room pose, no runtime"]
fn kn_vr_camera_roundtrip() {
    enable();
    let stereo = settings().stereo;
    assert_eq!(sixdof::alternating(), stereo != Stereo::Depth);
    let pose = xr::Posef {
        position: xr::Vector3f {
            x: 0.12,
            y: 1.67,
            z: -0.04,
        },
        ..xr::Posef::IDENTITY
    };
    head::seen(head::Head { pose });
    sixdof::set_anchor(Some([0., 1.6, 0.]));
    sixdof::set_eyes([[-0.032, 0., 0.], [0.032, 0., 0.]]);
    let eye = || {
        let pos = sixdof::camera_position([1., 0., 0.], [3., 5., 7.], [100., -250.]).unwrap();
        let world = [100. + pos[0], -250. + pos[1], pos[2]];
        let (by, w) = sixdof::applied(world);
        assert!(
            (pos[0] - 3. - by[0]).abs() < 1e-4 && (pos[1] - 5.04).abs() < 1e-4 && (pos[2] - 7.07).abs() < 1e-4
        );
        let said = native::Said {
            render: [64, 32],
            vectors_size: [64, 32],
            ..native::tests::SAID_SMALL
        };
        let f = stamp(said, Some(native::tests::view_with(world, 0.2, 900., 60., 2.))).unwrap();
        assert_eq!(f.eye, w);
        assert!(f.axes.is_some() && f.applied == by);
        (pos[0], w)
    };
    let (x0, l) = eye();
    // The ordinary stereo sequencer groups cameras less than 4 ms apart.
    std::thread::sleep(Duration::from_millis(6));
    let held_count = sixdof::frame_begun(100, 111);
    let (x1, r) = eye();
    let released = sixdof::frame_begun(111, 122);
    if stereo == Stereo::Depth {
        assert_eq!((l, r), (None, None));
        assert!((x0 - 3.12).abs() < 1e-4 && (x0 - x1).abs() < 1e-5);
    } else {
        assert_eq!((l, r), (Some(0), Some(1)));
        assert!((x1 - x0 - 0.064).abs() < 1e-4);
    }
    if stereo == Stereo::Pairs {
        assert_eq!((held_count, released), (Some(111), Some(100)));
        assert_eq!(sixdof::longest_step(0.066), 0.2);
    } else {
        assert_eq!((held_count, released), (None, None));
    }
    set_live_mode_immersive(false);
    assert!(sixdof::camera_position([1., 0., 0.], [3., 5., 7.], [100., -250.]).is_none());
    assert_eq!(sixdof::longest_step(0.066), 0.066);
    println!(
        "KN_VR_CAMERA stereo={stereo:?} eyes={l:?}/{r:?} baseline={:.3} look=0.12/0.07/-0.04 held={held_count:?} released={released:?}",
        x1 - x0
    );
    disable();
}

#[test]
#[ignore = "isolated, synthetic head and buttons; never launches OpenXR"]
fn kn_vr_pose_contract() {
    enable();
    set_live_head_look(true);
    let see = |a, b| {
        head::seen(head::Head {
            pose: xr::Posef {
                orientation: head::from_heading_pitch(a, b),
                ..xr::Posef::IDENTITY
            },
        })
    };
    see(0.0, 0.0);
    assert_eq!(take_head_look(1), Some((0., 0.)));
    see(0.12, -0.06);
    let (h, p) = take_head_look(1).unwrap();
    assert!((h - 0.12).abs() < 1e-4 && (p + 0.06).abs() < 1e-4, "{h} {p}");
    // A second camera gets the same turn in the same tick, not twice the angle.
    assert_eq!(take_head_look(2), Some((h, p)));
    set_live_head_look(false);
    assert!(take_head_look(1).is_none());
    set_live_head_look(true);
    assert!(!key_mode() && take_head_look(1).is_none());
    assert!(key_mode());
    assert_eq!(take_mode_key(), Some(true));
    assert_eq!(take_mode_key(), None);
    assert_eq!(settings().recenter_delay, 0.);
    request_recenter();
    assert!(RECENTER.swap(false, Ordering::AcqRel));
    assert!(!RECENTER.swap(false, Ordering::AcqRel));
    assert_eq!(f11_action(true, false, false, false, true), Some(F11::Recenter));
    assert_eq!(f11_action(true, false, true, false, true), Some(F11::Mode));
    assert_eq!(f11_action(true, false, false, true, true), Some(F11::Test));
    assert!(f11_action(true, true, false, false, true).is_none());
    assert!(f11_action(true, false, true, false, false).is_none());
    assert!(f11_action(false, false, true, false, true).is_none());
    disable();
    assert!(take_head_look(1).is_none());
    println!("KN_VR_POSE yaw={h:.3} pitch={p:.3} recenter=once held=ignored background=ignored ctrl_f11=ok");
}
