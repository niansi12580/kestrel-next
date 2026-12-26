//! Mouse and keyboard as one gamepad (`KN_MNK=1` or `darner_mouse = on` in `settings.ini`).
//!
//! - 1:1 raw-input camera look (`crate::mousehook`), scaled by `sensitivity` (`controls.ini` /
//!   `KN_MOUSE_SENS`), `[` and `]` live 15% steps, `invert_y` / `KN_MOUSE_INVERT_Y=1`,
//!   independent `aim_sensitivity` for RMB and `scope_sensitivity` for zoom;
//! - automatic cursor capture during gameplay and modal title menus (Pause, Frontend, Shop),
//!   releasing cleanly on the world map, the `F10` settings overlay, focus loss, or `F6`;
//! - mouse wheel weapon/radio cycling, scoped rifle zoom (`scroll_scope_zoom`), and
//!   Pause / Frontend / Shop menu scrolling & sweep navigation;
//! - contextual reading (wheel up/down) and fishing (down winds the reel);
//! - tap F5 for manual trigger pressure; hold F5 and scroll for text;
//! - seat-aware driving (`W`/`S` throttle/brake, optional `smooth_steering`) and pilot-seat
//!   aircraft controls (`flight_*` / `flight_preset = classic`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use kn_core::pad::{PadControl, letter_in_layout};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};
use crate::mousehook::{self, VehicleSeat};

mod reel;

/// Only the recognized build supplies the two read-only input tables.
pub fn configure_wheel(base: usize, tables: (usize, usize)) {
    reel::configure(base, tables);
}

const DEFAULT_MOUSE_SENS: f32 = 0.0015;
const MIN_MOUSE_SENS: f32 = 0.00005;
const MAX_MOUSE_SENS: f32 = 0.05;
const DEFAULT_WHEEL_SENS: f32 = 0.008;
const WHEEL_DEADZONE: f32 = 0.28;
/// The key that lets the mouse go and takes it back (F7 to F10 are the layer's own).
pub(crate) const VK_TOGGLE: u32 = 0x75; // F6
pub(crate) const VK_SENS_DOWN: u32 = 0xDB; // [
pub(crate) const VK_SENS_UP: u32 = 0xDD; // ]

fn var_is(name: &str, value: &str) -> bool {
    kn_core::env_os(name).is_some_and(|v| v == value)
}

fn var_f32(name: &str) -> Option<f32> {
    kn_core::env_var(name)
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
}

/// Mouse and keyboard is on: `KN_MNK=1` at the start, then the F10 menu's switch
/// ([`set_enabled`]).
static ON: LazyLock<std::sync::atomic::AtomicBool> =
    LazyLock::new(|| std::sync::atomic::AtomicBool::new(var_is("KN_MNK", "1")));
/// The mouse may turn the camera while mouse and keyboard is on (`KN_NATIVE_MOUSE=0` never).
static NATIVE_MOUSE_ALLOWED: LazyLock<bool> = LazyLock::new(|| !var_is("KN_NATIVE_MOUSE", "0"));
static MOUSE_INVERT_Y: LazyLock<AtomicBool> =
    LazyLock::new(|| AtomicBool::new(var_is("KN_MOUSE_INVERT_Y", "1") || super::mouse::invert_y()));
static BINDINGS_ONLY: LazyLock<bool> = LazyLock::new(|| var_is("KN_BINDINGS_ONLY", "1"));
static MOUSE_SENS_BITS: LazyLock<AtomicU32> = LazyLock::new(|| {
    let sens = var_f32("KN_MOUSE_SENS")
        .filter(|&v| v <= 0.05)
        .unwrap_or(DEFAULT_MOUSE_SENS)
        .clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS);
    AtomicU32::new(sens.to_bits())
});
static WHEEL_SENS: LazyLock<f32> = LazyLock::new(|| {
    var_f32("KN_WHEEL_SENS")
        .unwrap_or(DEFAULT_WHEEL_SENS)
        .clamp(0.0005, 0.1)
});

/// Mouse and keyboard is on (`KN_MNK=1`, or the F10 menu's switch).
pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The F10 menu's switch: mouse and keyboard on or off while the title runs. Off lets the
/// mouse go at once; the camera hook and the raw mouse input stay in place and only act
/// while it is on.
pub fn set_enabled(on: bool) {
    if ON.swap(on, Ordering::SeqCst) == on {
        return;
    }
    if !on {
        on_focus_lost();
    }
    tracing::info!(on, "mouse and keyboard: switched in the menu");
}

/// The mouse turns the camera (on with mouse and keyboard; `KN_NATIVE_MOUSE=0` off).
pub fn native_mouse_enabled() -> bool {
    enabled() && *NATIVE_MOUSE_ALLOWED
}

/// Whether the camera hook and the raw mouse input are put in place at the start, so the
/// menu's switch can turn mouse and keyboard on later (`KN_NATIVE_MOUSE=0`: not).
pub(crate) fn native_mouse_allowed() -> bool {
    *NATIVE_MOUSE_ALLOWED
}

pub fn mouse_sensitivity() -> f32 {
    (f32::from_bits(MOUSE_SENS_BITS.load(Ordering::Relaxed)) * super::mouse::sensitivity())
        .clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS)
}

pub fn mouse_invert_y() -> bool {
    MOUSE_INVERT_Y.load(Ordering::Relaxed)
}

pub(super) fn set_mouse_invert_y(on: bool) {
    MOUSE_INVERT_Y.store(on, Ordering::Release);
}

/// Sensitivity times `factor` (`[`, `]`), within its bounds; logged.
pub fn adjust_mouse_sensitivity(factor: f32) -> f32 {
    let base = f32::from_bits(MOUSE_SENS_BITS.load(Ordering::Relaxed));
    let next_base = (base * factor).clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS);
    MOUSE_SENS_BITS.store(next_base.to_bits(), Ordering::Relaxed);
    let effective = mouse_sensitivity();
    tracing::info!(
        sensitivity = format_args!("{effective:.5}"),
        "mouse and keyboard: mouse sensitivity (KN_MOUSE_SENS) now"
    );
    effective
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

// ---------------------------------------------------------------------------
// Keys: Darner's stand-in table and `bindings.ini`.
// ---------------------------------------------------------------------------

const VK_ESCAPE: u8 = 0x1B;
const VK_TAB: u8 = 0x09;
const VK_RETURN: u8 = 0x0D;
const VK_BACK: u8 = 0x08;
const VK_UP: u8 = 0x26;
const VK_DOWN: u8 = 0x28;
const VK_LEFT: u8 = 0x25;
const VK_RIGHT: u8 = 0x27;

/// The stand-in pad's keys (Darner's table): key, button. The letters are
/// read by where they are on the keyboard ([`pad_key`]).
const FALLBACK_BUTTONS: [(u8, u32); 20] = [
    (VK_ESCAPE, MENU),
    (VK_TAB, VIEW),
    (VK_RETURN, A),
    (VK_BACK, B),
    (b'R', X), // reload
    (b'Y', Y),
    (VK_UP, UP),
    (VK_DOWN, DOWN),
    (VK_LEFT, LEFT),
    (VK_RIGHT, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
    (0x20, A),           // Space
    (b'X', B),           // alternate action / back
    (0xA0, LEFT_STICK),  // LShift
    (0xA1, LEFT_STICK),  // RShift
    (0xA2, RIGHT_STICK), // LCtrl
    (0xA3, RIGHT_STICK), // RCtrl
];
const KEY_LT: u8 = b'Z';
const KEY_RT: u8 = b'C';
const KEY_MOVE_UP: u8 = b'W';
const KEY_MOVE_DOWN: u8 = b'S';
const KEY_MOVE_LEFT: u8 = b'A';
const KEY_MOVE_RIGHT: u8 = b'D';
const KEY_LOOK_UP: u8 = b'I';
const KEY_LOOK_DOWN: u8 = b'K';
const KEY_LOOK_LEFT: u8 = b'J';
const KEY_LOOK_RIGHT: u8 = b'L';

/// Where the table's letters are (scan code, set 1) and the letter a US
/// layout prints there: the same keys under the fingers on every layout.
const LETTER_POSITIONS: [(u32, u8); 17] = [
    (0x10, b'Q'),
    (0x11, b'W'),
    (0x12, b'E'),
    (0x13, b'R'),
    (0x15, b'Y'),
    (0x17, b'I'),
    (0x1E, b'A'),
    (0x1F, b'S'),
    (0x20, b'D'),
    (0x21, b'F'),
    (0x23, b'H'),
    (0x24, b'J'),
    (0x25, b'K'),
    (0x26, b'L'),
    (0x2C, b'Z'),
    (0x2D, b'X'),
    (0x2E, b'C'),
];

/// Which of the table's keys `key` is: a letter by its place, other keys by
/// their virtual key; 0 for a letter in none of the table's places.
fn pad_key(key: &KeyState) -> u8 {
    match LETTER_POSITIONS
        .iter()
        .find(|(scan, _)| *scan == key.scan_code)
    {
        Some(&(_, letter)) => letter,
        None if key.virtual_key.is_ascii_uppercase() => 0,
        None => key.virtual_key,
    }
}

/// Whether a held key is the one a binding names: the same key, or the left
/// or right one of a binding to plain Shift, Ctrl or Alt.
fn same_key(bound: u8, held: u8) -> bool {
    bound == held
        || matches!(
            (bound, held),
            (0x10, 0xA0 | 0xA1) | (0x11, 0xA2 | 0xA3) | (0x12, 0xA4 | 0xA5)
        )
}

const BUTTON_NAMES: &[(&str, u32)] = &[
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("LB", LEFT_SHOULDER),
    ("RB", RIGHT_SHOULDER),
    ("LS", LEFT_STICK),
    ("RS", RIGHT_STICK),
    ("Menu", MENU),
    ("View", VIEW),
    ("DpadUp", UP),
    ("DpadDown", DOWN),
    ("DpadLeft", LEFT),
    ("DpadRight", RIGHT),
];
/// The triggers, the left stick's four ways, the right stick's.
const AXES: [&str; 10] = [
    "LT",
    "RT",
    "MoveLeft",
    "MoveRight",
    "MoveDown",
    "MoveUp",
    "LookLeft",
    "LookRight",
    "LookDown",
    "LookUp",
];

/// Default PC bindings when `KN_MNK_BINDINGS` names none: in this title
/// `A` is Jump on foot and Handbrake in vehicles (`Space`), `LS` (`L3`) is
/// Sprint / Fast Run on foot (`Shift`), `RS` (`R3`) is Crouch / Stealth on
/// foot (`Ctrl`, `Mouse3`), and pad `X` reloads (`R`, `Mouse4`).
const DEFAULT_BINDINGS: &str = "\
Sensitivity = 0.135
MoveUp = W
MoveDown = S
MoveLeft = A
MoveRight = D
LookUp = I
LookDown = K
LookLeft = J
LookRight = L
RT = Mouse1
LT = Mouse2
A = Space, Enter
B = X, Backspace
X = R, Mouse4
Y = F
LB = Tab
RB = Q
LS = Shift
RS = Ctrl, Mouse3
Focus = T
Menu = Esc
View = V
DpadUp = Up
DpadDown = Down
DpadLeft = Left
DpadRight = Right
";

#[derive(Default)]
struct FlightBinds {
    throttle_up: Vec<u8>,
    throttle_down: Vec<u8>,
    yaw_left: Vec<u8>,
    yaw_right: Vec<u8>,
    pitch_down: Vec<u8>,
    pitch_up: Vec<u8>,
    roll_left: Vec<u8>,
    roll_right: Vec<u8>,
    fire: Vec<u8>,
    gear: Vec<u8>,
}

impl FlightBinds {
    fn is_empty(&self) -> bool {
        self.throttle_up.is_empty()
            && self.throttle_down.is_empty()
            && self.yaw_left.is_empty()
            && self.yaw_right.is_empty()
            && self.pitch_down.is_empty()
            && self.pitch_up.is_empty()
            && self.roll_left.is_empty()
            && self.roll_right.is_empty()
            && self.fire.is_empty()
            && self.gear.is_empty()
    }

    fn claims(&self, vk: u8) -> bool {
        if vk == 0 {
            return false;
        }
        [
            &self.throttle_up,
            &self.throttle_down,
            &self.yaw_left,
            &self.yaw_right,
            &self.pitch_down,
            &self.pitch_up,
            &self.roll_left,
            &self.roll_right,
            &self.fire,
            &self.gear,
        ]
        .into_iter()
        .any(|list| list.iter().any(|&b| same_key(b, vk) || same_key(vk, b)))
    }
}

#[derive(Default)]
struct Bindings {
    buttons: Vec<(u8, u32)>,
    axes: [Vec<u8>; 10],
    focus: Vec<u8>,
    horn: Vec<u8>,
    radio_wheel: Vec<u8>,
    headlights: Vec<u8>,
    flight: FlightBinds,
}

fn key(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_uppercase();
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(name.as_bytes()[0]);
    }
    if let Some(hex) = name.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16)
            .ok()
            .filter(|v| *v > 0 && *v < 255);
    }
    Some(match name.as_str() {
        // The mouse buttons are the seat's (see the module); the wheel is not
        // read. Both are accepted so Darner's file loads as it is.
        "MOUSE1" => 1,
        "MOUSE2" => 2,
        "MOUSE3" => 4,
        "MOUSE4" => 5,
        "MOUSE5" => 6,
        "WHEELUP" => 0x0E,
        "WHEELDOWN" => 0x0F,
        "BACKSPACE" => 8,
        "TAB" => 9,
        "ENTER" => 13,
        "F5" => 0x74,
        "SHIFT" => 16,
        "LSHIFT" => 0xA0,
        "RSHIFT" => 0xA1,
        "CTRL" => 17,
        "LCTRL" => 0xA2,
        "RCTRL" => 0xA3,
        "ALT" => 18,
        "LALT" => 0xA4,
        "RALT" => 0xA5,
        "ESC" => 27,
        "SPACE" => 32,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        "NUM0" | "NUMPAD0" => 0x60,
        "NUM1" | "NUMPAD1" => 0x61,
        "NUM2" | "NUMPAD2" => 0x62,
        "NUM3" | "NUMPAD3" => 0x63,
        "NUM4" | "NUMPAD4" => 0x64,
        "NUM5" | "NUMPAD5" => 0x65,
        "NUM6" | "NUMPAD6" => 0x66,
        "NUM7" | "NUMPAD7" => 0x67,
        "NUM8" | "NUMPAD8" => 0x68,
        "NUM9" | "NUMPAD9" => 0x69,
        "NUM+" | "NUMPLUS" | "NUMADD" | "NUMPAD_ADD" | "ADD" => 0x6B,
        "NUM-" | "NUMMINUS" | "NUMSUBTRACT" | "NUMPAD_SUBTRACT" | "SUBTRACT" => 0x6D,
        _ => return None,
    })
}

fn parse(file: &str) -> Result<Bindings, String> {
    let mut b = Bindings::default();
    // A byte-order mark (Notepad, PowerShell 5's `Set-Content -Encoding utf8`) is no binding.
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    for (i, line) in file.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let err = || format!("line {}: {}", i + 1, line);
        let (out, input) = line.split_once('=').ok_or_else(err)?;
        let out = out.trim();
        // The old stick mode's setting; the native mouse has its own.
        if out.eq_ignore_ascii_case("Sensitivity") {
            continue;
        }
        let input_trimmed = input.trim();
        let keys = if input_trimmed.eq_ignore_ascii_case("none")
            || input_trimmed.eq_ignore_ascii_case("unbound")
        {
            Vec::new()
        } else {
            input_trimmed
                .split(',')
                .map(|k| key(k).ok_or_else(err))
                .collect::<Result<Vec<_>, _>>()?
        };
        if let Some((_, bit)) = BUTTON_NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(out))
        {
            b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
        } else if let Some(index) = AXES.iter().position(|s| s.eq_ignore_ascii_case(out)) {
            b.axes[index].extend(keys);
        } else {
            match out.to_ascii_lowercase().as_str() {
                "focus" => b.focus.extend(keys),
                "phone" => b.buttons.extend(keys.into_iter().map(|k| (k, UP))),
                "horn" => b.horn.extend(keys),
                "radiowheel" | "radio_wheel" => b.radio_wheel.extend(keys),
                "headlights" => b.headlights.extend(keys),
                "flightthrottleup" | "flight_throttle_up" => b.flight.throttle_up.extend(keys),
                "flightthrottledown" | "flight_throttle_down" => {
                    b.flight.throttle_down.extend(keys);
                }
                "flightyawleft" | "flight_yaw_left" => b.flight.yaw_left.extend(keys),
                "flightyawright" | "flight_yaw_right" => b.flight.yaw_right.extend(keys),
                "flightpitchdown" | "flight_pitch_down" => b.flight.pitch_down.extend(keys),
                "flightpitchup" | "flight_pitch_up" => b.flight.pitch_up.extend(keys),
                "flightrollleft" | "flight_roll_left" => b.flight.roll_left.extend(keys),
                "flightrollright" | "flight_roll_right" => b.flight.roll_right.extend(keys),
                "flightfire" | "flight_fire" => b.flight.fire.extend(keys),
                "flightgear" | "flight_gear" => b.flight.gear.extend(keys),
                _ => return Err(err()),
            }
        }
    }
    Ok(b)
}

