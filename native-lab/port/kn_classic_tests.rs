//! Deliberately opt-in; these tests change the process-wide input state.
//! Run in a fresh process with KN_CLASSIC_INPUT=1 and an isolated profile.
use super::super::{
    A, B, DOWN, GameplayControls, KESTREL_KEYS, LEFT_SHOULDER, LEFT_STICK, RIGHT_SHOULDER,
    RIGHT_STICK, UP, UiMode, X, Y, eval_pad, parse,
};
use super::*;
use std::time::Duration;

fn keys(v: &[u8]) -> Keys {
    v.iter().copied().collect()
}
fn eval(
    b: &Bindings,
    v: &[u8],
    seat: Seat,
    phone: bool,
    radial: bool,
    cinematic: bool,
) -> PadState {
    let k = keys(v);
    let held = |x| key_held(k, x);
    let driving = matches!(seat, Seat::Driver | Seat::BoatDriver);
    let mut pad = eval_pad(
        b,
        held,
        k,
        seat,
        cinematic,
        phone || radial,
        UiMode::None,
        PadState::default(),
        0,
        [0., 0.],
        GameplayControls {
            phone,
            ..Default::default()
        },
    );
    // Aircraft keep Native's own flight controls, not the stand-in keys.
    if seat == Seat::None || driving {
        legacy(b, &held, driving, radial, false, phone, &mut pad);
    }
    pad
}
fn standard() -> Bindings {
    assert!(enabled());
    assert!(std::env::var("KN_VR").is_err());
    parse(KESTREL_KEYS).unwrap()
}
fn world() -> World {
    World {
        captured: true,
        paused: false,
        radial: false,
        phone: Phone::Away,
        seat: Seat::None,
        device: 0,
        scoped: false,
    }
}
fn mw(flags: usize, delta: i16) {
    packet(flags | ((delta as u16 as usize) << 16));
}

#[test]
fn kn_controls_prioritize_both_live_reel_axes() {
    let a = wheel_action(true, 0x4fd4_e558);
    let b = wheel_action(false, 0x95f2_f193);
    let y = wheel_action(false, 0x60c6_5eb4);
    assert_eq!([a, b, y], [1, 2, 4]);
    assert_eq!(target(a | y), reel::Target::Text);
    assert_eq!(target(b), reel::Target::Game);
    assert_eq!(target(a | b | y), reel::Target::Reel);
    assert_eq!(wheel_action(true, 0x60c6_5eb4), 0);
    assert_eq!(wheel_action(false, 0x4fd4_e558), 0);
    assert_eq!(target(0), reel::Target::Game);
}

