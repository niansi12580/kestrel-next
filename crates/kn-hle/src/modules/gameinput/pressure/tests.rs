use super::super::with_keys;
use super::*;

fn t(start: Instant, ms: u64) -> Instant {
    start + Duration::from_millis(ms)
}

fn tap(d: &mut Dial, start: Instant) {
    d.poll(start, true, true, false);
    d.poll(t(start, 80), false, true, false);
}

fn analog(d: &Dial) -> [f32; 2] {
    let full = PadState {
        left_trigger: 1.0,
        right_trigger: 1.0,
        left_x: 0.25,
        right_y: -0.5,
        buttons: super::super::A,
        ..PadState::default()
    };
    let pad = d.levels.unwrap().apply(full);
    assert_eq!(pad.buttons, full.buttons);
    assert_eq!((pad.left_x, pad.right_y), (0.25, -0.5));
    [pad.left_trigger, pad.right_trigger]
}

#[test]
fn pressure_buttons_are_selectors_not_digital_trigger_pulls() {
    let start = Instant::now();
    let mut d = Dial::default();
    tap(&mut d, start);
    assert_eq!(analog(&d), [0.0, 0.0]);
    // Both sides adjusted and released in one poll interval: the event
    // owns its side. Sampling the latest mouse state here would lose it.
    assert!(d.wheel(RIGHT, 7 * 120));
    assert!(d.wheel(LEFT, 14 * 120));
    assert!(d.wheel(LEFT | SHIFT, -2 * 120));
    assert_eq!(analog(&d), [0.35, 0.68]);
    for i in 1..=6000 {
        d.poll(t(start, 80 + i * 10), false, true, false);
        assert_eq!(analog(&d), [0.35, 0.68]);
    }
    assert!(d.wheel(LEFT | RIGHT, -240));
    assert!(d.wheel(0, 360));
    assert_eq!(analog(&d), [0.35, 0.68]);
    assert!(d.wheel(RIGHT, -120));
    assert_eq!(analog(&d), [0.30, 0.68]);
    tap(&mut d, t(start, 61000));
    assert_eq!(d.levels, None);
    assert!(!d.wheel(RIGHT, 120));
    tap(&mut d, t(start, 61500));
    assert_eq!(analog(&d), [0., 0.]);
}

#[test]
fn pressure_high_resolution_wheels_are_exact_with_no_backlog() {
    for (flags, side) in [(RIGHT, 0), (LEFT, 1)] {
        for delta in [1, 5, 10, 15, 20, 30, 40, 60, 120] {
            let mut a = Levels::default();
            for _ in 0..120 / delta {
                a.adjust(flags, delta);
            }
            assert_eq!(a.percent()[side], 5);
            assert_eq!(a.percent()[1 - side], 0);
            for _ in 0..120 / delta {
                a.adjust(flags | SHIFT, -delta);
            }
            assert_eq!(a.percent()[side], 4);
            a.adjust(flags, i16::MAX);
            assert_eq!(a.percent()[side], 100);
            a.adjust(flags, -120);
            assert_eq!(a.percent()[side], 95);
            a.adjust(flags, i16::MIN);
            assert_eq!(a.percent()[side], 0);
            a.adjust(flags | SHIFT, 120);
            assert_eq!(a.percent()[side], 1);
        }
    }
}

#[test]
fn pressure_tap_is_distinct_from_long_hold_scroll_custom_binding_and_repeat() {
    let start = Instant::now();
    for (held, allowed, wheel, pending, expected) in [
        (12, true, false, false, true),
        (349, true, false, false, true),
        (351, true, false, false, false),
        (2000, true, false, false, false),
        (40, true, true, false, false),
        (40, true, false, true, false),
        (40, false, false, false, false),
    ] {
        let mut d = Dial::default();
        d.poll(start, true, allowed, false);
        d.poll(t(start, 3), true, allowed, false);
        if wheel {
            assert!(!d.wheel(LEFT, 120));
        }
        d.poll(t(start, held), false, true, pending);
        assert_eq!(
            d.levels.is_some(),
            expected,
            "{held}ms, {allowed}, {wheel}, {pending}"
        );
    }
    let mut d = Dial::default();
    d.poll(start, true, true, false);
    d.poll(t(start, 32), true, false, false);
    d.poll(t(start, 50), true, true, false);
    d.poll(t(start, 82), false, true, false);
    assert!(d.levels.is_none());
}

#[test]
fn pressure_exit_on_context_loss_will_not_restore_latched_values() {
    let start = Instant::now();
    let mut d = Dial::default();
    tap(&mut d, start);
    d.wheel(RIGHT, 1200);
    d.wheel(LEFT, 1200);
    d.poll(t(start, 110), false, false, false);
    assert!(d.levels.is_none());
    d.poll(t(start, 120), false, true, false);
    assert!(d.levels.is_none());
    assert!(!d.wheel(0, 120));
    tap(&mut d, t(start, 150));
    d.poll(t(start, 270), true, true, false);
    assert_eq!(d.levels, None);
    d.poll(t(start, 280), true, true, false);
    d.poll(t(start, 290), false, true, false);
    assert_eq!(d.levels, None);
    for key in [0x08, 0x09, 0x1b, 0xa4, 0xa5, b'X'] {
        assert!(cancel_key(&[KeyState {
            virtual_key: key,
            ..Default::default()
        }]));
    }
    for key in [F5, 0xa0, 0xa1, b'W', b'I'] {
        assert!(!cancel_key(&[KeyState {
            virtual_key: key,
            ..Default::default()
        }]));
    }
}

#[test]
fn pressure_does_not_replace_a_live_analog_pad() {
    let mut pads = [None; PADS];
    let typed = Levels([3600, 9000]).apply(PadState::default());
    assert!(!pad_takeover(&pads));
    let idle = PadState::default();
    pads[0] = Some(idle);
    assert!(!pad_takeover(&pads));
    let mixed = with_keys(idle, &typed);
    assert_eq!((mixed.left_trigger, mixed.right_trigger), (0.30, 0.75));
    for p in [
        PadState {
            left_trigger: 0.35,
            ..idle
        },
        PadState {
            right_trigger: 0.50,
            ..idle
        },
        PadState { buttons: B, ..idle },
        PadState {
            buttons: MENU,
            ..idle
        },
    ] {
        pads[PADS - 1] = Some(p);
        assert!(pad_takeover(&pads));
        assert_eq!(with_keys(p, &PadState::default()), p);
    }
}

#[test]
fn pressure_all_percentages_and_both_trigger_ends_are_reachable() {
    for left in 0..=100 {
        for right in 0..=100 {
            let mut dial = Dial {
                levels: Some(Levels::default()),
                ..Dial::default()
            };
            dial.wheel(RIGHT | SHIFT, left * 120);
            dial.wheel(LEFT | SHIFT, right * 120);
            assert_eq!(dial.levels.unwrap().percent(), [left as u8, right as u8]);
            assert_eq!(
                analog(&dial),
                [f32::from(left) / 100., f32::from(right) / 100.]
            );
        }
    }
}