static BINDINGS: LazyLock<Bindings> = LazyLock::new(|| {
    let (from, text) = match kn_core::env_os("KN_MNK_BINDINGS") {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => (path.to_string_lossy().into_owned(), text),
            Err(e) => {
                tracing::warn!(path = %path.to_string_lossy(), error = %e, "mouse and keyboard: bindings file not read, defaults used");
                ("the defaults".to_owned(), DEFAULT_BINDINGS.to_owned())
            }
        },
        // Unset: `bindings.ini` in the package's folder (beside `series-x.cmd`), then in
        // `bin\`, if there is one; else the built-in defaults.
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| {
                let bin = exe.parent()?.to_path_buf();
                let root = bin.parent().map(std::path::Path::to_path_buf);
                root.into_iter().chain(Some(bin)).map(|dir| dir.join("bindings.ini")).find(|f| f.is_file())
            })
            .and_then(|file| std::fs::read_to_string(&file).ok().map(|text| (file.display().to_string(), text)))
            .unwrap_or_else(|| ("the defaults".to_owned(), DEFAULT_BINDINGS.to_owned())),
    };
    let mut parsed = match parse(&text) {
        Ok(b) => {
            tracing::info!(
                from,
                buttons = b.buttons.len(),
                bindings_only = *BINDINGS_ONLY,
                "mouse and keyboard: key bindings"
            );
            b
        }
        Err(e) => {
            tracing::warn!(
                from,
                error = e,
                "mouse and keyboard: a binding is wrong, defaults used"
            );
            parse(DEFAULT_BINDINGS).unwrap_or_default()
        }
    };
    let (c_horn, c_radio, c_lights, c_flight) = super::mouse::configured_vehicle_and_flight_binds();
    if parsed.horn.is_empty() {
        parsed.horn = c_horn;
    }
    if parsed.radio_wheel.is_empty() {
        parsed.radio_wheel = c_radio;
    }
    if parsed.headlights.is_empty() {
        parsed.headlights = c_lights;
    }
    if parsed.flight.is_empty() && !c_flight.is_empty() {
        parsed.flight = FlightBinds {
            throttle_up: c_flight.throttle_up,
            throttle_down: c_flight.throttle_down,
            yaw_left: c_flight.yaw_left,
            yaw_right: c_flight.yaw_right,
            pitch_down: c_flight.pitch_down,
            pitch_up: c_flight.pitch_up,
            roll_left: c_flight.roll_left,
            roll_right: c_flight.roll_right,
            fire: c_flight.fire,
            gear: c_flight.gear,
        };
    }
    parsed
});

/// Use the same route as the keyboard poller. The pad-only stand-in keeps its
/// original labels; both mouse routes must show the key that actually reloads.
pub fn prompt_keys() -> Option<Vec<(PadControl, Vec<u8>)>> {
    if enabled() {
        Some(bound_controls(&BINDINGS))
    } else if super::mouse::mnk_enabled() {
        Some(legacy_prompt_keys(super::mouse::configured_buttons()))
    } else {
        None
    }
}

/// Ordered as the actual input route: Horn in bindings.ini takes priority,
/// followed by the inherited controls.ini setting and the E fallback.
/// Never substitute sprint for the driver's stick click.
pub fn driver_horn_keys() -> Vec<u8> {
    if enabled() {
        horn_keys_for(&BINDINGS, *BINDINGS_ONLY)
    } else if super::mouse::mnk_enabled() {
        super::mouse::configured_horn_keys()
    } else {
        Vec::new()
    }
}

fn horn_keys_for(b: &Bindings, only: bool) -> Vec<u8> {
    // Resolve once, before the prompt movie is built. Ask the very same
    // pure seat mapping used by the poller so an E rebound to another
    // action or a key claimed by the wheel cannot become a false hint.
    let direct = b.buttons.iter().filter_map(|&(key, bit)| (bit == LEFT_STICK).then_some(key));
    let candidates = b.horn.iter().copied().chain(direct).chain(std::iter::once(b'E'));
    let mut keys = Vec::new();
    for vk in candidates {
        if vk < 8 || keys.contains(&vk) {
            continue;
        }
        let key = KeyState {
            scan_code: kn_core::pad::letter_position(vk).unwrap_or(0),
            virtual_key: vk,
            ..KeyState::default()
        };
        let pad = stand_in_pad_for_seat(
            &[key], b, only, true, false, false, false, DriverStickMode::Driving,
        );
        if pad.buttons == LEFT_STICK && pad.left_trigger == 0.0 && pad.right_trigger == 0.0
            && pad.left_x == 0.0 && pad.left_y == 0.0 && pad.right_x == 0.0 && pad.right_y == 0.0
        {
            keys.push(vk);
        }
    }
    keys
}

/// The legacy controls.ini route has its own reload, back, wheel and
/// cover/claw bindings. Do not label its RB as the fallback E (interact).
fn legacy_prompt_keys(buttons: &[(u8, u32)]) -> Vec<(PadControl, Vec<u8>)> {
    PadControl::ALL
        .iter()
        .map(|&control| {
            let bit = match control {
                PadControl::X => X,
                PadControl::B => B,
                PadControl::LeftShoulder => LEFT_SHOULDER,
                PadControl::RightShoulder => RIGHT_SHOULDER,
                PadControl::LeftStick => LEFT_STICK,
                _ => return (control, vec![kn_core::pad::fallback_key(control)]),
            };
            let keys = buttons
                .iter()
                .filter_map(|&(key, b)| (b == bit).then_some(key));
            (control, keys.collect())
        })
        .collect()
}

/// [`prompt_keys`] for one set of bindings.
fn bound_controls(b: &Bindings) -> Vec<(PadControl, Vec<u8>)> {
    const BUTTON_CONTROLS: [(u32, PadControl); 14] = [
        (A, PadControl::A),
        (B, PadControl::B),
        (X, PadControl::X),
        (Y, PadControl::Y),
        (LEFT_SHOULDER, PadControl::LeftShoulder),
        (RIGHT_SHOULDER, PadControl::RightShoulder),
        (LEFT_STICK, PadControl::LeftStick),
        (RIGHT_STICK, PadControl::RightStick),
        (MENU, PadControl::Menu),
        (VIEW, PadControl::View),
        (UP, PadControl::Up),
        (DOWN, PadControl::Down),
        (LEFT, PadControl::Left),
        (RIGHT, PadControl::Right),
    ];
    // In `AXES`' order.
    const AXIS_CONTROLS: [PadControl; 10] = [
        PadControl::LeftTrigger,
        PadControl::RightTrigger,
        PadControl::LeftStickLeft,
        PadControl::LeftStickRight,
        PadControl::LeftStickDown,
        PadControl::LeftStickUp,
        PadControl::RightStickLeft,
        PadControl::RightStickRight,
        PadControl::RightStickDown,
        PadControl::RightStickUp,
    ];
    let buttons = BUTTON_CONTROLS.iter().map(|&(bit, control)| {
        let keys = b
            .buttons
            .iter()
            .filter(|&&(_, on)| on == bit)
            .map(|&(key, _)| key);
        (control, keys.collect())
    });
    let axes = AXIS_CONTROLS
        .iter()
        .zip(&b.axes)
        .enumerate()
        .filter(|(i, (_, keys))| *i < 6 || !keys.is_empty())
        .map(|(_, (&control, keys))| (control, keys.clone()));
    buttons.chain(axes).collect()
}

/// For the keyboard prompts: the letter the player's layout prints where the US
/// layout has each of A to Z (Z for W on AZERTY). From Darner.
pub fn printed_letters() -> [u8; 26] {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, MAPVK_VSC_TO_VK, MapVirtualKeyExW,
    };
    // SAFETY: plain queries of the calling thread's layout; no pointers.
    let layout = unsafe { GetKeyboardLayout(0) };
    std::array::from_fn(|i| {
        letter_in_layout(b'A' + i as u8, |scan| unsafe {
            MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK, layout)
        })
    })
}

/// Seat-aware button translation in `VehicleSeat::Driver`:
/// - On foot `Space` is Jump (`A`) and `Shift` is Sprint (`LS`), while in a
///   vehicle `A` is Handbrake: keep `Space` on `A` (even if a custom file
///   bound `Space` to `X`) and suppress `Shift` / `Ctrl` so they lean without
///   pressing face/stick buttons — except in non-gameplay vehicle cameras
///   (`cinematic`), where `Shift`, `Ctrl`, and `Space` keep their normal bindings
///   (so Classic PC `Ctrl` is `B` back/exit and `Space` toggles Auto-Drive).
/// - Map fallback `E` to Horn (`LS`) and `H` to Headlights (`X`) unless the
///   weapon / item wheel (`LB`, `Tab`) is held (`lb_held`).
fn driver_remap_button(vk: u8, bit: u32, cinematic: bool, lb_held: bool) -> Option<u32> {
    if cinematic {
        return match (vk, bit) {
            (b'E', RIGHT_SHOULDER) if !lb_held => Some(LEFT_STICK),
            (b'H', RIGHT_STICK) if !lb_held => Some(X),
            _ => Some(bit),
        };
    }
    match (vk, bit) {
        (0x20, X | A) => Some(A),
        (0x10 | 0xA0 | 0xA1, X | A | B | LEFT_STICK | RIGHT_STICK) => None,
        (0x11 | 0xA2 | 0xA3, B | LEFT_STICK | RIGHT_STICK) => None,
        (b'E', RIGHT_SHOULDER) if !lb_held => Some(LEFT_STICK),
        (b'H', RIGHT_STICK) if !lb_held => Some(X),
        _ => Some(bit),
    }
}

fn is_shift_vk(vk: u8) -> bool {
    matches!(vk, 0x10 | 0xA0 | 0xA1)
}

/// Seat- and movement-aware button translation:
/// - In `VehicleSeat::Driver`, remap via [`driver_remap_button`].
/// - Outside the driver's seat (`!driving`), gate `Shift` -> `LEFT_STICK` (`L3`
///   Sprint) on `moving` (`left_x != 0.0 || left_y != 0.0`), so holding `Shift`
///   before pressing `WASD` (or across `WASD` stops and restarts) preserves a
///   fresh `0 -> 1` `L3` rising edge when movement starts. Defer the
///   Shift click until all keyboard bindings for this poll have been read.
fn map_button_for_seat(
    vk: u8,
    bit: u32,
    driving: bool,
    cinematic: bool,
    lb_held: bool,
    moving: bool,
    deferred_shift: &mut bool,
) -> Option<u32> {
    if driving {
        driver_remap_button(vk, bit, cinematic, lb_held)
    } else if bit == LEFT_STICK && is_shift_vk(vk) && !moving {
        *deferred_shift = true;
        None
    } else {
        Some(bit)
    }
}

fn any_shift_held(keys: &[KeyState]) -> bool {
    keys.iter()
        .any(|k| matches!(k.virtual_key, 0x10 | 0xA0 | 0xA1))
}

fn any_ctrl_held(keys: &[KeyState]) -> bool {
    keys.iter()
        .any(|k| matches!(k.virtual_key, 0x11 | 0xA2 | 0xA3))
}

fn any_alt_held(keys: &[KeyState]) -> bool {
    keys.iter()
        .any(|k| matches!(k.virtual_key, 0x12 | 0xA4 | 0xA5))
}

pub(super) fn f5_available(keys: &[KeyState]) -> bool {
    reading_fallback(keys, &BINDINGS)
}

pub(super) fn wheel_pending() -> bool {
    MNK_WHEEL_ACCUM.load(Ordering::Relaxed) != 0
}

pub(super) fn swallow_selectors() {
    let held = LATCHED.load(Ordering::Relaxed);
    SWALLOWED.fetch_or(held & ((1 << 1) | (1 << 2)), Ordering::Relaxed);
}

/// Holding F5 while scrolling still reads. Only an unused tap toggles
/// pressure mode. A player's explicit binding always wins.
fn reading_fallback(keys: &[KeyState], b: &Bindings) -> bool {
    use super::pressure::F5;
    keys.iter().any(|k| k.virtual_key == F5)
        && !any_alt_held(keys)
        && !b.focus.contains(&F5)
        && !b.buttons.iter().any(|&(vk, _)| vk == F5)
        && !b.axes.iter().any(|axis| axis.contains(&F5))
        && !b.horn.contains(&F5)
        && !b.radio_wheel.contains(&F5)
        && !b.headlights.contains(&F5)
        && !b.flight.claims(F5)
}

/// Clamps a 2D thumbstick vector onto the physical Xbox circular gate (`r <= 1.0`),
/// so 45-degree diagonal chords (`W+D`, `I+L`) sit at `(±0.7071, ±0.7071)` inside
/// radial minigame grooves instead of overshooting to `(±1.0, ±1.0)` (`r = 1.414`).
fn normalize_stick(x: f32, y: f32) -> (f32, f32) {
    let len_sq = x * x + y * y;
    if len_sq > 1.0 {
        let inv = len_sq.sqrt().recip();
        (x * inv, y * inv)
    } else {
        (x, y)
    }
}

/// Speed does not distinguish a parked vehicle from a hotwire dial. In
/// keyboard driving the triggers own travel; left-stick Y is an independent
/// boom/lean control. Only a dual-stick interaction puts WASD back on LS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DriverStickMode {
    Driving,
    DualStick,
}

fn driver_mode(keyboard: bool, alt: bool, camera_paused: bool, recent_stick: bool) -> DriverStickMode {
    // A stalled camera alone (e.g. a shader hitch) must never move a boom.
    // Keep the IJKL latch between strokes only in a locked-camera minigame.
    if !keyboard || alt || (camera_paused && recent_stick) {
        DriverStickMode::DualStick
    } else {
        DriverStickMode::Driving
    }
}

/// Both bindings.ini and the physical-key fallback must agree on this split.
/// Keep the full steering range even when travelling or operating the boom.
fn driver_axes(
    triggers: (f32, f32),
    movement: (f32, f32, f32),
    keys: &[KeyState],
    lean_active: bool,
    phone_uses: (bool, bool),
) -> (f32, f32, f32, f32) {
    let (lt, rt) = triggers;
    let (x, up, down) = movement;
    let pitch = if lean_active {
        let shift = any_shift_held(keys) && !phone_uses.0;
        let ctrl = any_ctrl_held(keys) && !phone_uses.1;
        f32::from(u8::from(shift)) - f32::from(u8::from(ctrl))
    } else {
        0.0
    };
    (lt.max(down), rt.max(up), x, pitch)
}

fn is_flying_seat(seat: VehicleSeat) -> bool {
    seat != VehicleSeat::None && seat != VehicleSeat::Driver && seat != VehicleSeat::Passenger
}

fn any_vk_match(a: u8, b: u8) -> bool {
    same_key(a, b) || same_key(b, a)
}

#[allow(clippy::too_many_arguments)]
fn apply_flight_keys(
    f: &FlightBinds,
    held: impl Fn(u8) -> bool,
    buttons: &mut u32,
    left_trigger: &mut f32,
    right_trigger: &mut f32,
    left_x: &mut f32,
    left_y: &mut f32,
) {
    let any = |list: &[u8]| list.iter().any(|&vk| !matches!(vk, 1..=6) && held(vk));
    if any(&f.throttle_up) {
        *right_trigger = 1.0;
    }
    if any(&f.throttle_down) {
        *left_trigger = 1.0;
    }
    if any(&f.yaw_left) {
        *buttons |= X;
    }
    if any(&f.yaw_right) {
        *buttons |= B;
    }
    if any(&f.fire) {
        *buttons |= RIGHT_SHOULDER;
    }
    if any(&f.gear) {
        *buttons |= LEFT_STICK;
    }
    let axis = |pos: &[u8], neg: &[u8]| -> Option<f32> {
        let p = any(pos);
        let n = any(neg);
        (p || n).then(|| f32::from(u8::from(p)) - f32::from(u8::from(n)))
    };
    if let Some(roll) = axis(&f.roll_right, &f.roll_left) {
        *left_x = roll;
    }
    if let Some(pitch) = axis(&f.pitch_down, &f.pitch_up) {
        *left_y = pitch;
    }
    (*left_x, *left_y) = normalize_stick(*left_x, *left_y);
}