#[test]
#[ignore]
fn kn_keyboard_desktop_v1() {
    let b = standard();
    let foot = |v: &[u8]| eval(&b, v, Seat::None, false, false, false);
    let car = |v: &[u8]| eval(&b, v, Seat::Driver, false, false, false);
    for (vk, bit) in [
        (b'R', X),
        (5, X),
        (b'X', B),
        (8, B),
        (32, A),
        (13, A),
        (b'F', Y),
        (b'Q', RIGHT_SHOULDER),
        (9, LEFT_SHOULDER),
        (0xa2, RIGHT_STICK),
        (4, RIGHT_STICK),
        (b'T', LEFT_STICK | RIGHT_STICK),
    ] {
        assert_eq!(foot(&[vk]).buttons, bit, "key {vk}");
    }
    assert_eq!(foot(b"E").buttons, RIGHT_SHOULDER);
    assert_eq!(
        (foot(b"C").right_trigger, foot(b"Z").left_trigger),
        (1., 1.)
    );
    assert_eq!(car(b"G").buttons, LEFT_STICK);
    assert_eq!(car(b"N").buttons, 0);
    assert_eq!(car(b"T").buttons, 0);
    assert_eq!(car(&[1]).buttons, RIGHT_SHOULDER);
    assert_eq!((car(&[1]).right_trigger, car(&[2]).left_trigger), (0., 0.));
    assert_eq!(
        eval(&b, &[0xa2], Seat::Driver, true, false, false).buttons,
        B
    );
    assert_eq!(
        eval(&b, &[9, b'Q'], Seat::Driver, false, true, false).buttons,
        LEFT_SHOULDER | RIGHT_SHOULDER
    );
    assert_eq!(eval(&b, b"T", Seat::None, false, true, false).buttons, 0);
    for shift in [0xa0, 0xa1] {
        for ctrl in [0xa2, 0xa3] {
            assert_eq!(foot(&[shift]).buttons, 0);
            assert_eq!(foot(&[shift, b'W']).buttons, LEFT_STICK);
            assert_eq!(foot(&[shift, ctrl]).buttons, LEFT_STICK | RIGHT_STICK);
            let v = [b'W', b'S', b'A', b'D', shift, ctrl, b'Q'];
            for mask in 0..128u32 {
                let press = |n: usize| mask & (1 << n) != 0;
                let selected: Vec<_> = v
                    .iter()
                    .enumerate()
                    .filter_map(|(i, k)| press(i).then_some(*k))
                    .collect();
                let state = car(&selected);
                let has = |n| u8::from(press(n)) as f32;
                assert_eq!(
                    (
                        state.right_trigger,
                        state.left_trigger,
                        state.left_x,
                        state.left_y
                    ),
                    (has(0), has(1), has(3) - has(2), has(4) - has(5)),
                    "driver {selected:?}"
                );
                assert_eq!(
                    state.buttons,
                    if press(6) { RIGHT_SHOULDER } else { 0 },
                    "driver {selected:?}"
                );
            }
        }
    }
    let custom = parse(
        &KESTREL_KEYS
            .replace("Horn = G", "Horn = N")
            .replace("Y = F", "Y = C")
            .replace("Focus = T", "Focus = E")
            .replace("RB = Q", "RB = Z"),
    )
    .unwrap();
    let p = eval(&custom, b"CEZ", Seat::None, false, false, false);
    assert_eq!(p.buttons, Y | LEFT_STICK | RIGHT_STICK | RIGHT_SHOULDER);
    assert_eq!((p.left_trigger, p.right_trigger), (0., 0.));
    assert_eq!(
        eval(&custom, b"G", Seat::Driver, false, false, false).buttons,
        0
    );
    assert_eq!(
        eval(&custom, b"N", Seat::Driver, false, false, false).buttons,
        LEFT_STICK
    );
    let fly = |v: &[u8]| eval(&b, v, Seat::AircraftPilot, false, false, false);
    let pitch = fly(&[b'W', 0xa0]);
    assert_eq!(
        (pitch.left_y, pitch.right_trigger, pitch.buttons),
        (1., 1., 0)
    );
    let pull = fly(&[b'S', 0xa2]);
    assert_eq!((pull.left_y, pull.left_trigger, pull.buttons), (-1., 1., 0));
    assert_eq!(fly(b"G").buttons, LEFT_STICK);
    assert_eq!((fly(b"Q").buttons, fly(b"E").buttons), (X, B));
    println!(
        "KN_CLASSIC_KEYS driver=512 reload=R+Mouse4 horn=G ctrl_phone=B focus=on-foot custom=ok"
    );
}

