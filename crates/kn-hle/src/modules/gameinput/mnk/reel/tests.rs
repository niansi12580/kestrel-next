use super::*;

fn walking() -> Context {
    Context {
        captured_play: true,
        menu: false,
        seat: VehicleSeat::None,
        zoom: false,
        alt: false,
        read_held: false,
        direct_stick: false,
    }
}

#[test]
fn reader_matches_i_and_k_without_dpad_or_losing_zoom_and_hide_text() {
    use super::super::{DEFAULT_BINDINGS, KeyState, parse, stand_in_pad_with};
    let bindings = parse(DEFAULT_BINDINGS).unwrap();
    let pressed = |vk, scan| {
        let key = KeyState {
            virtual_key: vk,
            scan_code: scan,
            ..Default::default()
        };
        stand_in_pad_with(&[key], &bindings, false, VehicleSeat::None)
    };
    let mut pad = pressed(b'F', 0x21);
    assert_ne!(pad.buttons, 0);
    pad.right_trigger = 1.0; // LMB
    pad.left_trigger = 0.75;
    pad.left_x = 0.2;
    pad.left_y = -0.33;
    pad.right_x = 0.4;
    let mut r = Reel::default();
    for (us, raw, key, scan) in [(0, 120, b'I', 0x17), (10_000, -120, b'K', 0x25)] {
        let (hint, output) = r.route(us, raw, Target::Text, &walking());
        assert_eq!(hint, WheelHint::Read);
        assert_eq!(output.stick, None);
        assert_eq!(output.remaining_wheel(raw), 0);
        assert_eq!(output.remaining_wheel(-raw), 0); // ordinary invert does not affect text
        let y = pressed(key, scan).right_y;
        assert_eq!(y, raw.signum() as f32);
        assert_eq!(output.apply(pad), PadState { right_y: y, ..pad });
    }
    let (hint, idle) = r.route(90_000, 0, Target::Text, &walking());
    assert_eq!(hint, WheelHint::Read);
    assert_eq!(idle.apply(pad), pad);
}

#[test]
fn read_fallback_is_momentary_even_without_valid_actions() {
    let mut r = Reel::default();
    let f5 = Context {
        read_held: true,
        ..walking()
    };
    let (hint, down) = r.route(0, -240, Target::Game, &f5);
    assert_eq!(hint, WheelHint::Read);
    assert_eq!(down.vertical, Some(-1.0));
    assert_eq!(
        r.route(1_000, 0, Target::Game, &walking()),
        (WheelHint::Normal, Output::default())
    );
    assert_eq!(r.route(2_000, 0, Target::Game, &f5).1.vertical, None);
    assert_eq!(r.route(3_000, 120, Target::Game, &f5).1.vertical, Some(1.0));
    r.suspend();
    assert_eq!(r.route(4_000, 0, Target::Game, &f5).1.vertical, None);
    let game = r.route(5_000, -120, Target::Game, &walking()).1;
    assert_eq!(game.remaining_wheel(-120), -120);
    assert_eq!(game.remaining_wheel(120), 120);
}

#[test]
fn a_live_pad_or_direction_key_cancels_reading_instead_of_queueing() {
    let mut r = Reel::default();
    let direct = Context {
        direct_stick: true,
        ..walking()
    };
    for y in [-1.0, 0.43, 1.0] {
        let input = PadState {
            right_y: y,
            ..Default::default()
        };
        assert_eq!(
            r.route(0, -360, Target::Text, &walking()).1.vertical,
            Some(-1.0)
        );
        let (hint, out) = r.route(1_000, 120, Target::Text, &direct);
        assert_eq!(hint, WheelHint::Read);
        assert_eq!(out.apply(input), input);
        assert_eq!(out.remaining_wheel(120), 0);
        assert_eq!(r.route(2_000, 0, Target::Text, &walking()).1.vertical, None);
        r.suspend();
    }
}

#[test]
fn switching_document_fishing_and_game_clears_both_pulse_and_fraction() {
    let mut r = Reel::default();
    let f5 = Context {
        read_held: true,
        ..walking()
    };
    assert_eq!(
        r.route(0, -180, Target::Text, &walking()).1.vertical,
        Some(-1.0)
    );
    let (hint, out) = r.route(1_000, -120, Target::Reel, &f5);
    assert_eq!(hint, WheelHint::Reel);
    assert!(out.stick.is_some());
    assert_eq!(out.vertical, None);
    let (hint, out) = r.route(2_000, -60, Target::Text, &walking());
    assert_eq!(hint, WheelHint::Read);
    assert_eq!(out.vertical, None);
    assert_eq!(out.stick, None);
    assert_eq!(
        r.route(3_000, -60, Target::Text, &walking()).1.vertical,
        Some(-1.0)
    );
    assert_eq!(
        r.route(4_000, 120, Target::Game, &walking()),
        (WheelHint::Normal, Output::default())
    );
    assert_eq!(r.route(5_000, 0, Target::Reel, &walking()).1.stick, None);
    assert_eq!(r.route(6_000, 0, Target::Text, &walking()).1.vertical, None);
}