/// The pad from `bindings.ini` alone (`KN_BINDINGS_ONLY=1`). Driving, MoveUp
/// and MoveDown press only the right and left triggers, Space pulls the
/// handbrake (`A`), and Shift/Ctrl move only the boom or lean axis.
fn bound_only_pad(
    keys: &[KeyState],
    b: &Bindings,
    driving: bool,
    cinematic: bool,
    phone_open: bool,
    flying: bool,
    mode: DriverStickMode,
) -> PadState {
    let held = |vk: u8| {
        keys.iter()
            .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
    };
    let axis = |i: usize| -> f32 {
        if b.axes[i]
            .iter()
            .any(|&vk| !(flying && b.flight.claims(vk)) && held(vk))
        {
            1.0
        } else {
            0.0
        }
    };
    let effective_driving = driving && mode != DriverStickMode::DualStick;
    let lean_active = effective_driving && !cinematic;
    let (shift_b, ctrl_b) = super::mouse::wheel_phone_lean_b_sides(&b.buttons);
    let (lt, rt, raw_lx, up, down) = (axis(0), axis(1), axis(3) - axis(2), axis(5), axis(4));
    let (mut left_trigger, mut right_trigger, mut left_x, mut left_y) = if effective_driving {
        driver_axes(
            (lt, rt),
            (raw_lx, up, down),
            keys,
            lean_active,
            (phone_open && shift_b, phone_open && ctrl_b),
        )
    } else {
        let (nx, ny) = normalize_stick(raw_lx, up - down);
        (lt, rt, nx, ny)
    };
    let moving = left_x != 0.0 || left_y != 0.0;
    let mut deferred_shift = false;
    let lb_held = b
        .buttons
        .iter()
        .any(|&(vk, bit)| bit == LEFT_SHOULDER && held(vk));
    let vehicle_extras_active = effective_driving && !lb_held;
    let driving_override_claims = |vk: u8| {
        vehicle_extras_active
            && (b.horn.iter().any(|&v| any_vk_match(v, vk))
                || b.radio_wheel.iter().any(|&v| any_vk_match(v, vk))
                || b.headlights.iter().any(|&v| any_vk_match(v, vk)))
    };
    let mut buttons = b.buttons.iter().fold(0, |all, &(vk, bit)| {
        if !held(vk) || driving_override_claims(vk) || (flying && b.flight.claims(vk)) {
            return all;
        }
        match map_button_for_seat(
            vk, bit, effective_driving, cinematic, lb_held, moving, &mut deferred_shift,
        ) {
            Some(mapped_bit) => all | mapped_bit,
            None => all,
        }
    });
    buttons = super::resolve_stick_chord(buttons, deferred_shift && !driving && !flying);
    if vehicle_extras_active {
        if b.horn.iter().any(|&vk| held(vk)) {
            buttons |= LEFT_STICK;
        }
        if b.radio_wheel.iter().any(|&vk| held(vk)) {
            buttons |= LEFT;
        }
        if b.headlights.iter().any(|&vk| held(vk)) {
            buttons |= X;
        }
        if !b.buttons.iter().any(|&(vk, _)| vk == b'E')
            && !driving_override_claims(b'E')
            && held(b'E')
        {
            buttons |= LEFT_STICK;
        }
    } else if !effective_driving && flying {
        apply_flight_keys(
            &b.flight,
            held,
            &mut buttons,
            &mut left_trigger,
            &mut right_trigger,
            &mut left_x,
            &mut left_y,
        );
    }
    if lean_active && phone_open && ((shift_b && any_shift_held(keys)) || (ctrl_b && any_ctrl_held(keys))) {
        buttons |= B;
    }
    let (right_x, right_y) = normalize_stick(axis(7) - axis(6), axis(9) - axis(8));
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x,
        right_y,
    }
}

/// The keys' pad: the table, and the file's buttons, a key the file binds
/// driving only that. Driving: W and S are throttle and brake, Space is
/// handbrake (`A`), Shift and Ctrl pitch forward/back (without handbrake/horn),
/// E honks the horn (`LS`), and H toggles headlights (`X`).
fn stand_in_pad_with_state(
    keys: &[KeyState],
    seat: VehicleSeat,
    mode: DriverStickMode,
    cinematic: bool,
    phone_open: bool,
) -> PadState {
    stand_in_pad_for_seat(
        keys,
        &BINDINGS,
        *BINDINGS_ONLY,
        seat == VehicleSeat::Driver,
        cinematic,
        phone_open,
        is_flying_seat(seat),
        mode,
    )
}

#[cfg(test)]
fn stand_in_pad_with(
    keys: &[KeyState],
    b: &Bindings,
    bindings_only: bool,
    seat: VehicleSeat,
) -> PadState {
    stand_in_pad_with_mode(keys, b, bindings_only, seat, DriverStickMode::Driving)
}

#[cfg(test)]
fn stand_in_pad_with_mode(
    keys: &[KeyState],
    b: &Bindings,
    bindings_only: bool,
    seat: VehicleSeat,
    mode: DriverStickMode,
) -> PadState {
    stand_in_pad_for_seat(
        keys,
        b,
        bindings_only,
        seat == VehicleSeat::Driver,
        false,
        false,
        is_flying_seat(seat),
        mode,
    )
}

#[allow(clippy::too_many_arguments)]
fn stand_in_pad_for_seat(
    keys: &[KeyState],
    b: &Bindings,
    bindings_only: bool,
    driving: bool,
    cinematic: bool,
    phone_open: bool,
    flying: bool,
    mode: DriverStickMode,
) -> PadState {
    if bindings_only {
        return bound_only_pad(keys, b, driving, cinematic, phone_open, flying, mode);
    }
    let held = |vk: u8| {
        keys.iter()
            .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
    };
    let on_key = |vk: u8| -> f32 {
        if keys.iter().any(|k| pad_key(k) == vk) {
            1.0
        } else {
            0.0
        }
    };
    let effective_driving = driving && mode != DriverStickMode::DualStick;
    let lean_active = effective_driving && !cinematic;
    let (shift_b, ctrl_b) = super::mouse::wheel_phone_lean_b_sides(&b.buttons);
    let file_vehicle_bound = |vk: u8| {
        b.horn.iter().any(|&v| any_vk_match(v, vk))
            || b.radio_wheel.iter().any(|&v| any_vk_match(v, vk))
            || b.headlights.iter().any(|&v| any_vk_match(v, vk))
    };
    let rebound = |vk: u8| {
        b.buttons.iter().any(|&(key, _)| same_key(key, vk))
            || file_vehicle_bound(vk)
            || (flying && b.flight.claims(vk))
    };
    let lb_held = b
        .buttons
        .iter()
        .any(|&(vk, bit)| bit == LEFT_SHOULDER && held(vk))
        || FALLBACK_BUTTONS
            .iter()
            .any(|&(vk, bit)| bit == LEFT_SHOULDER && !rebound(vk) && on_key(vk) != 0.0);
    // While the weapon / item wheel key (LB, Tab) is held, horn / radio / headlights
    // keys yield back to their on-foot action so Tab + Q (RB) switches wheel panels.
    let vehicle_extras_active = effective_driving && !lb_held;
    let driving_override_claims = |vk: u8| vehicle_extras_active && file_vehicle_bound(vk);
    let on = |vk: u8| if rebound(vk) { 0.0 } else { on_key(vk) };
    let raw_lx = on(KEY_MOVE_RIGHT) - on(KEY_MOVE_LEFT);
    let (mut left_trigger, mut right_trigger, mut left_x, mut left_y) = if effective_driving {
        driver_axes(
            (on(KEY_LT), on(KEY_RT)),
            (raw_lx, on(KEY_MOVE_UP), on(KEY_MOVE_DOWN)),
            keys,
            lean_active,
            (phone_open && shift_b, phone_open && ctrl_b),
        )
    } else {
        let (nx, ny) = normalize_stick(raw_lx, on(KEY_MOVE_UP) - on(KEY_MOVE_DOWN));
        (on(KEY_LT), on(KEY_RT), nx, ny)
    };
    let moving = left_x != 0.0 || left_y != 0.0;
    let mut deferred_shift = false;
    let buttons = FALLBACK_BUTTONS
        .iter()
        .filter(|&&(vk, _)| !rebound(vk) && on_key(vk) != 0.0)
        .fold(0, |all, &(vk, bit)| {
            match map_button_for_seat(
                vk, bit, effective_driving, cinematic, lb_held, moving, &mut deferred_shift,
            ) {
                Some(mapped_bit) => all | mapped_bit,
                None => all,
            }
        });
    let mut buttons = b.buttons.iter().fold(buttons, |all, &(vk, bit)| {
        if !driving_override_claims(vk) && !(flying && b.flight.claims(vk)) && held(vk) {
            match map_button_for_seat(
                vk, bit, effective_driving, cinematic, lb_held, moving, &mut deferred_shift,
            ) {
                Some(mapped_bit) => all | mapped_bit,
                None => all,
            }
        } else {
            all
        }
    });
    buttons = super::resolve_stick_chord(buttons, deferred_shift && !driving && !flying);
    if vehicle_extras_active {
        if b.horn.iter().any(|&vk| held(vk)) {
            buttons |= LEFT_STICK;
        }
        if b.radio_wheel.iter().any(|&vk| held(vk)) {
            buttons |= LEFT;
        }
        if b.headlights.iter().any(|&vk| held(vk)) {
            buttons |= X;
        }
    } else if !effective_driving && flying {
        apply_flight_keys(
            &b.flight,
            held,
            &mut buttons,
            &mut left_trigger,
            &mut right_trigger,
            &mut left_x,
            &mut left_y,
        );
    }
    if lean_active && phone_open && ((shift_b && any_shift_held(keys)) || (ctrl_b && any_ctrl_held(keys))) {
        buttons |= B;
    }
    let (right_x, right_y) = normalize_stick(
        on(KEY_LOOK_RIGHT) - on(KEY_LOOK_LEFT),
        on(KEY_LOOK_UP) - on(KEY_LOOK_DOWN),
    );
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x,
        right_y,
    }
}

static MNK_WHEEL_PHONE: Mutex<super::mouse::WheelPhone> =
    Mutex::new(super::mouse::WheelPhone::new());

fn mnk_up_and_phone_input(
    keys: &[KeyState],
    b: &Bindings,
    bindings_only: bool,
    mouse_held_mask: u32,
) -> (bool, bool) {
    let key_or_mouse_held = |vk: u8| {
        if matches!(vk, 1..=6) {
            (mouse_held_mask & (1 << vk)) != 0
        } else {
            keys.iter()
                .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
        }
    };
    let is_radio = |vk: u8| b.radio_wheel.iter().any(|&r| any_vk_match(r, vk));
    let is_handbrake = |vk: u8| vk == 0x20;
    let mut up_held = b
        .buttons
        .iter()
        .any(|&(vk, bit)| bit == UP && key_or_mouse_held(vk));
    let mut phone_in = b.buttons.iter().any(|&(vk, bit)| {
        bit & (UP | DOWN | LEFT | RIGHT | A | B) != 0
            && !is_handbrake(vk)
            && !is_radio(vk)
            && key_or_mouse_held(vk)
    });
    if !bindings_only {
        let file_vehicle_bound = |vk: u8| {
            b.horn.iter().any(|&v| any_vk_match(v, vk))
                || b.radio_wheel.iter().any(|&v| any_vk_match(v, vk))
                || b.headlights.iter().any(|&v| any_vk_match(v, vk))
        };
        let rebound = |vk: u8| {
            b.buttons.iter().any(|&(key, _)| same_key(key, vk)) || file_vehicle_bound(vk)
        };
        let on_fallback = |vk: u8| !rebound(vk) && keys.iter().any(|k| pad_key(k) == vk);
        up_held |= FALLBACK_BUTTONS
            .iter()
            .any(|&(vk, bit)| bit == UP && on_fallback(vk));
        phone_in |= FALLBACK_BUTTONS.iter().any(|&(vk, bit)| {
            bit & (UP | DOWN | LEFT | RIGHT | A | B) != 0
                && !is_handbrake(vk)
                && !is_radio(vk)
                && on_fallback(vk)
        });
    }
    let (shift_b, ctrl_b) = super::mouse::wheel_phone_lean_b_sides(&b.buttons);
    phone_in |= (shift_b && any_shift_held(keys)) || (ctrl_b && any_ctrl_held(keys));
    (up_held, phone_in)
}

// ---------------------------------------------------------------------------
// The mouse.
// ---------------------------------------------------------------------------

const LIVE_US: u64 = 100_000;
const BLEND_US: u64 = 1_500;

/// Tag the motion at arrival, not when the next render frame drains it.
/// A quick press and release can both happen between two camera samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CameraDelta {
    free: (i32, i32),
    held: (i32, i32),
}

impl CameraDelta {
    pub(crate) fn empty(self) -> bool {
        self == Self::default()
    }

    pub(crate) fn counts(self, rmb_gain: f32) -> (f32, f32) {
        // Never round single-count mouse movements to integral counts.
        let axis = |a: i32, b: i32| a as f32 + b as f32 * rmb_gain;
        (axis(self.free.0, self.held.0), axis(self.free.1, self.held.1))
    }

    pub(crate) fn has_held_motion(self) -> bool {
        self.held != (0, 0)
    }
}

fn right_look(latched: u32, swallowed: u32, on_foot: bool, fishing: bool) -> bool {
    on_foot && !fishing && latched & !swallowed & (1 << 2) != 0
}

#[derive(Default)]
struct CameraMotion {
    pending: VecDeque<(u64, i32, i32, bool)>,
    /// `(block, when, delta)` of the last hand-out, for the second camera.
    blend: Option<(usize, u64, CameraDelta)>,
}

impl CameraMotion {
    fn discard_stale(&mut self, now: u64) {
        while self
            .pending
            .front()
            .is_some_and(|&(at, ..)| now.saturating_sub(at) >= LIVE_US)
        {
            self.pending.pop_front();
        }
    }

    fn take(&mut self, block: usize, now: u64, had_look: bool) -> CameraDelta {
        if let Some((previous, at, delta)) = self.blend
            && block != 0
            && previous != 0
            && block != previous
            && now.saturating_sub(at) < BLEND_US
        {
            return delta;
        }
        if !had_look {
            self.pending.clear();
        }
        self.discard_stale(now);
        let mut delta = CameraDelta::default();
        for (_, x, y, aimed) in self.pending.drain(..) {
            let pair = if aimed { &mut delta.held } else { &mut delta.free };
            pair.0 = pair.0.wrapping_add(x);
            pair.1 = pair.1.wrapping_add(y);
        }
        self.blend = Some((block, now, delta));
        delta
    }
}

/// While Windows moves or resizes a window, the cursor belongs on its non-client
/// frame. Clipping it to the client on each WM_MOVE pushes it (and the window)
/// down again. The input poller must respect the same suspension as the window.
struct SizeMove(AtomicBool);

impl SizeMove {
    fn on_message(&self, message: u32, release: impl FnOnce()) {
        match message {
            wm::WM_ENTERSIZEMOVE => {
                self.0.store(true, Ordering::Release);
                release();
            }
            // Let the next poll re-evaluate focus, F6 and any open UI.
            wm::WM_EXITSIZEMOVE | wm::WM_NCDESTROY => self.0.store(false, Ordering::Release),
            _ => {}
        }
    }

    fn permits(&self, requested: bool) -> bool {
        requested && !self.0.load(Ordering::Acquire)
    }
}