#[test]
#[ignore]
fn kn_pressure_wheel_v1() {
    let b = standard();
    let start = Instant::now();
    let tick = |ms, keys_| route(&b, keys_, 0, start + Duration::from_millis(ms), world());
    let f5 = keys(&[0x74]);
    let idle = Keys::default();
    cancel(0);
    assert!(!tick(0, f5).active);
    assert!(tick(100, idle).active);
    assert_eq!(levels(), Some([0, 0]));
    // Input has already gone up by the time these values are sampled.
    mw(2, 840);
    mw(1, 1560);
    for _ in 0..12 {
        mw(5, 30);
    }
    mw(0, -120);
    mw(3, 120);
    let full = PadState {
        left_trigger: 1.,
        right_trigger: 1.,
        left_x: 1.,
        ..PadState::default()
    };
    for i in 0..128 {
        let r = tick(150 + 8 * i, idle);
        assert!(r.selectors && r.active);
        assert_eq!((r.wheel, r.zoom_buttons), (0, 0));
        let p = r.apply(full);
        assert_eq!(
            (p.left_trigger, p.right_trigger, p.left_x),
            (0.35, 0.68, 1.)
        );
    }
    assert_eq!(levels(), Some([35, 68]));
    let r = route(&b, f5, 6, start + Duration::from_millis(1200), world());
    assert!(!r.active && r.selectors && levels().is_none());
    assert_eq!(super::super::SWALLOWED.load(Relaxed) & 6, 6);
    super::super::SWALLOWED.store(0, Relaxed);
    assert!(!tick(1220, idle).active);
    for (i, s) in [
        World {
            captured: false,
            ..world()
        },
        World {
            seat: Seat::Driver,
            ..world()
        },
        World {
            phone: Phone::Up,
            ..world()
        },
        World {
            device: 1,
            ..world()
        },
        World {
            paused: true,
            ..world()
        },
        World {
            radial: true,
            ..world()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let t = 1300 + i as u64 * 100;
        tick(t, f5);
        assert!(tick(t + 30, idle).active);
        assert!(!route(&b, idle, 0, start + Duration::from_millis(t + 40), s).active);
        assert!(levels().is_none());
    }
    let other = parse(&KESTREL_KEYS.replace("Focus = T", "Focus = F5")).unwrap();
    crate::actions::bind(|key| (key == "radio_wheel").then(|| "F5".to_owned()));
    assert!(assigned(&b, pressure::F5));
    crate::actions::bind(|_| None);
    assert!(!assigned(&b, pressure::F5));
    route(&other, f5, 0, start + Duration::from_millis(2350), world());
    assert!(
        !route(
            &other,
            idle,
            0,
            start + Duration::from_millis(2380),
            world()
        )
        .active
    );
    assert_eq!(
        eval(&other, &[0x74], Seat::None, false, false, false).buttons,
        LEFT_STICK | RIGHT_STICK
    );
    assert!(!tick(2400, f5).active);
    mw(0, -120);
    let p = tick(2430, f5);
    assert_eq!((p.wheel, p.apply(full).right_y), (0, -1.0));
    assert!(!tick(2460, idle).active);
    assert!(levels().is_none());
    for page in [
        "map",
        "frontend",
        "shop_menu",
        "sys_pause",
        "no_local_player",
    ] {
        assert!(!may_read(Some(page)));
    }
    let paused = World {
        paused: true,
        ..world()
    };
    assert!(may_read(Some("pause_menu")));
    f5_key(true);
    mw(0, 120);
    f5_key(false);
    let manual = route(&b, idle, 0, start + Duration::from_millis(2500), paused);
    assert_eq!((manual.wheel, manual.apply(full).right_y), (0, 1.));
    assert!(!manual.active);
    let up = route(&b, idle, 0, start + Duration::from_millis(2510), paused);
    assert_eq!((up.apply(full).right_y, hint()), (0., 0));
    cancel(0);
    println!("KN_PRESSURE held=35/68 polls=128 selector_exit=ok cancelled=6 F5_scroll=read");
}

#[test]
#[ignore]
fn kn_automatic_stick_wheel_v1() {
    let b = standard();
    use super::super::{Mouse, StickContext, control_seat, manual_stick_held};
    assert_eq!(
        control_seat(Seat::Driver, true, false, StickContext::Minigame),
        Seat::None
    );
    assert_eq!(
        control_seat(Seat::Driver, true, false, StickContext::Idle),
        Seat::Driver
    );
    assert!(!manual_stick_held(&b, false, |_| false));
    assert!(manual_stick_held(&b, false, |vk| vk == 0x12));
    assert!(!manual_stick_held(&b, false, |vk| [0x12, 0x09].contains(&vk)));
    let mut mouse = Mouse::default();
    mouse.update_positional_stick([30, -40], b.sensitivity);
    let initial = mouse.stick;
    assert!(initial[0] > 0. && initial[1] > initial[0]);
    mouse.update_positional_stick([0, 0], b.sensitivity);
    assert_eq!(mouse.stick, initial);
    let start = Instant::now();
    cancel(0);
    let at = |ms, s, v: &[u8]| route(&b, keys(v), 0, start + Duration::from_millis(ms), s);
    let p = PadState {
        right_x: 0.8,
        right_y: 0.1,
        ..PadState::default()
    };
    let no_alt = |r: &Routed| r.stick_mode(false, false, true, false);
    let ready = at(0, world(), &[]);
    assert_eq!(no_alt(&ready), 3);
    assert_eq!(ready.stick_mode(false, true, true, false), 2);
    assert_eq!(ready.stick_mode(true, false, true, false), 1);
    assert_eq!(ready.stick_mode(false, false, true, true), 0);
    assert_eq!(ready.stick_mode(false, false, false, false), 0);
    observe_actions(ROD_X | ROD_Y);
    let still = at(1, world(), &[]);
    assert_eq!(hint(), 1);
    assert_eq!(no_alt(&still), 3);
    mw(0, -120);
    let rod = at(10, world(), &[]);
    assert_eq!(no_alt(&rod), 0);
    assert_eq!(rod.wheel, 0);
    let rotating = at(55, world(), &[]).apply(p);
    assert!(rotating.right_x > 0.4 && rotating.right_y > 0.8);
    mw(0, 120);
    let stop = at(60, world(), &[]);
    assert_eq!(no_alt(&stop), 3);
    assert_eq!(stop.apply(p), p);
    mw(0, -120);
    assert_eq!(no_alt(&at(100, world(), &[])), 0);
    assert_eq!(no_alt(&at(251, world(), &[])), 3);
    mw(0, -120);
    let direct = at(270, world(), b"I");
    assert_eq!(direct.apply(p), p);
    assert_eq!(direct.wheel, 0);
    observe_actions(TEXT_Y);
    for _ in 0..4 {
        mw(0, -30);
    }
    let doc = at(302, world(), &[]);
    assert_eq!(hint(), 2);
    assert_eq!(
        (doc.apply(p).right_y, doc.apply(p).right_x, doc.wheel),
        (-1., 0.8, 0)
    );
    mw(0, 120);
    assert_eq!(at(318, world(), &[]).apply(p).right_y, 1.);
    assert_eq!(no_alt(&at(540, world(), &[])), 3);
    for s in [
        World {
            phone: Phone::Up,
            ..world()
        },
        World {
            radial: true,
            ..world()
        },
        World {
            seat: Seat::Driver,
            ..world()
        },
    ] {
        mw(0, -120);
        assert_eq!(at(550, s, &[]).wheel, -120);
    }
    observe_actions(0);
    mw(0, -120);
    let manual = at(600, world(), &[0xa4]);
    assert_eq!((manual.wheel, no_alt(&manual)), (0, 0));
    assert_eq!(no_alt(&at(620, world(), &[])), 3);
    let scoped = World {
        scoped: true,
        ..world()
    };
    mw(0, 120);
    let zoom = at(700, scoped, &[2]);
    assert_eq!((zoom.wheel, zoom.zoom_buttons), (0, UP));
    mw(0, -120);
    assert_eq!(at(740, scoped, &[2]).zoom_buttons, DOWN);
    mw(0, -120);
    let normal = at(760, world(), &[]);
    assert_eq!((normal.wheel, normal.zoom_buttons), (-120, 0));
    cancel(0);
    println!(
        "KN_CLASSIC_WHEEL auto_without_alt=3 wheel_only=0 release=3 reel=150ms reading=ok scope=ok"
    );
}

#[test]
#[ignore]
fn kn_aim_v1() {
    let _ = standard();
    let o = Options::read(|_| None);
    assert_eq!(
        (o.ads, o.scope, o.wheel_zoom, o.auto_us, o.steering),
        (0.6, 1., true, 1_500_000, None)
    );
    assert_eq!(gain((10, 20), (10, -10), false, false, o), [16., 14.]);
    let custom = Options::read(|k| {
        Some(
            match k {
                "aim_sensitivity" => "0.35",
                "scope_sensitivity" => "1.5",
                "vehicle_auto_center_delay" => "2.5",
                "scroll_scope_zoom" => "0",
                "smooth_steering" => "on",
                _ => return None,
            }
            .to_owned(),
        )
    });
    assert_eq!(gain((10, 20), (20, 20), false, false, custom), [17., 27.]);
    assert_eq!(gain((10, 20), (20, 20), true, false, custom), [22., 32.]);
    assert_eq!(gain((10, 20), (20, 20), false, true, custom), [45., 60.]);
    assert_eq!(
        (custom.auto_us, custom.steering, custom.wheel_zoom),
        (2_500_000, Some(120.), false)
    );
    assert_eq!(magnified_scale(1., Some(50.)), 1.);
    assert!(magnified_scale(1., Some(5.)) < magnified_scale(1., Some(15.)));
    look_mode(true, Seat::None);
    raw_button(4);
    assert!(held_packet());
    raw_button(8);
    assert!(!held_packet());
    raw_button(4);
    cancel(0);
    assert!(!held_packet());
    println!("KN_CLASSIC_AIM free=1.0 ads=0.60 scope=independent driver=0.60");
}