#[test]
fn ordinary_title_menus_need_explicit_assist_and_capture_still_wins() {
    let menu = Context {
        menu: true,
        ..walking()
    };
    assert!(!menu.eligible());
    let assist = Context {
        menu: true,
        read_held: true,
        ..walking()
    };
    assert!(assist.eligible());
    assert!(
        !(Context {
            captured_play: false,
            ..assist
        })
        .eligible()
    );
    assert!(
        !(Context {
            seat: VehicleSeat::Driver,
            ..assist
        })
        .eligible()
    );
    assert!(
        !(Context {
            zoom: true,
            ..assist
        })
        .eligible()
    );
}

#[test]
fn mixed_packets_brake_without_changing_the_normal_wheel_sum() {
    let packets = [-120, -60, 30, 15];
    let folded = packets.into_iter().fold(0, wheel_packet);
    assert_eq!(folded as i32, -135);
    assert_eq!((folded >> 32) as i32, 45);
    let first_down = wheel_packet(folded, -15);
    assert_eq!(first_down as i32, -150);
    assert_eq!((first_down >> 32) as i32, -15);
}

#[test]
fn actual_default_bindings_keep_rod_cast_and_both_mouse_triggers() {
    use super::super::{DEFAULT_BINDINGS, KeyState, parse, stand_in_pad_with};
    let b = parse(DEFAULT_BINDINGS).unwrap();
    for (vk, scan_code, expected) in [(b'A', 0x1e, -1.0), (b'D', 0x20, 1.0)] {
        let key = KeyState {
            virtual_key: vk,
            scan_code,
            ..KeyState::default()
        };
        let mut pad = stand_in_pad_with(&[key], &b, false, VehicleSeat::None);
        pad.left_trigger = 1.0;
        pad.right_trigger = 1.0;
        pad.right_x = -0.8; // old position must not leak into a vertical turn
        let mut r = Reel::default();
        let out = r.advance(0, -120, true, false, false);
        let result = out.apply(pad);
        assert_eq!((result.left_x, result.left_y), (expected, 0.0));
        assert_eq!((result.left_trigger, result.right_trigger), (1.0, 1.0));
        assert_eq!((result.right_x, result.right_y), (0.0, 1.0));
        assert_eq!(result.buttons, 0);
        assert_eq!(out.remaining_wheel(-120), 0);
        assert_eq!(r.advance(50_000, 0, false, false, false).apply(pad), pad);
    }
}

#[test]
fn scroll_down_traces_a_clockwise_circle_then_centres() {
    let mut w = Wind::default();
    let mut last = (0.0_f32, 1.0_f32);
    let mut degrees = 0.0;
    // Simulate a full turn at a realistic 40 FPS, independently sampling
    // the stick rather than relying on its internal phase counter.
    for i in 0..=24 {
        let now = i * 25_000;
        let next = w.step(now, if i % 6 == 0 { -120 } else { 0 }).unwrap();
        assert!((next.0.hypot(next.1) - 1.0).abs() < 0.00001);
        let angle = (next.0 * last.1 - last.0 * next.1)
            .atan2(last.0 * next.0 + last.1 * next.1)
            .to_degrees();
        assert!((-0.001..=15.001).contains(&angle));
        degrees += angle;
        last = next;
    }
    assert!((degrees - 360.0).abs() < 0.01);
    assert_eq!(w.step(750_000, 0), None);
    assert_eq!(w.step(950_000, 0), None);
}