static SIZE_MOVE: SizeMove = SizeMove(AtomicBool::new(false));
static GAME_HWND: AtomicUsize = AtomicUsize::new(0);
static MOTION: Mutex<CameraMotion> = Mutex::new(CameraMotion {
    pending: VecDeque::new(),
    blend: None,
});
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
static LAST_RIGHT_STICK_KEY_US: AtomicU64 = AtomicU64::new(0);
static WHEEL_DX: AtomicI32 = AtomicI32::new(0);
static WHEEL_DY: AtomicI32 = AtomicI32::new(0);
static STICK_DX: AtomicI32 = AtomicI32::new(0);
static STICK_DY: AtomicI32 = AtomicI32::new(0);
static MENU_DX: AtomicI32 = AtomicI32::new(0);
static MENU_DY: AtomicI32 = AtomicI32::new(0);
// Low word: normal net scroll. High word: signed run in the latest
// direction, so an up-tick brakes even inside a coalesced down burst.
static MNK_WHEEL_ACCUM: AtomicU64 = AtomicU64::new(0);
static PROMPT_WHEEL: AtomicBool = AtomicBool::new(false);
static PROMPT_DX: AtomicI32 = AtomicI32::new(0);
static PROMPT_DY: AtomicI32 = AtomicI32::new(0);
static PROMPT_PREV_BUTTONS: AtomicU32 = AtomicU32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
/// True while `Alt` is held to route raw mouse motion directly to the virtual
/// analog Right Stick (`pad.right_x / right_y`) for dual-stick minigames.
static ALT_STICK_OVERRIDE: AtomicBool = AtomicBool::new(false);
/// True while RMB is held in `VehicleSeat::Driver` (precision aim damping without triggering LB).
static DRIVER_AIMING: AtomicBool = AtomicBool::new(false);
/// The player has not let the mouse go with F6.
static USER_WANTS: AtomicBool = AtomicBool::new(true);
/// The mouse buttons the window's messages have seen down (bit = virtual key 1, 2, 4).
static LATCHED: AtomicU32 = AtomicU32::new(0);
/// Buttons held when the mouse was taken: not given to the title until let go.
static SWALLOWED: AtomicU32 = AtomicU32::new(0);
/// The weapon wheel's stick, from the mouse, and whether the wheel was open.
static WHEEL: Mutex<(f32, f32, bool)> = Mutex::new((0.0, 0.0, false));
/// Analog Right-Stick accumulator driven by raw mouse motion during dual-stick
/// minigames (`Alt` override or camera-locked minigames where `look_pull` pauses).
static STICK_MOUSE: Mutex<(f32, f32, bool)> = Mutex::new((0.0, 0.0, false));

const RIGHT_STICK_KEY_LATCH_US: u64 = 3_500_000;
const LOOK_CAMERA_PAUSED_US: u64 = 150_000;

pub fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// Drains mouse button rising edges and raw motion deltas since the last poll for live UI prompt switching.
pub(super) fn take_prompt_mouse() -> (bool, i32, i32) {
    let cur = LATCHED.load(Ordering::Relaxed) & !SWALLOWED.load(Ordering::Relaxed);
    let prev = PROMPT_PREV_BUTTONS.swap(cur, Ordering::Relaxed);
    let scrolled = PROMPT_WHEEL.swap(false, Ordering::Relaxed);
    let clicked = (cur & !prev) != 0 || scrolled;
    let dx = PROMPT_DX.swap(0, Ordering::Relaxed);
    let dy = PROMPT_DY.swap(0, Ordering::Relaxed);
    (clicked, dx, dy)
}

/// Whether `Alt` or active wheel reeling is steering the virtual Right Stick
/// (pausing `look_returned` camera look while active).
pub fn mouse_right_stick_override_active() -> bool {
    ALT_STICK_OVERRIDE.load(Ordering::Relaxed) || reel::moving()
}

fn look_camera_paused_for_minigame(now: u64) -> bool {
    if !mousehook::active()
        || !mouse_captured()
        || !mousehook::gameplay_live()
        || mousehook::cached_radial_wheel_active()
    {
        return false;
    }
    let last_look = LAST_LOOK_US.load(Ordering::Relaxed);
    last_look != 0 && now.saturating_sub(last_look) >= LOOK_CAMERA_PAUSED_US
}

/// A real, captured right-button hold. Swallow the menu's clicks and
/// never interpret a fishing or driver control as on-foot aim.
pub(crate) fn story_aim_held() -> bool {
    native_mouse_enabled() && mouse_captured() && !super::pressure::active() && !driver_aim_held() && right_look(
        LATCHED.load(Ordering::Relaxed),
        SWALLOWED.load(Ordering::Relaxed),
        true,
        reel::active(),
    )
}

/// Whether right-click precision aim is held in the driver's seat.
pub fn driver_aim_held() -> bool {
    DRIVER_AIMING.load(Ordering::Relaxed)
}

pub(crate) fn clear_camera_motion() {
    let mut motion = lock(&MOTION);
    motion.pending.clear();
    motion.blend = None;
}

/// Keep individual raw-mouse packets recent across a camera hitch (`LIVE_US`),
/// and replay the same motion to the title's second look camera during a blend
/// (`BLEND_US`).
pub(crate) fn take_mouse_delta_for_block(block: usize) -> CameraDelta {
    if !mouse_captured() {
        clear_camera_motion();
        return CameraDelta::default();
    }
    let mut motion = lock(&MOTION);
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    motion.take(block, now, last != 0)
}

const MNK_PREV_PROC: windows_sys::core::PCWSTR = windows_sys::core::w!("kn.mnk_prev");

extern "system" fn mnk_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if hwnd as usize == GAME_HWND.load(Ordering::Relaxed) {
        SIZE_MOVE.on_message(message, || apply_capture(false));
    }
    let settings_open = crate::settings::is_open();
    if settings_open {
        if mouse_captured() {
            apply_capture(false);
        }
        if message == wm::WM_SETCURSOR && (lparam & 0xffff) == wm::HTCLIENT as isize {
            // SAFETY: plain cursor calls on the window's thread.
            unsafe {
                wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW));
            }
            return 1;
        }
        // When `mnk` is active (or in pure pad mode where `mouse::handle_window_message`
        // is off), route F10 mouse interactions directly and consume them.
        if enabled() || !super::mouse::mnk_enabled() {
            match message {
                wm::WM_CANCELMODE | wm::WM_KILLFOCUS | wm::WM_CAPTURECHANGED | wm::WM_SIZE => {
                    crate::settings::on_mouse_release(None);
                }
                wm::WM_MOUSEMOVE => {
                    if let Some((nx, ny)) = super::mouse::client_norm(hwnd, lparam) {
                        crate::settings::on_mouse_motion(nx, ny, wparam & 1 != 0);
                    }
                    return 0;
                }
                wm::WM_LBUTTONDOWN => {
                    LATCHED.fetch_or(1 << 1, Ordering::Relaxed);
                    SWALLOWED.fetch_or(1 << 1, Ordering::Relaxed);
                    if let Some((nx, ny)) = super::mouse::client_norm(hwnd, lparam) {
                        crate::settings::on_mouse_click(nx, ny);
                    }
                    return 0;
                }
                wm::WM_LBUTTONUP => {
                    crate::settings::on_mouse_release(super::mouse::client_norm(hwnd, lparam).map(|p| p.0));
                    LATCHED.fetch_and(!(1 << 1), Ordering::Relaxed);
                    SWALLOWED.fetch_and(!(1 << 1), Ordering::Relaxed);
                    return 0;
                }
                wm::WM_RBUTTONDOWN => {
                    LATCHED.fetch_or(1 << 2, Ordering::Relaxed);
                    SWALLOWED.fetch_or(1 << 2, Ordering::Relaxed);
                    crate::settings::on_mouse_right_click();
                    return 0;
                }
                wm::WM_RBUTTONUP => {
                    LATCHED.fetch_and(!(1 << 2), Ordering::Relaxed);
                    SWALLOWED.fetch_and(!(1 << 2), Ordering::Relaxed);
                    return 0;
                }
                wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN | wm::WM_INPUT => {
                    return 0;
                }
                wm::WM_MBUTTONUP => {
                    LATCHED.fetch_and(!(1 << 4), Ordering::Relaxed);
                    SWALLOWED.fetch_and(!(1 << 4), Ordering::Relaxed);
                    return 0;
                }
                wm::WM_XBUTTONUP => {
                    let bit = match (wparam >> 16) as u16 {
                        1 => 1 << 5,
                        2 => 1 << 6,
                        _ => 0,
                    };
                    if bit != 0 {
                        LATCHED.fetch_and(!bit, Ordering::Relaxed);
                        SWALLOWED.fetch_and(!bit, Ordering::Relaxed);
                    }
                    return 0;
                }
                wm::WM_MOUSEWHEEL => {
                    let delta = ((wparam >> 16) as u16) as i16;
                    crate::settings::on_mouse_wheel(i32::from(delta));
                    return 0;
                }
                _ => {}
            }
        }
    } else if enabled() {
        crate::mapmouse::on_message(hwnd, message, wparam, lparam);
        if message == wm::WM_MOUSEWHEEL {
            if mousehook::is_map_active() && crate::mapmouse::enabled() {
                return 0;
            }
            if mouse_captured() {
                let delta = ((wparam >> 16) as u16) as i16;
                if super::pressure::wheel(wparam) {
                    PROMPT_WHEEL.store(true, Ordering::Relaxed);
                    return 0;
                }
                // Keep physical direction until we know which control owns it.
                let _ = MNK_WHEEL_ACCUM.fetch_update(Ordering::Relaxed, Ordering::Relaxed,
                    |prev| Some(reel::wheel_packet(prev, delta)));
                PROMPT_WHEEL.store(true, Ordering::Relaxed);
                return 0;
            }
        }
    }

    // SAFETY: forwards to the previous window procedure stored at `register_raw_mouse`.
    unsafe {
        let prev = wm::GetPropW(hwnd, MNK_PREV_PROC);
        if message == wm::WM_NCDESTROY {
            wm::RemovePropW(hwnd, MNK_PREV_PROC);
        }
        let prev = std::mem::transmute::<*mut std::ffi::c_void, wm::WNDPROC>(prev);
        wm::CallWindowProcW(prev, hwnd, message, wparam, lparam)
    }
}

/// Asks for raw mouse input on the title's window (its own thread).
pub(crate) fn register_raw_mouse(hwnd: HWND) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    if hwnd.is_null() {
        return;
    }
    // SAFETY: a plain query.
    if !unsafe { wm::GetParent(hwnd) }.is_null() {
        return;
    }
    // SAFETY: `register_raw_mouse` runs on the window's thread right after `lifecycle::hook`.
    unsafe {
        if wm::GetPropW(hwnd, MNK_PREV_PROC).is_null() {
            let prev = wm::GetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC);
            if prev != 0 && prev != mnk_window_proc as *const () as isize {
                wm::SetPropW(hwnd, MNK_PREV_PROC, prev as *mut std::ffi::c_void);
                wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, mnk_window_proc as *const () as isize);
            }
        }
    }
    if !native_mouse_allowed() {
        return;
    }
    GAME_HWND.store(hwnd as usize, Ordering::Relaxed);
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    // SAFETY: one valid entry for `hwnd`.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "mouse and keyboard: RegisterRawInputDevices failed");
    } else {
        tracing::info!("mouse and keyboard: raw mouse input on the title's window");
    }
}

/// `WM_INPUT`: the mouse's motion, while captured.
pub(crate) fn on_raw_input(lparam: isize) {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT,
        RIM_TYPEMOUSE,
    };
    let mut buf = [0u64; 8];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: a buffer large enough for a mouse's `RAWINPUT` (48 bytes).
    let read = unsafe {
        GetRawInputData(
            lparam as HRAWINPUT,
            RID_INPUT,
            buf.as_mut_ptr().cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return;
    }
    // SAFETY: 8-byte aligned, holds at least the header.
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return;
    }
    // SAFETY: a mouse's data.
    let mouse = unsafe { &raw.data.mouse };
    // Absolute pointers (tablets, remote desktop) give positions, not motion: left out.
    if (mouse.usFlags & MOUSE_MOVE_ABSOLUTE) == 0 && mouse_captured() {
        let (dx, dy) = (mouse.lLastX, mouse.lLastY);
        if dx == 0 && dy == 0 {
            return;
        }
        PROMPT_DX.fetch_add(dx, Ordering::Relaxed);
        PROMPT_DY.fetch_add(dy, Ordering::Relaxed);
        if super::pressure::active() {
            return;
        }
        let radial_wheel = mousehook::cached_radial_wheel_active();
        let game_menu_open = !crate::settings::is_open()
            && !mousehook::is_map_active()
            && !radial_wheel
            && mousehook::is_game_menu_active();
        if !radial_wheel && !game_menu_open && (reel::moving()
            || (reel::reading() && !ALT_STICK_OVERRIDE.load(Ordering::Relaxed)))
        {
            // A reader also pauses the camera. Ordinary mouse movement must
            // not stick on the document axis or replay after closing the page.
            return;
        }
        if radial_wheel {
            WHEEL_DX.fetch_add(dx, Ordering::Relaxed);
            WHEEL_DY.fetch_add(dy, Ordering::Relaxed);
        } else if mouse_right_stick_override_active() {
            STICK_DX.fetch_add(dx, Ordering::Relaxed);
            STICK_DY.fetch_add(dy, Ordering::Relaxed);
        } else if game_menu_open {
            MENU_DX.fetch_add(dx, Ordering::Relaxed);
            MENU_DY.fetch_add(dy, Ordering::Relaxed);
        } else if look_camera_paused_for_minigame(now_us()) {
            STICK_DX.fetch_add(dx, Ordering::Relaxed);
            STICK_DY.fetch_add(dy, Ordering::Relaxed);
        } else if !mousehook::active() || mousehook::gameplay_live() {
            let aimed = right_look(
                LATCHED.load(Ordering::Relaxed),
                SWALLOWED.load(Ordering::Relaxed),
                mousehook::cached_on_foot() && !crate::vr::enabled(),
                reel::active(),
            );
            let mut motion = lock(&MOTION);
            let now = now_us();
            motion.discard_stale(now);
            motion.pending.push_back((now, dx, dy, aimed));
        }
    }
}

/// Keeps the cursor inside the window's client area (1 px in).
pub(crate) fn refresh_cursor_clip(hwnd: HWND) {
    if !SIZE_MOVE.permits(mouse_captured())
        || hwnd.is_null()
        || hwnd as usize != GAME_HWND.load(Ordering::Relaxed)
    {
        return;
    }
    let mut rect = RECT::default();
    // SAFETY: plain queries on a live window.
    unsafe {
        if wm::GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let mut tl = POINT {
            x: rect.left,
            y: rect.top,
        };
        let mut br = POINT {
            x: rect.right,
            y: rect.bottom,
        };
        if ClientToScreen(hwnd, &mut tl) == 0 || ClientToScreen(hwnd, &mut br) == 0 {
            return;
        }
        if br.x - tl.x > 4 && br.y - tl.y > 4 {
            tl.x += 1;
            tl.y += 1;
            br.x -= 1;
            br.y -= 1;
        }
        wm::ClipCursor(&RECT {
            left: tl.x,
            top: tl.y,
            right: br.x,
            bottom: br.y,
        });
        // A polling thread can already be inside ClientToScreen when
        // the window receives WM_ENTERSIZEMOVE and releases its clip.
        if !SIZE_MOVE.permits(mouse_captured()) {
            wm::ClipCursor(std::ptr::null());
        }
    }
}

/// Asks the window's thread to set its cursor again (hidden while captured).
fn notify_window_cursor(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: a posted message to a window of ours.
    unsafe {
        wm::PostMessageW(
            hwnd,
            wm::WM_SETCURSOR,
            hwnd as usize,
            (wm::HTCLIENT as isize) | ((wm::WM_MOUSEMOVE as isize) << 16),
        );
    }
}

/// Takes the mouse or lets it go.
fn apply_capture(capture: bool) {
    let capture = SIZE_MOVE.permits(capture && native_mouse_enabled());
    if CAPTURED.swap(capture, Ordering::SeqCst) == capture {
        return;
    }
    clear_camera_motion();
    WHEEL_DX.store(0, Ordering::Relaxed);
    WHEEL_DY.store(0, Ordering::Relaxed);
    STICK_DX.store(0, Ordering::Relaxed);
    STICK_DY.store(0, Ordering::Relaxed);
    MENU_DX.store(0, Ordering::Relaxed);
    MENU_DY.store(0, Ordering::Relaxed);
    MNK_WHEEL_ACCUM.store(0, Ordering::Relaxed);
    PROMPT_WHEEL.store(false, Ordering::Relaxed);
    super::pressure::suspend();
    reel::suspend();
    let hwnd = GAME_HWND.load(Ordering::Relaxed) as HWND;
    if capture {
        // Buttons already down (the click that took it) stay the player's own.
        SWALLOWED.store(LATCHED.load(Ordering::Relaxed), Ordering::Relaxed);
        refresh_cursor_clip(hwnd);
        tracing::info!("mouse and keyboard: mouse captured");
    } else {
        SWALLOWED.store(0, Ordering::Relaxed);
        DRIVER_AIMING.store(false, Ordering::Relaxed);
        ALT_STICK_OVERRIDE.store(false, Ordering::Relaxed);
        // SAFETY: lets the cursor go.
        unsafe { wm::ClipCursor(std::ptr::null()) };
        tracing::info!(
            cause = mousehook::menu_or_paused_cause(),
            "mouse and keyboard: mouse let go"
        );
    }
    notify_window_cursor(hwnd);
}

pub(super) fn focused() -> bool {
    let hwnd = GAME_HWND.load(Ordering::Relaxed);
    // SAFETY: a plain query.
    hwnd != 0 && unsafe { wm::GetForegroundWindow() } as usize == hwnd
}