#[test]
fn higher_cadence_adds_speed_not_tail_across_host_poll_rates() {
    fn turns(poll: u64, spacing: u64) -> f64 {
        let mut w = Wind::default();
        let mut next = 0;
        let mut turns = 0.0;
        for now in (0..=3_000_000).step_by(poll as usize) {
            let packet = if now < 2_400_000 && now >= next {
                next += spacing;
                -120
            } else {
                0
            };
            let old = w.turns;
            let stick = w.step(now, packet);
            let delta = (w.turns - old).rem_euclid(1.0);
            assert!(delta < 0.04);
            turns += delta;
            if now >= 2_550_000 {
                assert_eq!(stick, None);
            }
        }
        turns
    }
    for tick in [1_000, 4_000, 8_000] {
        let [slow, regular, fast, burst] =
            [300_000, 150_000, 100_000, 16_000].map(|s| turns(tick, s));
        for (actual, expected) in [(slow, 2.0), (regular, 4.0), (fast, 6.0)] {
            assert!((actual - expected).abs() < 0.00001, "{actual} / {expected}");
        }
        assert!(burst > fast && burst <= MAX_TURNS_PER_SECOND * 2.55);
    }
}

#[test]
fn partial_wheel_packets_match_full_detents_and_scroll_up_brakes() {
    let mut w = Wind::default();
    let mut coarse = Wind::default();
    for _ in 0..8 {
        w.step(50_000, -15);
    }
    coarse.step(50_000, -120);
    assert_eq!(w.step(130_000, 0), coarse.step(130_000, 0));
    assert_eq!(w.step(135_000, 1), None);
    assert_eq!(w.step(136_000, 0), None);
    assert_eq!(w.step(140_000, -120), Some((0.0, 1.0)));
    assert_eq!(w.step(400_000, 0), None); // hitch
}

#[test]
fn free_spin_has_bounded_speed_queue_and_no_late_replay() {
    let mut w = Wind::default();
    for i in 0..500_000 {
        w.step(i, i32::MIN);
        assert!(w.pulses.len() <= 151);
        assert!(w.rate() <= MAX_TURNS_PER_SECOND);
    }
    assert_eq!(w.step(650_000, 0), None);
    assert_eq!(w.units, 0);
}

#[test]
fn ordinary_and_inverted_game_scroll_are_unchanged_except_at_a_reel() {
    let mut r = Reel::default();
    for configured in [-120, 120] {
        let out = r.advance(10_000, -120, false, false, false);
        assert_eq!(out.remaining_wheel(configured), configured);
        assert_eq!(out.stick, None);
        let out = r.advance(20_000, -120, true, false, false);
        assert_eq!(out.remaining_wheel(configured), 0);
        assert!(out.stick.is_some());
        let up = r.advance(30_000, 120, true, false, false);
        assert_eq!(up.remaining_wheel(-configured), 0);
        assert_eq!(up.stick, None);
        let ordinary = r.advance(40_000, 0, false, false, false);
        assert_eq!(ordinary, Output::default());
    }
}

#[test]
fn manual_assist_is_momentary_and_does_not_take_alt_mouse_motion() {
    let mut r = Reel::default();
    assert_eq!(r.advance(0, 0, false, true, false), Output::default());
    assert_eq!(r.advance(100, 120, false, true, false), Output::default());
    assert!(r.advance(200, -120, false, true, false).stick.is_some());
    assert!(r.advance(1_000, 0, false, true, false).stick.is_some());
    assert_eq!(r.advance(2_000, 0, false, false, false), Output::default());
    assert_eq!(
        r.advance(3_000, -120, false, false, false),
        Output::default()
    );
}

#[test]
fn manual_stick_or_leaving_play_cancels_without_replay() {
    let mut r = Reel::default();
    assert!(r.advance(0, -120, true, false, false).stick.is_some());
    assert_eq!(r.advance(1_000, 0, true, false, true).stick, None);
    assert_eq!(r.advance(2_000, 0, true, false, false).stick, None);
    assert!(r.advance(3_000, -120, true, false, false).stick.is_some());
    assert_eq!(r.advance(4_000, 0, false, false, false), Output::default());
    assert!(r.advance(5_000, -120, false, true, false).stick.is_some());
    r.suspend();
    assert_eq!(r.advance(6_000, 0, false, true, false), Output::default());
}

#[test]
fn capture_seat_and_zoom_preempt_both_paths() {
    for seat in [
        VehicleSeat::None,
        VehicleSeat::Passenger,
        VehicleSeat::Driver,
        VehicleSeat::AircraftPilot,
    ] {
        for captured_play in [false, true] {
            for zoom in [false, true] {
                for alt in [false, true] {
                    let ctx = Context {
                        captured_play,
                        menu: false,
                        seat,
                        zoom,
                        alt,
                        read_held: false,
                        direct_stick: false,
                    };
                    assert_eq!(
                        ctx.eligible(),
                        captured_play && seat == VehicleSeat::None && !zoom
                    );
                }
            }
        }
    }
}