/// The window's mouse button messages (the title's thread). Returns true
/// for a click the title is not to see: the one that takes the mouse back.
pub(crate) fn on_button(message: u32, wparam: usize) -> bool {
    let (bit, down) = match message {
        wm::WM_LBUTTONDOWN => (1 << 1, true),
        wm::WM_LBUTTONUP => (1 << 1, false),
        wm::WM_RBUTTONDOWN => (1 << 2, true),
        wm::WM_RBUTTONUP => (1 << 2, false),
        wm::WM_MBUTTONDOWN => (1 << 4, true),
        wm::WM_MBUTTONUP => (1 << 4, false),
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let down = message == wm::WM_XBUTTONDOWN;
            match (wparam >> 16) as u16 {
                1 => (1 << 5, down),
                2 => (1 << 6, down),
                _ => return false,
            }
        }
        _ => return false,
    };
    if down {
        LATCHED.fetch_or(bit, Ordering::Relaxed);
        if !mouse_captured() {
            SWALLOWED.fetch_or(bit, Ordering::Relaxed);
        }
    } else {
        LATCHED.fetch_and(!bit, Ordering::Relaxed);
        SWALLOWED.fetch_and(!bit, Ordering::Relaxed);
    }
    if super::pressure::active() && bit & ((1 << 1) | (1 << 2)) != 0 {
        return true;
    }
    // A left click in the window while the player let the mouse go takes it back.
    if message == wm::WM_LBUTTONDOWN && !mouse_captured() && !USER_WANTS.load(Ordering::Relaxed) {
        USER_WANTS.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

/// The window lost the focus: no button-up messages are coming.
pub(crate) fn on_focus_lost() {
    super::driver_prompt(false, 0);
    LAST_RIGHT_STICK_KEY_US.store(0, Ordering::Relaxed);
    LATCHED.store(0, Ordering::Relaxed);
    DRIVER_AIMING.store(false, Ordering::Relaxed);
    crate::mapmouse::on_focus_lost();
    apply_capture(false);
}

/// F6: let the mouse go, or take it back.
pub(crate) fn toggle_capture() {
    let wants = !USER_WANTS.load(Ordering::Relaxed);
    USER_WANTS.store(wants, Ordering::Relaxed);
    tracing::info!(wants, "mouse and keyboard: F6");
}

/// The mouse buttons as the pad, by seat, and the weapon wheel's / minigame's stick.
#[cfg(test)]
fn mouse_pad(seat: VehicleSeat) -> PadState {
    mouse_pad_with(
        seat,
        mouse_right_stick_override_active() || look_camera_paused_for_minigame(now_us()),
    )
}

fn mouse_pad_with(seat: VehicleSeat, mouse_stick: bool) -> PadState {
    mouse_pad_for_seat(&BINDINGS, seat == VehicleSeat::Driver, is_flying_seat(seat), mouse_stick)
}

fn mouse_pad_for_seat(b: &Bindings, driving: bool, flying: bool, mouse_stick: bool) -> PadState {
    let mut pad = PadState::default();
    let wheel = mouse_captured() && mousehook::cached_radial_wheel_active();
    {
        let mut w = lock(&WHEEL);
        if wheel {
            let (dx, dy) = (
                WHEEL_DX.swap(0, Ordering::AcqRel),
                WHEEL_DY.swap(0, Ordering::AcqRel),
            );
            let (mut x, mut y) = (w.0 + dx as f32 * *WHEEL_SENS, w.1 - dy as f32 * *WHEEL_SENS);
            let len = (x * x + y * y).sqrt();
            if len > 1.0 {
                (x, y) = (x / len, y / len);
            }
            *w = (x, y, true);
            if len >= WHEEL_DEADZONE {
                // Pushed all the way toward the sector.
                (pad.right_x, pad.right_y) = (x / len, y / len);
            }
        } else if w.2 {
            // The wheel closed: what the mouse did on it does not turn the camera.
            *w = (0.0, 0.0, false);
            WHEEL_DX.store(0, Ordering::Relaxed);
            WHEEL_DY.store(0, Ordering::Relaxed);
            clear_camera_motion();
        }
    }
    {
        let mut s = lock(&STICK_MOUSE);
        if mouse_captured() && !wheel && mouse_stick {
            // Also drain any recent unconsumed motion packets queued just before
            // `look_pull` paused or `Alt` was pressed.
            let (qdx, qdy) = {
                let mut motion = lock(&MOTION);
                motion
                    .pending
                    .drain(..)
                    .fold((0i32, 0i32), |(ax, ay), (_, x, y, _)| {
                        (ax.wrapping_add(x), ay.wrapping_add(y))
                    })
            };
            let dx = STICK_DX.swap(0, Ordering::AcqRel).wrapping_add(qdx);
            let dy = STICK_DY.swap(0, Ordering::AcqRel).wrapping_add(qdy);
            let (x, y) = normalize_stick(
                s.0 + dx as f32 * *WHEEL_SENS,
                s.1 - dy as f32 * *WHEEL_SENS,
            );
            *s = (x, y, true);
            (pad.right_x, pad.right_y) = (x, y);
        } else if s.2 {
            *s = (0.0, 0.0, false);
            STICK_DX.store(0, Ordering::Relaxed);
            STICK_DY.store(0, Ordering::Relaxed);
            clear_camera_motion();
        }
    }
    if !mouse_captured() {
        DRIVER_AIMING.store(false, Ordering::Relaxed);
        return pad;
    }
    let held = LATCHED.load(Ordering::Relaxed) & !SWALLOWED.load(Ordering::Relaxed);
    let (lmb, rmb, mmb) = (held & 1 << 1 != 0, held & 1 << 2 != 0, held & 1 << 4 != 0);
    let mouse_held = |vk: u8| matches!(vk, 1..=6) && (held & (1 << vk)) != 0;
    let mut mmb_bound = false;
    for &(vk, bit) in &b.buttons {
        if matches!(vk, 4..=6) && (held & (1 << vk)) != 0 && !(flying && b.flight.claims(vk)) {
            if vk == 4 {
                mmb_bound = true;
            }
            let mapped = if driving {
                driver_remap_button(vk, bit, false, false)
            } else {
                Some(bit)
            };
            if let Some(mapped_bit) = mapped {
                pad.buttons |= mapped_bit;
            }
        }
    }
    if mmb && !mmb_bound && !(flying && b.flight.claims(4)) {
        pad.buttons |= RIGHT_STICK;
    }
    if driving {
        // In this build, holding `LEFT_SHOULDER` (`LB`) always opens the `Tab`
        // radial weapon/equipment/radio wheel (`hud_quick_select`), even in a
        // vehicle. Leave `LB` exclusively to `Tab`, apply precision camera
        // damping while RMB is held, and fire drive-by weapons with LMB (`RB`).
        DRIVER_AIMING.store(!wheel && rmb, Ordering::Relaxed);
        if !wheel && lmb {
            pad.buttons |= RIGHT_SHOULDER;
        }
    } else {
        DRIVER_AIMING.store(false, Ordering::Relaxed);
        let lmb_flight_claimed = flying && b.flight.claims(1);
        let rmb_flight_claimed = flying && b.flight.claims(2);
        pad.left_trigger = if rmb && !rmb_flight_claimed { 1.0 } else { 0.0 };
        pad.right_trigger = if lmb && !lmb_flight_claimed { 1.0 } else { 0.0 };
        if flying {
            if b.flight.throttle_up.iter().any(|&vk| mouse_held(vk)) {
                pad.right_trigger = 1.0;
            }
            if b.flight.throttle_down.iter().any(|&vk| mouse_held(vk)) {
                pad.left_trigger = 1.0;
            }
            if b.flight.yaw_left.iter().any(|&vk| mouse_held(vk)) {
                pad.buttons |= X;
            }
            if b.flight.yaw_right.iter().any(|&vk| mouse_held(vk)) {
                pad.buttons |= B;
            }
            if b.flight.fire.iter().any(|&vk| mouse_held(vk)) {
                pad.buttons |= RIGHT_SHOULDER;
            }
            if b.flight.gear.iter().any(|&vk| mouse_held(vk)) {
                pad.buttons |= LEFT_STICK;
            }
        }
    }
    pad
}

/// A single input can press both stick buttons on the same poll. Keep
/// this separate from normal LS/RS binds: no vehicle horn, menu actions
/// or changes to the individual Shift and Ctrl prompts. A custom file
/// without a Focus entry keeps its existing assignments.
fn focus_shortcut(
    b: &Bindings,
    keys: &[KeyState],
    mouse_mask: u32,
    seat: VehicleSeat,
    gameplay: bool,
) -> u32 {
    if gameplay
        && seat == VehicleSeat::None
        && b.focus.iter().any(|&vk| {
            if matches!(vk, 1..=6) {
                mouse_mask & (1 << vk) != 0
            } else {
                keys.iter().any(|k| same_key(vk, k.virtual_key))
            }
        })
    {
        LEFT_STICK | RIGHT_STICK
    } else {
        0
    }
}

/// One poll's stand-in pad from the keys and the mouse; also takes the mouse
/// or lets it go for what is on the screen.
pub(super) fn pad(keys: &[KeyState], pad_stick: bool, has_focus: bool) -> PadState {
    let settings_open = crate::settings::is_open();
    let map_open = mousehook::is_map_active();
    let wheel_open = mousehook::cached_radial_wheel_active();
    let game_menu_open =
        !settings_open && !map_open && !wheel_open && mousehook::is_game_menu_active();
    let release_for_map = map_open && !crate::mapmouse::wheel_only();
    let release_for_ui = settings_open
        || release_for_map
        || (mousehook::is_menu_or_paused() && !game_menu_open && !map_open);
    let active_capture =
        SIZE_MOVE.permits(USER_WANTS.load(Ordering::Relaxed) && has_focus && !release_for_ui);
    apply_capture(active_capture);

    let now = now_us();
    let alt_held = active_capture && any_alt_held(keys);
    ALT_STICK_OVERRIDE.store(alt_held, Ordering::Relaxed);
    let look_paused = look_camera_paused_for_minigame(now);

    let mdx = MENU_DX.swap(0, Ordering::Relaxed);
    let mdy = MENU_DY.swap(0, Ordering::Relaxed);
    let packet = MNK_WHEEL_ACCUM.swap(0, Ordering::Relaxed);
    let physical = (packet >> 32) as i32;
    let wheel = if packet != 0 && super::mouse::wheel_invert() {
        (packet as i32).saturating_neg()
    } else {
        packet as i32
    };
    let held_latched = if active_capture {
        LATCHED.load(Ordering::Relaxed) & !SWALLOWED.load(Ordering::Relaxed)
    } else {
        0
    };
    let mouse_mb = (if held_latched & (1 << 1) != 0 { 1 << 0 } else { 0 })
        | (if held_latched & (1 << 2) != 0 { 1 << 1 } else { 0 })
        | (if held_latched & (1 << 5) != 0 { 1 << 3 } else { 0 })
        | (if held_latched & (1 << 6) != 0 { 1 << 4 } else { 0 });

    let read_held = active_capture && reading_fallback(keys, &BINDINGS) && reel::can_read();
    // A reader may be hosted in a title menu. F5 redirects only the
    // wheel; keep all menu clicks and keyboard navigation as they were.
    let read_in_menu = game_menu_open && read_held && mouse_captured()
        && mousehook::vehicle_seat() == VehicleSeat::None && !kn_gpu::pipeline::holding_input();
    let (game_menu_btns, menu_swallow_mb) = super::mouse::poll_game_menu_mouse(
        game_menu_open,
        mdx,
        mdy,
        if read_in_menu { 0 } else { wheel },
        mouse_mb,
        alt_held || read_in_menu,
        now,
    );
    if menu_swallow_mb != 0 {
        let mut swallow_bits = 0u32;
        if menu_swallow_mb & (1 << 0) != 0 {
            swallow_bits |= 1 << 1;
        }
        if menu_swallow_mb & (1 << 1) != 0 {
            swallow_bits |= 1 << 2;
        }
        SWALLOWED.fetch_or(swallow_bits & LATCHED.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    let further = |a: f32, b: f32| if b.abs() > a.abs() { b } else { a };

    if let Some(menu_btns) = game_menu_btns {
        super::driver_prompt(false, 0);
        LAST_RIGHT_STICK_KEY_US.store(0, Ordering::Relaxed);
        DRIVER_AIMING.store(false, Ordering::Relaxed);
        lock(&MNK_WHEEL_PHONE).step(Instant::now(), false, false, false);
        let _ = super::mouse::filter_vehicle_steering(0.0, false);
        let k = stand_in_pad_with_state(keys, VehicleSeat::None, DriverStickMode::Driving, false, false);
        let m_stick = if alt_held {
            mouse_pad_with(VehicleSeat::None, true)
        } else {
            PadState::default()
        };
        let menu_pad = PadState {
            buttons: k.buttons | menu_btns,
            left_trigger: 0.0,
            right_trigger: 0.0,
            left_x: k.left_x,
            left_y: k.left_y,
            right_x: further(k.right_x, m_stick.right_x),
            right_y: further(k.right_y, m_stick.right_y),
        };
        if read_in_menu {
            return reel::poll(now, physical, reel::Context {
                captured_play: true,
                menu: true,
                seat: VehicleSeat::None,
                zoom: false,
                alt: false,
                read_held: true,
                direct_stick: pad_stick || k.right_x != 0.0 || k.right_y != 0.0,
            }).apply(menu_pad);
        }
        reel::suspend();
        return menu_pad;
    }

    let seat = mousehook::vehicle_seat();
    let kb_driving = super::mouse::keyboard_driving_wanted();
    let in_driver_seat = seat == VehicleSeat::Driver;
    let last_rs_key = LAST_RIGHT_STICK_KEY_US.load(Ordering::Relaxed);
    let latch = in_driver_seat && kb_driving && active_capture && !map_open && !wheel_open;
    if !latch && last_rs_key != 0 {
        LAST_RIGHT_STICK_KEY_US.store(0, Ordering::Relaxed);
    }
    let rs_recent = latch && last_rs_key != 0
        && now.saturating_sub(last_rs_key) <= RIGHT_STICK_KEY_LATCH_US;
    let mut mode = driver_mode(kb_driving, alt_held, look_paused, rs_recent);
    let at_wheel = seat == VehicleSeat::Driver && mode != DriverStickMode::DualStick;
    let cinematic = at_wheel && crate::vehicle::is_cinematic_camera_active();
    let phone_open = if at_wheel && !cinematic && super::mouse::wheel_phone_back_enabled() {
        let (up_held, phone_in) =
            mnk_up_and_phone_input(keys, &BINDINGS, *BINDINGS_ONLY, held_latched);
        lock(&MNK_WHEEL_PHONE).step(Instant::now(), true, up_held, phone_in)
    } else {
        lock(&MNK_WHEEL_PHONE).step(Instant::now(), false, false, false);
        false
    };

    let mut k = stand_in_pad_with_state(keys, seat, mode, cinematic, phone_open);
    if in_driver_seat && (k.right_x != 0.0 || k.right_y != 0.0) {
        if latch {
            LAST_RIGHT_STICK_KEY_US.store(now.max(1), Ordering::Relaxed);
        }
        // Upgrade this very first `I/J/K/L` poll to `DualStick` immediately if we
        // weren't already in `DualStick` mode.
        if mode != DriverStickMode::DualStick {
            mode = DriverStickMode::DualStick;
            lock(&MNK_WHEEL_PHONE).step(Instant::now(), false, false, false);
            k = stand_in_pad_with_state(keys, seat, mode, false, false);
        }
    }

    if super::pressure::active() {
        // The two selectors must not also press their normal 100% triggers.
        // An automatic text/rod match cannot consume the minigame's wheel.
        reel::suspend();
        k.buttons |= mouse_pad_with(seat, false).buttons;
        let _ = super::mouse::wheel_buttons(0, now, false);
        return super::pressure::apply(k);
    }

    let mut m = mouse_pad_with(seat, (alt_held || (look_paused && !reel::reading())) && !reel::moving());
    let left_trigger = further(k.left_trigger, m.left_trigger);
    let right_trigger = further(k.right_trigger, m.right_trigger);
    let zooming_scope = super::mouse::scroll_scope_zoom()
        && seat != VehicleSeat::Driver
        && !is_flying_seat(seat)
        && left_trigger > 0.5
        && super::mouse::currently_through_scope();
    let contextual = reel::poll(now, physical, reel::Context {
        captured_play: active_capture && mouse_captured() && !wheel_open && !map_open
            && !settings_open && !kn_gpu::pipeline::holding_input(),
        menu: false,
        seat,
        zoom: zooming_scope,
        alt: alt_held,
        read_held,
        direct_stick: pad_stick || k.right_x != 0.0 || k.right_y != 0.0,
    });
    if reel::reading() && !alt_held {
        // mouse_pad_with ran before this poll discovered the first reader
        // frame. Discard only its stale vertical motion, never I/K or a pad.
        m.right_y = 0.0;
    }
    let wheel_btns = super::mouse::wheel_buttons(contextual.remaining_wheel(wheel), now, zooming_scope);
    let steer_active = seat == VehicleSeat::Driver
        && mode != DriverStickMode::DualStick
        && !wheel_open
        && !map_open;
    super::driver_prompt(
        steer_active && !phone_open && !cinematic && !settings_open && !game_menu_open,
        k.buttons | m.buttons,
    );
    let left_x = super::mouse::filter_vehicle_steering(k.left_x, steer_active);

    let mut buttons = k.buttons | m.buttons | wheel_btns;
    buttons |= focus_shortcut(
        &BINDINGS,
        keys,
        held_latched,
        seat,
        active_capture && !game_menu_open && !settings_open && !map_open && !wheel_open,
    );
    let mut left_trigger = left_trigger;
    let mut right_trigger = right_trigger;
    if map_open {
        let map_pad = crate::mapmouse::pad();
        if map_pad.a {
            buttons |= A;
        }
        if map_pad.b {
            buttons |= B;
        }
        if map_pad.x {
            buttons |= X;
        }
        if map_pad.left_shoulder {
            buttons |= LEFT_SHOULDER;
        }
        if map_pad.right_shoulder {
            buttons |= RIGHT_SHOULDER;
        }
        if map_pad.left_trigger {
            left_trigger = 1.0;
        }
        if map_pad.right_trigger {
            right_trigger = 1.0;
        }
    }

    contextual.apply(PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y: k.left_y,
        right_x: further(k.right_x, m.right_x),
        right_y: further(k.right_y, m.right_y),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_move_releases_and_blocks_clipping_until_the_drag_ends() {
        let gate = SizeMove(AtomicBool::new(false));
        let mut captured = true;
        gate.on_message(wm::WM_ENTERSIZEMOVE, || {
            assert!(!gate.permits(true));
            captured = false;
        });
        assert!(!captured);
        for message in [wm::WM_MOVE, wm::WM_SIZE, wm::WM_INPUT, wm::WM_MOVE] {
            gate.on_message(message, || panic!("unexpected release"));
            assert!(!gate.permits(true), "poll or clip during drag");
        }
        gate.on_message(wm::WM_EXITSIZEMOVE, || panic!("unexpected release"));
        assert!(!gate.permits(false), "F6, focus or UI still owns the cursor");
        assert!(gate.permits(true));
        gate.on_message(wm::WM_ENTERSIZEMOVE, || {});
        gate.on_message(wm::WM_NCDESTROY, || {});
        assert!(gate.permits(true), "a replacement window can capture again");
    }

    #[test]
    fn bindings_with_a_byte_order_mark_are_read() {
        let with = format!("\u{feff}{DEFAULT_BINDINGS}");
        let a = parse(&with).expect("read with a byte-order mark");
        let b = parse(DEFAULT_BINDINGS).expect("the defaults");
        assert_eq!(a.buttons.len(), b.buttons.len());
    }

    fn held(vks: &[u8]) -> Vec<KeyState> {
        vks.iter()
            .map(|&vk| KeyState {
                scan_code: LETTER_POSITIONS
                    .iter()
                    .find_map(|&(scan, letter)| (letter == vk).then_some(scan))
                    .unwrap_or(0),
                virtual_key: vk,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn default_bindings_parse_title_layout_and_prompt_keys() {
        let b = parse(DEFAULT_BINDINGS).unwrap();
        assert!(b.buttons.contains(&(0x20, A)), "Space -> A (Jump / Handbrake)");
        assert!(b.buttons.contains(&(0x0D, A)), "Enter -> A (Confirm)");
        assert!(b.buttons.contains(&(0x10, LEFT_STICK)), "Shift -> LEFT_STICK (Sprint)");
        assert!(b.buttons.contains(&(0x11, RIGHT_STICK)), "Ctrl -> RIGHT_STICK (Crouch)");
        assert!(b.buttons.contains(&(0x04, RIGHT_STICK)), "Mouse3 -> RIGHT_STICK");
        assert!(b.buttons.contains(&(b'R', X)), "R -> pad X (reload)");
        assert!(b.buttons.contains(&(0x05, X)), "Mouse4 -> pad X");
        assert!(b.buttons.contains(&(b'X', B)), "X -> pad B");
        assert_eq!(b.axes[5], vec![b'W']);

        let controls = bound_controls(&b);
        let keys_for = |c: PadControl| -> Vec<u8> {
            controls
                .iter()
                .find(|(ctrl, _)| *ctrl == c)
                .map(|(_, ks)| ks.clone())
                .unwrap_or_default()
        };
        assert_eq!(keys_for(PadControl::A), vec![0x20, 0x0D]);
        assert_eq!(keys_for(PadControl::LeftStick), vec![0x10]);
        assert_eq!(keys_for(PadControl::RightStick), vec![0x11, 0x04]);
        assert_eq!(keys_for(PadControl::X), vec![b'R', 0x05]);
        assert_eq!(keys_for(PadControl::B), vec![b'X', VK_BACK]);
        assert_eq!(keys_for(PadControl::RightStickUp), vec![b'I']);
        assert_eq!(keys_for(PadControl::RightStickDown), vec![b'K']);
        assert_eq!(keys_for(PadControl::RightStickLeft), vec![b'J']);
        assert_eq!(keys_for(PadControl::RightStickRight), vec![b'L']);
    }

    #[test]
    fn reload_has_one_button_and_custom_bindings_take_precedence() {
        let default = parse(DEFAULT_BINDINGS).unwrap();
        let old = parse("X = X, Mouse4\nB = R, Backspace\n").unwrap();
        for seat in [
            VehicleSeat::None,
            VehicleSeat::Passenger,
            VehicleSeat::Driver,
        ] {
            for only in [false, true] {
                for (layout, reload, back) in [(&default, b'R', b'X'), (&old, b'X', b'R')] {
                    let eval = |keys: &[u8]| stand_in_pad_with(&held(keys), layout, only, seat);
                    assert_eq!(eval(&[reload]).buttons, X);
                    assert_eq!(eval(&[reload, b'W']).buttons, X);
                    assert_eq!(eval(&[back]).buttons, B);
                    assert_eq!(eval(&[VK_BACK]).buttons, B);
                    assert_eq!(eval(&[]).buttons, 0);
                }
            }
        }
        let partial = parse("Focus = T\n").unwrap();
        let eval = |key| stand_in_pad_with(&held(&[key]), &partial, false, VehicleSeat::None);
        assert_eq!(eval(b'R').buttons, X);
        assert_eq!(eval(b'X').buttons, B);
    }

    #[test]
    fn legacy_reload_labels_use_the_actual_bindings_and_keep_other_prompts() {
        let controls = legacy_prompt_keys(&[
            (b'P', X), (5, X), (b'K', B), (VK_BACK, B),
            (b'Q', RIGHT_SHOULDER), (VK_TAB, LEFT_SHOULDER),
        ]);
        let keys = |c| {
            &controls
                .iter()
                .find(|(control, _)| *control == c)
                .unwrap()
                .1
        };
        assert_eq!(keys(PadControl::X), &[b'P', 5]);
        assert_eq!(keys(PadControl::B), &[b'K', VK_BACK]);
        assert_eq!(keys(PadControl::RightShoulder), b"Q");
        assert_eq!(keys(PadControl::LeftShoulder), &[VK_TAB]);
        assert_eq!(keys(PadControl::A), &[VK_RETURN]);
        assert_eq!(controls.len(), PadControl::ALL.len());
    }

    #[test]
    fn excavator_travel_steering_boom_and_claw_are_independent() {
        let cfg = parse(DEFAULT_BINDINGS).unwrap();
        // Exhaust all chords, including direction reversal, both modifiers,
        // full steering during travel, and gripping while operating the arm.
        for only in [false, true] {
            for (shift, ctrl) in [(0x10, 0x11), (0xA0, 0xA2), (0xA1, 0xA3)] {
                let keys = [b'W', b'S', b'A', b'D', shift, ctrl, b'Q'];
                for mask in 0u8..128 {
                    let pressed: Vec<_> = keys.iter().enumerate()
                        .filter_map(|(i, &k)| (mask & (1 << i) != 0).then_some(k)).collect();
                    let on = |i: u8| f32::from((mask >> i) & 1);
                    let pad = stand_in_pad_with(&held(&pressed), &cfg, only, VehicleSeat::Driver);
                    assert_eq!(pad, PadState {
                        left_trigger: on(1),
                        right_trigger: on(0),
                        left_x: on(3) - on(2),
                        left_y: on(4) - on(5),
                        buttons: if mask & 64 != 0 { RIGHT_SHOULDER } else { 0 },
                        ..Default::default()
                    }, "keys {pressed:?}, bindings_only={only}");
                }
            }
        }
    }

    #[test]
    fn excavator_keeps_custom_drive_keys_and_releases_on_the_same_poll() {
        let b = parse("MoveUp = U\nMoveDown = O\nMoveLeft = A\nMoveRight = D\nRB = Q\nLS = Shift\nRS = Ctrl").unwrap();
        let poll = |keys: &[u8]| stand_in_pad_with(&held(keys), &b, true, VehicleSeat::Driver);
        for (keys, lt, rt, y) in [
            (b"U".as_slice(), 0., 1., 0.),
            (&[b'U', 0xA0], 0., 1., 1.),
            (&[0xA0], 0., 0., 1.),
            (&[b'O', 0xA0], 1., 0., 1.),
            (b"O", 1., 0., 0.),
            (&[0xA3], 0., 0., -1.),
            (b"", 0., 0., 0.),
        ] {
            let p = poll(keys);
            assert_eq!((p.buttons, p.left_trigger, p.right_trigger, p.left_y), (0, lt, rt, y));
        }
        let default = parse(DEFAULT_BINDINGS).unwrap();
        for (key, brake, gas) in [(b'C', 0., 1.), (b'Z', 1., 0.)] {
            let p = stand_in_pad_with(&held(&[key]), &default, false, VehicleSeat::Driver);
            assert_eq!((p.left_trigger, p.right_trigger, p.left_y), (brake, gas, 0.));
        }
    }

    #[test]
    fn camera_idle_or_recent_look_alone_cannot_move_the_arm() {
        use DriverStickMode::*;
        assert_eq!(driver_mode(true, false, false, false), Driving);
        assert_eq!(driver_mode(true, false, true, false), Driving);
        assert_eq!(driver_mode(true, false, false, true), Driving);
        assert_eq!(driver_mode(true, false, true, true), DualStick);
        assert_eq!(driver_mode(true, true, false, false), DualStick);
        assert_eq!(driver_mode(false, false, false, false), DualStick);
    }

    #[test]
    fn keyboard_driving_and_hotwire_keep_independent_axis_ownership() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        let diag = std::f32::consts::FRAC_1_SQRT_2;

        for bindings_only in [false, true] {
            // No automatic stick deflection on the first W+D after stopping.
            let st_wd = stand_in_pad_with_mode(
                &held(&[b'W', b'D']),
                &defaults,
                bindings_only,
                VehicleSeat::Driver,
                driver_mode(true, false, false, false),
            );
            assert_eq!((st_wd.right_trigger, st_wd.left_x, st_wd.left_y), (1.0, 1.0, 0.0));

            // 2. DualStick mode (IJKL / Alt / camera-locked minigame):
            //    W+D + I+L traces exact unit-circle diagonals on BOTH sticks with RT/LT = 0.
            let ds = stand_in_pad_with_mode(
                &held(&[b'W', b'D', b'I', b'L']),
                &defaults,
                bindings_only,
                VehicleSeat::Driver,
                DriverStickMode::DualStick,
            );
            assert_eq!((ds.left_trigger, ds.right_trigger), (0.0, 0.0));
            assert!((ds.left_x - diag).abs() < 1e-5);
            assert!((ds.left_y - diag).abs() < 1e-5);
            assert!((ds.right_x - diag).abs() < 1e-5);
            assert!((ds.right_y - diag).abs() < 1e-5);

            // A camera hitch alone cannot divert travel to the arm.
            let mv = stand_in_pad_with_mode(
                &held(&[b'W', b'D']),
                &defaults,
                bindings_only,
                VehicleSeat::Driver,
                driver_mode(true, false, true, false),
            );
            assert_eq!((mv.right_trigger, mv.left_x, mv.left_y), (1.0, 1.0, 0.0));
        }

        // 4. Mouse Right-Stick override (`Alt` / camera-paused minigame) deflects
        //    analog (right_x, right_y) clamped to unit circle and resets on exit.
        let _guard = lock(&MNK_GLOBAL_TEST_LOCK);
        let prev_cap = CAPTURED.swap(true, Ordering::SeqCst);
        STICK_DX.store(200, Ordering::SeqCst);
        STICK_DY.store(-200, Ordering::SeqCst);
        let m_on = mouse_pad_with(VehicleSeat::Driver, true);
        let r_len = (m_on.right_x * m_on.right_x + m_on.right_y * m_on.right_y).sqrt();
        assert!((r_len - 1.0).abs() < 1e-4);
        assert!(m_on.right_x > 0.7 && m_on.right_y > 0.7);

        let m_off = mouse_pad_with(VehicleSeat::Driver, false);
        assert_eq!((m_off.right_x, m_off.right_y), (0.0, 0.0));
        CAPTURED.store(prev_cap, Ordering::SeqCst);
    }

    #[test]
    fn on_foot_shift_sprint_gates_l3_rising_edge_on_movement() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        for bindings_only in [false, true] {
            let poll = |vks: &[u8]| {
                stand_in_pad_with(&held(vks), &defaults, bindings_only, VehicleSeat::None)
            };

            // Stationary Shift (LShift or RShift) without WASD holds L3 low (0)
            // so the 0 -> 1 rising edge is not wasted at zero movement speed.
            let idle_lshift = poll(&[0xA0]);
            assert_eq!(idle_lshift.buttons, 0, "stationary LShift must not assert L3");
            assert_eq!((idle_lshift.left_x, idle_lshift.left_y), (0.0, 0.0));
            assert_eq!(poll(&[0xA1]).buttons, 0, "stationary RShift must not assert L3");

            // Shift-then-W: holding Shift first, then pressing W fires a clean 0 -> LEFT_STICK edge.
            let moving_sw = poll(&[0xA0, b'W']);
            assert_eq!(moving_sw.buttons, LEFT_STICK);
            assert_eq!(moving_sw.left_y, 1.0);

            // W-then-Shift: walking with W (0), then pressing Shift fires 0 -> LEFT_STICK.
            let walking = poll(&[b'W']);
            assert_eq!((walking.buttons, walking.left_y), (0, 1.0));
            let sprinting = poll(&[b'W', 0xA0]);
            assert_eq!((sprinting.buttons, sprinting.left_y), (LEFT_STICK, 1.0));

            // Holding Shift continuously across W -> release W -> press W (or strafe D)
            // drops L3 to 0 while stopped and re-fires 0 -> LEFT_STICK on resume.
            let stopped_with_shift = poll(&[0xA0]);
            assert_eq!((stopped_with_shift.buttons, stopped_with_shift.left_y), (0, 0.0));
            let resumed_w = poll(&[0xA0, b'W']);
            assert_eq!((resumed_w.buttons, resumed_w.left_y), (LEFT_STICK, 1.0));
            let resumed_strafe = poll(&[0xA0, b'D']);
            assert_eq!((resumed_strafe.buttons, resumed_strafe.left_x), (LEFT_STICK, 1.0));
        }
    }

    #[test]
    fn driving_w_is_the_throttle() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        let w = held(&[b'W']);
        let on_foot = stand_in_pad_with(&w, &defaults, false, VehicleSeat::None);
        assert_eq!((on_foot.left_y, on_foot.right_trigger), (1.0, 0.0));
        let driving = stand_in_pad_with(&w, &defaults, false, VehicleSeat::Driver);
        assert_eq!((driving.left_y, driving.right_trigger), (0.0, 1.0));
    }

    #[test]
    fn focus_shortcut_emits_both_clicks_only_in_on_foot_gameplay() {
        let b = parse(DEFAULT_BINDINGS).unwrap();
        let click = LEFT_STICK | RIGHT_STICK;
        assert_eq!(b.focus.as_slice(), b"T");
        for seat in [VehicleSeat::Driver, VehicleSeat::Passenger, VehicleSeat::AircraftPilot] {
            assert_eq!(focus_shortcut(&b, &held(b"T"), 0, seat, true), 0);
        }
        let foot = VehicleSeat::None;
        assert_eq!(focus_shortcut(&b, &held(b"T"), 0, foot, false), 0);
        for (keys, expected) in [(b"".as_slice(), 0), (b"T", click), (b"T", click), (b"", 0)] {
            assert_eq!(focus_shortcut(&b, &held(keys), 0, foot, true), expected);
        }
        // Having the second mouse button held must not hide the shortcut.
        assert_eq!(focus_shortcut(&b, &held(b"T"), 1 << 2, foot, true), click);
        assert_eq!(focus_shortcut(&b, &held(b"W"), 1 << 2, foot, true), 0);
    }

    #[test]
    fn focus_shortcut_does_not_claim_t_from_custom_bindings() {
        let foot = VehicleSeat::None;
        let custom = parse("Y = T\nLS = Shift\nRS = Ctrl\n").unwrap();
        assert_eq!(focus_shortcut(&custom, &held(b"T"), 0, foot, true), 0);
        assert_eq!(stand_in_pad_with(&held(b"T"), &custom, false, foot).buttons, Y);
        let opt = parse("Focus = U, Mouse5\n").unwrap();
        assert_eq!(focus_shortcut(&opt, &held(b"T"), 0, foot, true), 0);
        assert_eq!(focus_shortcut(&opt, &held(b"U"), 0, foot, true), LEFT_STICK | RIGHT_STICK);
        assert_eq!(focus_shortcut(&opt, &[], 1 << 6, foot, true), LEFT_STICK | RIGHT_STICK);
        assert_eq!(focus_shortcut(&opt, &[], 1 << 2, foot, true), 0);
        assert!(parse("Focus = None").unwrap().focus.is_empty());
    }

    #[test]
    fn focus_chord_includes_stationary_shift_only_when_r3_is_mapped() {
        let default = parse(DEFAULT_BINDINGS).unwrap();
        let reverse = parse("RS = Ctrl\nLS = Shift\n").unwrap();
        let classic = parse("LS = Shift\nB = Ctrl\nRS = C\n").unwrap();
        let remapped = parse("LS = G\nRS = Ctrl\nX = Shift\n").unwrap();
        let both = LEFT_STICK | RIGHT_STICK;
        for only in [false, true] {
            let eval = |b: &Bindings, vks: &[u8], seat| stand_in_pad_with(&held(vks), b, only, seat);
            for shift in [0xA0, 0xA1] {
                for ctrl in [0xA2, 0xA3] {
                    for b in [&default, &reverse] {
                        for keys in [[shift, ctrl], [ctrl, shift]] {
                            let p = eval(b, &keys, VehicleSeat::None);
                            assert_eq!(p, PadState { buttons: both, ..Default::default() });
                            assert_eq!(eval(b, &keys, VehicleSeat::Driver).buttons & both, 0);
                            assert_eq!(eval(b, &keys, VehicleSeat::AircraftPilot).buttons & both, RIGHT_STICK);
                        }
                    }
                    assert_eq!(eval(&default, &[shift], VehicleSeat::None).buttons, 0);
                    assert_eq!(eval(&default, &[ctrl], VehicleSeat::None).buttons, RIGHT_STICK);
                    assert_eq!(eval(&default, &[shift, b'W'], VehicleSeat::None).buttons, LEFT_STICK);
                    assert_eq!(eval(&default, &[shift, ctrl, b'W'], VehicleSeat::None).buttons, both);
                    assert_eq!(eval(&classic, &[shift, ctrl], VehicleSeat::None).buttons, B);
                    assert_eq!(eval(&classic, &[shift, b'C'], VehicleSeat::None).buttons, both);
                    assert_eq!(eval(&remapped, &[shift, ctrl], VehicleSeat::None).buttons, X | RIGHT_STICK);
                }
            }
        }
        let empty = Bindings::default();
        assert_eq!(stand_in_pad_with(&held(&[0xA0, 0xA2]), &empty, false, VehicleSeat::None).buttons, both);
        assert_eq!(stand_in_pad_with(&held(&[0xA0, 0xA2]), &empty, true, VehicleSeat::None).buttons, 0);
    }

    #[test]
    fn horn_legends_use_real_parked_mapping_and_ignore_a_reassigned_e() {
        for only in [false, true] {
            let mut cfg = parse(DEFAULT_BINDINGS).unwrap();
            assert_eq!(horn_keys_for(&cfg, only), b"E");
            cfg.horn = vec![b'G'];
            assert_eq!(horn_keys_for(&cfg, only), b"GE");
            cfg.buttons.push((b'E', RIGHT));
            assert_eq!(horn_keys_for(&cfg, only), b"G");
            cfg.horn = vec![VK_TAB, b'N', b'N'];
            assert_eq!(horn_keys_for(&cfg, only), b"N");
            cfg.horn.clear();
            assert!(horn_keys_for(&cfg, only).is_empty());
        }
    }

    #[test]
    fn horn_parked_press_hold_release_does_not_require_movement_or_press_the_pedals() {
        let mut cfg = parse(DEFAULT_BINDINGS).unwrap();
        cfg.horn = vec![b'G'];
        for only in [false, true] {
            for cinematic in [false, true] {
                for phone in [false, true] {
                    let poll = |vks: &[u8]| stand_in_pad_for_seat(
                        &held(vks), &cfg, only, true, cinematic, phone, false, DriverStickMode::Driving,
                    );
                    for keys in [b"G", b"E"] {
                        assert_eq!(poll(&[]).buttons, 0);
                        let horn = poll(keys);
                        assert_eq!(horn.buttons, LEFT_STICK);
                        assert_eq!((horn.left_trigger, horn.right_trigger, horn.left_x, horn.left_y), (0., 0., 0., 0.));
                        assert_eq!(poll(keys).buttons, LEFT_STICK);
                        assert_eq!(poll(&[]).buttons, 0);
                    }
                    assert_eq!(poll(&[VK_TAB,b'G']).buttons, LEFT_SHOULDER);
                    assert_eq!(poll(&[VK_TAB,b'Q']).buttons, LEFT_SHOULDER | RIGHT_SHOULDER);
                    if !cinematic {
                        assert_eq!(poll(&[0xA0]).buttons & LEFT_STICK, 0);
                        assert_eq!(poll(&[0xA0]).left_y, 1.);
                        let ctrl = poll(&[0xA2]);
                        if phone {
                            assert_eq!((ctrl.left_y, ctrl.buttons), (0., B));
                        } else {
                            assert_eq!((ctrl.left_y, ctrl.buttons), (-1., 0));
                        }
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "isolated keyboard / GameInput replay; needs test INIs"]
    fn horn_from_package_to_gameinput() {
        use super::super::{Device, FALLBACK, PADS, State, gamepad_state};
        let _guard = lock(&MNK_GLOBAL_TEST_LOCK);
        assert_eq!(GAME_HWND.load(Ordering::Relaxed), 0);
        let native = enabled();
        let letter = std::env::var("TEST_DRIVER_HORN").unwrap();
        let vk = letter.as_bytes()[0];
        assert!(letter.len() == 1 && vk.is_ascii_uppercase());
        assert!(super::super::mouse::keyboard_driving_wanted());
        assert_eq!(driver_horn_keys().first(), Some(&vk));
        let labels = prompt_keys().unwrap();
        let ls = labels.iter().find(|(control,_)| *control == PadControl::LeftStick).unwrap();
        assert!(ls.1.iter().copied().any(is_shift_vk));
        let devices = std::array::from_fn(Device::new);
        let mut state = State {
            slots: Default::default(), callbacks: vec![], pending: vec![], running: vec![],
        };
        let mut count = 0u32;
        let mut poll = |vks: &[u8]| {
            let mut keys = held(vks);
            for key in &mut keys {
                if key.virtual_key == b'G' { key.scan_code = 0x22; }
                if key.virtual_key == b'N' { key.scan_code = 0x31; }
            }
            state.poll(&devices, [None; PADS], keys, true);
            count += 1;
            let reading = state.slots[FALLBACK].history.back().unwrap();
            let mut actual = PadState::default();
            assert!(gamepad_state(reading.0.as_ptr(), &mut actual));
            actual
        };
        mousehook::REPLAY_SEAT.set(Some(VehicleSeat::None));
        assert_eq!(poll(&[vk]).buttons & LEFT_STICK, 0);
        assert_eq!(poll(&[0xA0, b'W']).buttons & LEFT_STICK, LEFT_STICK);
        mousehook::REPLAY_SEAT.set(Some(VehicleSeat::Driver));
        for _ in 0..4 {
            assert_eq!(poll(&[]).buttons, 0);
            for _ in 0..125 {
                let pad = poll(&[vk]);
                assert_eq!(pad.buttons, LEFT_STICK);
                assert_eq!((pad.left_x, pad.left_y, pad.left_trigger, pad.right_trigger), (0., 0., 0., 0.));
            }
            assert_eq!(poll(&[]).buttons, 0);
        }
        let arm = poll(&[0xA0]);
        assert_eq!((arm.buttons, arm.left_y, arm.right_trigger), (0, 1., 0.));
        let arm = poll(&[0xA2]);
        assert_eq!((arm.buttons, arm.left_y, arm.left_trigger), (0, -1., 0.));
        let forward = poll(&[b'W',vk]);
        assert_eq!((forward.buttons,forward.right_trigger), (LEFT_STICK,1.));
        assert_eq!(poll(&[VK_TAB,vk]).buttons & LEFT_STICK, 0);
        assert_eq!(poll(&[VK_TAB,b'Q']).buttons, LEFT_SHOULDER | RIGHT_SHOULDER);
        if native {
            assert_eq!(poll(b"E").buttons, LEFT_STICK);
        }
        if vk == b'N' {
            assert_eq!(poll(b"G").buttons & LEFT_STICK, 0);
        }
        mousehook::REPLAY_SEAT.set(Some(VehicleSeat::Passenger));
        assert_eq!(poll(&[vk]).buttons & LEFT_STICK, 0);
        mousehook::REPLAY_SEAT.set(Some(VehicleSeat::None));
        assert_eq!(poll(&[vk]).buttons & LEFT_STICK, 0);
        assert_eq!(poll(&[0xA0,b'W']).buttons & LEFT_STICK, LEFT_STICK);
        assert_eq!(poll(&[]).buttons, 0);
        mousehook::REPLAY_SEAT.set(None);
        println!("PASS route={} strict={} driver_horn={letter} polls={count} holds=500 stop=4 exits=2 sprint=Shift boom=Shift/Ctrl",
            if native { "mnk" } else { "legacy" }, *BINDINGS_ONLY);
    }

    #[test]
    fn on_foot_and_driving_space_shift_ctrl_x_and_horn_follow_pc_defaults() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        let eval = |vks: &[u8], seat: VehicleSeat| stand_in_pad_with(&held(vks), &defaults, false, seat);

        // Space: Jump (A) on foot and as passenger, Handbrake (A) when driving.
        assert_eq!(eval(&[0x20], VehicleSeat::None).buttons, A);
        assert_eq!(eval(&[0x20], VehicleSeat::Passenger).buttons, A);
        assert_eq!(eval(&[0x20], VehicleSeat::Driver).buttons, A);

        assert_eq!(eval(b"R", VehicleSeat::None).buttons, X);
        assert_eq!(eval(b"X", VehicleSeat::None).buttons, B);

        // Shift while driving: suppresses A | X | LEFT_STICK and pitches without pressing the throttle.
        let drv_shift = eval(&[0xA0], VehicleSeat::Driver);
        assert_eq!(
            drv_shift.buttons & (A | X | LEFT_STICK),
            0,
            "Shift must not press A, X, or L3 horn while driving"
        );
        assert_eq!(drv_shift.right_trigger, 0.0);
        assert_eq!(drv_shift.left_y, 1.0);

        // Ctrl: Crouch (RIGHT_STICK / R3) on foot even while stationary;
        // suppresses LEFT_STICK | RIGHT_STICK and leans/pitches back (-1.0) when driving.
        assert_eq!(eval(&[0xA2], VehicleSeat::None).buttons, RIGHT_STICK);
        let drv_ctrl = eval(&[0xA2], VehicleSeat::Driver);
        assert_eq!(
            drv_ctrl.buttons & (LEFT_STICK | RIGHT_STICK),
            0,
            "Ctrl must not honk horn or press R3 while driving"
        );
        assert_eq!(drv_ctrl.left_y, -1.0);

        // E: RB on foot (via FALLBACK_BUTTONS), Horn (LS) when driving; Tab: Weapon Wheel (LB) everywhere.
        assert_eq!(eval(&[b'E'], VehicleSeat::None).buttons, RIGHT_SHOULDER);
        assert_eq!(eval(&[b'E'], VehicleSeat::Driver).buttons, LEFT_STICK);
        assert_eq!(eval(&[VK_TAB], VehicleSeat::None).buttons, LEFT_SHOULDER);
        assert_eq!(eval(&[VK_TAB], VehicleSeat::Driver).buttons, LEFT_SHOULDER);
    }

    static MNK_GLOBAL_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// No real window, clicks or title: feed Win32 packets to the captured
    /// mouse path and inspect the same GameInput reading a title receives.
    #[test]
    #[ignore = "run alone: exercises the global capture and overlay state"]
    fn pressure_capture_to_gameinput() {
        use super::super::{Device, FALLBACK, PADS, State, gamepad_state, pressure};
        let _guard = lock(&MNK_GLOBAL_TEST_LOCK);
        assert!(GAME_HWND.load(Ordering::Relaxed) == 0 && *NATIVE_MOUSE_ALLOWED);
        assert!(!crate::settings::is_open() && !pressure::active());
        let prev_on = ON.swap(true, Ordering::SeqCst);
        let prev_cap = CAPTURED.swap(true, Ordering::SeqCst);
        let devices = std::array::from_fn(Device::new);
        let mut state = State {
            slots: Default::default(), callbacks: vec![], pending: vec![], running: vec![],
        };
        let mut poll = |keys: &[u8]| {
            state.poll(&devices, [None; PADS], held(keys), true);
            let reading = state.slots[FALLBACK].history.back().unwrap();
            let mut actual = PadState::default();
            assert!(gamepad_state(reading.0.as_ptr(), &mut actual));
            actual
        };
        let wheel = |delta: i16, modifiers: usize| {
            assert!(mouse_captured() && enabled());
            let word = ((delta as u16 as usize) << 16) | modifiers;
            assert_eq!(mnk_window_proc(std::ptr::null_mut(), wm::WM_MOUSEWHEEL, word, 0), 0);
        };
        let triggers = |p: PadState| (p.left_trigger, p.right_trigger);
        let f5 = &[pressure::F5];
        assert_eq!(triggers(poll(f5)), (0., 0.));
        assert_eq!(triggers(poll(&[])), (0., 0.));
        assert!(pressure::active());
        assert!(on_button(wm::WM_RBUTTONDOWN, 2));
        assert!(!story_aim_held());
        assert_eq!(triggers(poll(&[])), (0., 0.));
        wheel(840, 2); // MK_RBUTTON
        assert!(on_button(wm::WM_RBUTTONUP, 0));
        assert!(on_button(wm::WM_LBUTTONDOWN, 1));
        wheel(1680, 1);
        wheel(-240, 1 | 4); // MK_LBUTTON | MK_SHIFT
        assert!(on_button(wm::WM_LBUTTONUP, 0));
        assert!(!wheel_pending());
        let fine = poll(&[0xa0, b'W']);
        assert_eq!((fine.left_y, fine.buttons), (1., 0));
        assert_eq!(triggers(fine), (0.35, 0.68));
        for _ in 0..128 {
            let p = poll(&[]);
            assert_eq!((triggers(p), p.buttons, p.right_y), ((0.35, 0.68), 0, 0.));
        }
        // Exit with BOTH selectors held: no aim/fire until fresh clicks.
        assert!(on_button(wm::WM_LBUTTONDOWN, 1));
        assert!(on_button(wm::WM_RBUTTONDOWN, 3));
        assert_eq!(triggers(poll(f5)), (0., 0.));
        assert!(!pressure::active() && !story_aim_held());
        assert_eq!(triggers(poll(&[])), (0., 0.));
        on_button(wm::WM_LBUTTONUP, 2);
        on_button(wm::WM_RBUTTONUP, 0);
        assert!(!on_button(wm::WM_LBUTTONDOWN, 1));
        assert_eq!(triggers(poll(&[])), (0., 1.));
        on_button(wm::WM_LBUTTONUP, 0);
        assert!(!on_button(wm::WM_RBUTTONDOWN, 2));
        assert_eq!(triggers(poll(&[])), (1., 0.));
        on_button(wm::WM_RBUTTONUP, 0);
        wheel(120, 0);
        assert!(wheel_pending());
        assert_ne!(poll(&[]).buttons & (LEFT | RIGHT), 0);
        poll(f5);
        wheel(-120, 0);
        assert!(wheel_pending());
        poll(&[]);
        assert!(!pressure::active(), "reading gesture must not toggle pressure");
        poll(f5);
        assert_eq!(triggers(poll(&[])), (0., 0.));
        wheel(1200, 2);
        assert_eq!(triggers(poll(&[])), (0.5, 0.));
        let back = poll(b"X");
        assert_eq!((triggers(back), back.buttons), ((0., 0.), B));
        assert!(!pressure::active());
        ON.store(prev_on, Ordering::SeqCst);
        CAPTURED.store(prev_cap, Ordering::SeqCst);
    }

    #[test]
    fn driving_rmb_engages_precision_aim_without_triggering_lb_weapon_wheel() {
        let _guard = lock(&MNK_GLOBAL_TEST_LOCK);
        let prev_cap = CAPTURED.swap(true, Ordering::SeqCst);
        let prev_latched = LATCHED.swap(1 << 2, Ordering::SeqCst); // RMB held
        let prev_swallowed = SWALLOWED.swap(0, Ordering::SeqCst);

        let drv_rmb = mouse_pad(VehicleSeat::Driver);
        assert_eq!(
            drv_rmb.buttons & LEFT_SHOULDER,
            0,
            "RMB while driving must never press LB (prevents Tab weapon-wheel popup/flicker)"
        );
        assert!(driver_aim_held());

        // Holding RMB + LMB while driving fires via RB while keeping precision aim active.
        LATCHED.store((1 << 2) | (1 << 1), Ordering::SeqCst);
        let drv_both = mouse_pad(VehicleSeat::Driver);
        assert_eq!(drv_both.buttons, RIGHT_SHOULDER);
        assert!(driver_aim_held());

        // On foot / Passenger, RMB maps back to LT aim and clears driver_aim_held.
        let foot_both = mouse_pad(VehicleSeat::Passenger);
        assert!(!driver_aim_held());
        assert_eq!((foot_both.left_trigger, foot_both.right_trigger), (1.0, 1.0));

        // Side mouse button Mouse4 (1 << 5) maps to X from DEFAULT_BINDINGS.
        LATCHED.store(1 << 5, Ordering::SeqCst);
        assert_eq!(mouse_pad(VehicleSeat::None).buttons, X);

        DRIVER_AIMING.store(false, Ordering::SeqCst);
        SWALLOWED.store(prev_swallowed, Ordering::SeqCst);
        LATCHED.store(prev_latched, Ordering::SeqCst);
        CAPTURED.store(prev_cap, Ordering::SeqCst);
    }

    #[test]
    fn reading_assist_releases_immediately_and_respects_custom_f5() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        let f5 = held(&[0x74]);
        assert!(reading_fallback(&f5, &defaults));
        assert!(!reading_fallback(&[], &defaults));
        assert!(!reading_fallback(&held(&[0x74, 0xa4]), &defaults));
        for bound in ["A", "LookDown", "Focus", "Horn", "RadioWheel", "Headlights", "FlightFire"] {
            let b = parse(&format!("{bound} = F5")).unwrap();
            assert!(!reading_fallback(&f5, &b));
        }
        assert!(!reading_fallback(&f5, &parse("Y = 0x74").unwrap()));
    }

    #[test]
    fn right_mouse_look_does_not_claim_capture_clicks_or_other_contexts() {
        let right = 1 << 2;
        assert!(right_look(right, 0, true, false));
        assert!(right_look(right | (1 << 1), 1 << 1, true, false));
        assert!(!right_look(right, right, true, false));
        assert!(!right_look(right, 0, false, false));
        assert!(!right_look(right, 0, true, true));
        assert!(!right_look(1 << 1, 0, true, false));
        assert!(!right_look(0, 0, true, false));
    }

    #[test]
    fn right_click_edges_in_one_frame_only_scale_the_held_packets() {
        let mut m = CameraMotion::default();
        m.pending.extend([
            (1_000, 6, -4, false),
            (1_100, -10, 10, true),
            (1_200, 4, -6, false),
        ]);
        let delta = m.take(1, 1_300, true);
        assert_eq!(delta.counts(1.0), (0., 0.));
        assert_eq!(delta.counts(0.60), (4., -4.));
        assert_eq!(m.take(2, 1_600, true), delta); // camera blend
        assert!(m.take(1, 3_000, true).empty());
        m.pending.push_back((3_100, 1, -1, true));
        assert_eq!(m.take(1, 3_200, true).counts(0.6), (0.6, -0.6));
        m.pending.push_back((3_300, 1, -1, false));
        assert_eq!(m.take(1, 3_400, true).counts(0.6), (1., -1.));
        assert!(m.take(1, 3_500, true).empty());
    }

    #[test]
    fn right_click_counts_are_independent_of_packet_and_frame_rate() {
        for chunk in [1, 2, 3, 5, 10, 20, 60] {
            let mut m = CameraMotion::default();
            let mut sum = (0_f32, 0_f32);
            for i in 1..=120 {
                let t = i * 1_000;
                m.pending.push_back((t, 1, -2, (31..=90).contains(&i)));
                if i % chunk == 0 {
                    let (x, y) = m.take(1, t, true).counts(0.6);
                    sum.0 += x;
                    sum.1 += y;
                }
            }
            assert!((sum.0 - 96.).abs() < 0.001 && (sum.1 + 192.).abs() < 0.001);
        }
    }

    #[test]
    fn camera_hitch_drops_stale_packets_and_keeps_fresh_aim_for_both_cameras() {
        let mut motion = CameraMotion::default();
        assert!(motion.take(1, 1, false).empty());
        motion.pending.extend([
            (2, 500, 500, true),
            (50_000, 100, 100, false),
            (50_001, 3, -2, false),
            (149_999, -1, 4, false),
        ]);
        assert_eq!(motion.take(1, 150_000, true).counts(0.6), (2.0, 2.0));
        assert_eq!(motion.take(2, 150_500, true).counts(0.6), (2.0, 2.0));
        assert!(motion.take(1, 151_000, true).empty());
    }

    #[test]
    fn vehicle_headlights_map_to_xbox_x_and_flight_isolates_triggers_and_ijkl() {
        let custom = parse(&format!(
            "{DEFAULT_BINDINGS}\n\
             horn = G\n\
             radio_wheel = Q\n\
             headlights = H\n\
             flight_pitch_down = I\n\
             flight_pitch_up = K\n\
             flight_roll_left = A, J\n\
             flight_roll_right = D, L\n\
             flight_yaw_left = C\n\
             flight_fire = SPACE, MOUSE1\n"
        ))
        .unwrap();

        for bindings_only in [false, true] {
            // On foot: H does nothing when bound to headlights; Q is RB; I drives right_y = 1.0.
            let foot_h = stand_in_pad_for_seat(
                &held(&[b'H']),
                &custom,
                bindings_only,
                false,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(foot_h.buttons, 0);
            let foot_q = stand_in_pad_for_seat(
                &held(&[b'Q']),
                &custom,
                bindings_only,
                false,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(foot_q.buttons, RIGHT_SHOULDER);
            let foot_i = stand_in_pad_for_seat(
                &held(&[b'I']),
                &custom,
                bindings_only,
                false,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!((foot_i.right_x, foot_i.right_y), (0.0, 1.0));

            // Driving: H presses Xbox X (headlights), G presses LS (horn), Q presses D-pad Left.
            let drv_h = stand_in_pad_for_seat(
                &held(&[b'H']),
                &custom,
                bindings_only,
                true,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(drv_h.buttons, X);
            let drv_g = stand_in_pad_for_seat(
                &held(&[b'G']),
                &custom,
                bindings_only,
                true,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(drv_g.buttons, LEFT_STICK);
            let drv_q = stand_in_pad_for_seat(
                &held(&[b'Q']),
                &custom,
                bindings_only,
                true,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(drv_q.buttons, LEFT);

            // Tab + Q while driving: LB (Tab) held yields Q back to RB (switch item-wheel panel).
            let drv_tab_q = stand_in_pad_for_seat(
                &held(&[VK_TAB, b'Q']),
                &custom,
                bindings_only,
                true,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(drv_tab_q.buttons, LEFT_SHOULDER | RIGHT_SHOULDER);

            // Tab + H while driving: H has no on-foot action, so no headlights (X) fire either.
            let drv_tab_h = stand_in_pad_for_seat(
                &held(&[VK_TAB, b'H']),
                &custom,
                bindings_only,
                true,
                false,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(drv_tab_h.buttons, LEFT_SHOULDER);

            // Flying: I/J/K/L claimed by flight pitch/roll drive left stick without spinning right stick camera,
            // and C claimed by flight_yaw_left presses X without bleeding into RT fallback.
            let fly_i = stand_in_pad_for_seat(
                &held(&[b'I', b'C']),
                &custom,
                bindings_only,
                false,
                false,
                false,
                true,
                DriverStickMode::Driving,
            );
            assert_eq!(fly_i.left_y, 1.0);
            assert_eq!((fly_i.right_x, fly_i.right_y), (0.0, 0.0));
            assert_eq!(fly_i.right_trigger, 0.0);
            assert_eq!(fly_i.buttons, X);
        }

        // Default fallback H while driving also maps to Xbox X (headlights).
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        assert_eq!(
            stand_in_pad_with(&held(&[b'H']), &defaults, false, VehicleSeat::Driver).buttons,
            X
        );

        // Flying with Mouse1 claimed by `flight_fire`: LMB fires RB without bleeding into RT throttle,
        // while unclaimed RMB still drives LT.
        let _guard = lock(&MNK_GLOBAL_TEST_LOCK);
        let prev_cap = CAPTURED.swap(true, Ordering::SeqCst);
        let prev_latched = LATCHED.swap((1 << 1) | (1 << 2), Ordering::SeqCst);
        let prev_swallowed = SWALLOWED.swap(0, Ordering::SeqCst);
        let fly_mouse = mouse_pad_for_seat(&custom, false, true, false);
        assert_eq!(fly_mouse.right_trigger, 0.0);
        assert_eq!(fly_mouse.left_trigger, 1.0);
        assert_eq!(fly_mouse.buttons, RIGHT_SHOULDER);
        SWALLOWED.store(prev_swallowed, Ordering::SeqCst);
        LATCHED.store(prev_latched, Ordering::SeqCst);
        CAPTURED.store(prev_cap, Ordering::SeqCst);
    }

    #[test]
    fn mnk_wheel_phone_ctrl_puts_phone_away_and_cinematic_camera_restores_bindings() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        let classic = parse(
            "MoveUp = W\n\
             MoveDown = S\n\
             MoveLeft = A\n\
             MoveRight = D\n\
             LookUp = I\n\
             LookDown = K\n\
             LookLeft = J\n\
             LookRight = L\n\
             RT = Mouse1\n\
             LT = Mouse2\n\
             A = X, Enter\n\
             B = Ctrl, Backspace\n\
             X = Space\n\
             Y = F\n\
             LB = Tab\n\
             RB = Q\n\
             LS = Shift\n\
             RS = C, Mouse3\n\
             Menu = Esc\n\
             View = V\n\
             DpadUp = Up\n\
             DpadDown = Down\n\
             DpadLeft = Left\n\
             DpadRight = Right\n\
             radio_wheel = Q\n\
             phone = T\n",
        )
        .unwrap();

        for bindings_only in [false, true] {
            for cfg in [&defaults, &classic] {
                let mode = DriverStickMode::Driving;
                // Phone closed: Ctrl leans back (-1.0) and emits no buttons.
                let closed = stand_in_pad_for_seat(
                    &held(&[0xA2]),
                    cfg,
                    bindings_only,
                    true,
                    false,
                    false,
                    false,
                    mode,
                );
                assert_eq!((closed.buttons, closed.left_y), (0, -1.0));

                // Phone open: Ctrl sends B (phone back / put-away) and does not lean;
                // Shift still leans forward (+1.0).
                let open_ctrl = stand_in_pad_for_seat(
                    &held(&[0xA2]),
                    cfg,
                    bindings_only,
                    true,
                    false,
                    true,
                    false,
                    mode,
                );
                assert_eq!((open_ctrl.buttons, open_ctrl.left_y), (B, 0.0));

                let open_both = stand_in_pad_for_seat(
                    &held(&[0xA0, 0xA3]),
                    cfg,
                    bindings_only,
                    true,
                    false,
                    true,
                    false,
                    mode,
                );
                assert_eq!((open_both.buttons, open_both.left_y), (B, 1.0));
            }

            // Non-gameplay / Cinematic vehicle camera in Classic PC:
            // Ctrl is B, Shift is LEFT_STICK, Space yields back to X, and left_y does not lean.
            let cin_ctrl = stand_in_pad_for_seat(
                &held(&[0xA2]),
                &classic,
                bindings_only,
                true,
                true,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!((cin_ctrl.buttons, cin_ctrl.left_y), (B, 0.0));
            let cin_shift = stand_in_pad_for_seat(
                &held(&[0xA0]),
                &classic,
                bindings_only,
                true,
                true,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!((cin_shift.buttons, cin_shift.left_y, cin_shift.right_trigger), (LEFT_STICK, 0.0, 0.0));
            let cin_space = stand_in_pad_for_seat(
                &held(&[0x20]),
                &classic,
                bindings_only,
                true,
                true,
                false,
                false,
                DriverStickMode::Driving,
            );
            assert_eq!(cin_space.buttons, X);

            // Phone input tracking: T / Up open the phone; Space (handbrake) and Q (radio) are ignored.
            assert_eq!(mnk_up_and_phone_input(&held(&[0x20]), &classic, bindings_only, 0), (false, false));
            assert_eq!(mnk_up_and_phone_input(&held(&[b'Q']), &classic, bindings_only, 0), (false, false));
            assert_eq!(mnk_up_and_phone_input(&held(&[b'T']), &classic, bindings_only, 0), (true, true));
            assert_eq!(mnk_up_and_phone_input(&held(&[VK_UP]), &classic, bindings_only, 0), (true, true));
            assert_eq!(mnk_up_and_phone_input(&held(&[0xA2]), &classic, bindings_only, 0), (false, true));
        }
    }
}
