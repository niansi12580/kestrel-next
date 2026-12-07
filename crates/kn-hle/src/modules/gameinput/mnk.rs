//! Mouse and keyboard as one gamepad (`KN_MNK=1`; off unless set).
//!
//! Ported from Darner (GPL-3.0, TrustNo1, git.gtahub.st/trustno1/Darner,
//! release v2026.12.04.01: `crates/darner-hle/src/modules/gameinput.rs` and
//! `mnk.rs`, `crates/darner-core/src/pad.rs`), so a player gets the same keys
//! and the same mouse as there:
//!
//! - the mouse turns the title's camera 1:1 (`crate::mousehook`): Windows raw
//!   input, no pointer speed or acceleration, `KN_MOUSE_SENS` radians per
//!   count (default 0.0015) times the title's own zoom scale, `[` and `]` a
//!   step of 15% down and up while playing (logged, not saved),
//!   `KN_MOUSE_INVERT_Y=1` turns up and down around;
//! - the mouse is captured (hidden, kept in the window) while the world is
//!   played, and let go on pause menus, the map, the F10 menu, the title's
//!   own menus, when the window loses focus, and with F6 (F6 again, or a
//!   click in the window, takes it back);
//! - the mouse buttons by seat: on foot, as a passenger and flying, left =
//!   RT (fire), right = LT (aim); driving, left = RB (drive-by shoot) while
//!   right engages precision aim damping without touching LB (which opens the
//!   `Tab` radial weapon/radio wheel); middle = R3 everywhere;
//! - the keys: Darner's stand-in table (WASD move, I/J/K/L look, Z/C
//!   triggers, Space, R, Shift and Ctrl, the letters by where they are on
//!   the keyboard) plus `bindings.ini` (`KN_MNK_BINDINGS`, Darner's file
//!   format; unset: `bindings.ini` in the package's folder or `bin\`, else
//!   the built-in PC defaults): a key the file binds drives
//!   only what the file says. `KN_BINDINGS_ONLY=1`: the file's keys alone.
//!   On foot, Space jumps (`A`), Shift sprints (`L3`, movement-gated so
//!   holding Shift before WASD fires a clean rising edge once moving), and
//!   Ctrl crouches (`R3`). In the driver's seat W and S are throttle and
//!   brake (RT, LT), Space is handbrake (A), Shift accelerates and
//!   leans/pitches forward (RT + LStickY), Ctrl leans/pitches back (-LStickY),
//!   and E/H honks the horn (L3);
//! - the weapon wheel: while it is open the mouse pushes the right stick
//!   toward where it moves (`KN_WHEEL_SENS`, default 0.008).
//!
//! Left out from Darner: the world map's mouse cursor and drag, mouse hover
//! and clicks in the title's menus, mouse wheel bindings, the vehicle camera
//! auto-center bypass and the F1 settings rows. The keyboard keeps pressing
//! the pad when a host pad is in use as well.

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
static MOUSE_INVERT_Y: LazyLock<bool> = LazyLock::new(|| var_is("KN_MOUSE_INVERT_Y", "1"));
static BINDINGS_ONLY: LazyLock<bool> = LazyLock::new(|| var_is("KN_BINDINGS_ONLY", "1"));
static MOUSE_SENS_BITS: LazyLock<AtomicU32> = LazyLock::new(|| {
    let sens = var_f32("KN_MOUSE_SENS")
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
    f32::from_bits(MOUSE_SENS_BITS.load(Ordering::Relaxed))
}

pub fn mouse_invert_y() -> bool {
    *MOUSE_INVERT_Y
}

/// Sensitivity times `factor` (`[`, `]`), within its bounds; logged.
pub fn adjust_mouse_sensitivity(factor: f32) -> f32 {
    let next = (mouse_sensitivity() * factor).clamp(MIN_MOUSE_SENS, MAX_MOUSE_SENS);
    MOUSE_SENS_BITS.store(next.to_bits(), Ordering::Relaxed);
    tracing::info!(
        sensitivity = format_args!("{next:.5}"),
        "mouse and keyboard: mouse sensitivity (KN_MOUSE_SENS) now"
    );
    next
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
    (b'X', X),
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
    (b'R', B),           // reload / back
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
/// foot (`Ctrl`, `Mouse3`), and `X` is Action / Melee (`X`, `Mouse4`).
const DEFAULT_BINDINGS: &str = "\
Sensitivity = 0.135
MoveUp = W
MoveDown = S
MoveLeft = A
MoveRight = D
RT = Mouse1
LT = Mouse2
A = Space, Enter
B = R, Backspace
X = X, Mouse4
Y = F
LB = Tab
RB = Q
LS = Shift
RS = Ctrl, Mouse3
Menu = Esc
View = V
DpadUp = Up
DpadDown = Down
DpadLeft = Left
DpadRight = Right
";

struct Bindings {
    buttons: Vec<(u8, u32)>,
    axes: [Vec<u8>; 10],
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
        _ => return None,
    })
}

fn parse(file: &str) -> Result<Bindings, String> {
    let mut b = Bindings {
        buttons: Vec::new(),
        axes: Default::default(),
    };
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
        let keys = input
            .split(',')
            .map(|k| key(k).ok_or_else(err))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((_, bit)) = BUTTON_NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(out))
        {
            b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
        } else {
            let index = AXES
                .iter()
                .position(|s| s.eq_ignore_ascii_case(out))
                .ok_or_else(err)?;
            b.axes[index].extend(keys);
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
    match parse(&text) {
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
            parse(DEFAULT_BINDINGS).unwrap_or(Bindings {
                buttons: Vec::new(),
                axes: Default::default(),
            })
        }
    }
});

/// The keys bound to each gamepad control, first choice first, for the keyboard
/// prompts (`kn_game::prompts::use_bound_keys`); `None` while mouse and keyboard
/// is off. The right stick is the mouse, so a look way without a key has none.
/// Ported from Darner (`mnk::prompt_keys`).
pub fn prompt_keys() -> Option<Vec<(PadControl, Vec<u8>)>> {
    enabled().then(|| bound_controls(&BINDINGS))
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
///   bound `Space` to `X`) and suppress `Shift` (`X`/`A`/`LS`) so `Shift`
///   accelerates/leans forward instead of pressing a face button or honking.
/// - Suppress `Ctrl` (`LS`/`RS`) while driving so `Ctrl` pitches/wheelies back
///   without honking, and map `E`/`H` fallback keys to Horn (`LS`).
fn driver_remap_button(vk: u8, bit: u32) -> Option<u32> {
    match (vk, bit) {
        (0x20, X | A) => Some(A),
        (0x10 | 0xA0 | 0xA1, X | A | LEFT_STICK) => None,
        (0x11 | 0xA2 | 0xA3, LEFT_STICK | RIGHT_STICK) => None,
        (b'E', RIGHT_SHOULDER) | (b'H', RIGHT_STICK) => Some(LEFT_STICK),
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
///   fresh `0 -> 1` `L3` rising edge when movement starts.
fn map_button_for_seat(vk: u8, bit: u32, driving: bool, moving: bool) -> Option<u32> {
    if driving {
        driver_remap_button(vk, bit)
    } else if bit == LEFT_STICK && is_shift_vk(vk) && !moving {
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

/// The pad from `bindings.ini` alone (`KN_BINDINGS_ONLY=1`). Driving, MoveUp
/// and MoveDown also press the right and left triggers, Space pulls the
/// handbrake (`A`), and Shift accelerates + pitches forward instead of braking.
fn bound_only_pad(keys: &[KeyState], b: &Bindings, driving: bool) -> PadState {
    let held = |vk: u8| {
        keys.iter()
            .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
    };
    let axis = |i: usize| -> f32 {
        if b.axes[i].iter().any(|&vk| held(vk)) {
            1.0
        } else {
            0.0
        }
    };
    let (lt, rt, left_x, up, down) = (axis(0), axis(1), axis(3) - axis(2), axis(5), axis(4));
    let (left_trigger, right_trigger, left_y) = if driving {
        let brake = lt.max(down);
        let shift = if any_shift_held(keys) { 1.0 } else { 0.0 };
        let ctrl = if any_ctrl_held(keys) { 1.0 } else { 0.0 };
        let throttle = rt.max(up).max(if brake == 0.0 { shift } else { 0.0 });
        (brake, throttle, shift - ctrl)
    } else {
        (lt, rt, up - down)
    };
    let moving = left_x != 0.0 || left_y != 0.0;
    let mut buttons = b.buttons.iter().fold(0, |all, &(vk, bit)| {
        if !held(vk) {
            return all;
        }
        match map_button_for_seat(vk, bit, driving, moving) {
            Some(mapped_bit) => all | mapped_bit,
            None => all,
        }
    });
    if driving
        && !b.buttons.iter().any(|&(vk, _)| vk == b'E')
        && held(b'E')
    {
        buttons |= LEFT_STICK;
    }
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x: axis(7) - axis(6),
        right_y: axis(9) - axis(8),
    }
}

/// The keys' pad: the table, and the file's buttons, a key the file binds
/// driving only that. Driving: W/Shift and S are throttle and brake, Space is
/// handbrake (`A`), Shift and Ctrl pitch forward/back (without handbrake/horn),
/// and E/H honks the horn (`LS`).
fn stand_in_pad(keys: &[KeyState], seat: VehicleSeat) -> PadState {
    stand_in_pad_with(keys, &BINDINGS, *BINDINGS_ONLY, seat)
}

fn stand_in_pad_with(
    keys: &[KeyState],
    b: &Bindings,
    bindings_only: bool,
    seat: VehicleSeat,
) -> PadState {
    let driving = seat == VehicleSeat::Driver;
    if bindings_only {
        return bound_only_pad(keys, b, driving);
    }
    let on_key = |vk: u8| -> f32 {
        if keys.iter().any(|k| pad_key(k) == vk) {
            1.0
        } else {
            0.0
        }
    };
    let rebound = |vk: u8| b.buttons.iter().any(|&(key, _)| same_key(key, vk));
    let on = |vk: u8| if rebound(vk) { 0.0 } else { on_key(vk) };
    let left_x = on(KEY_MOVE_RIGHT) - on(KEY_MOVE_LEFT);
    let (left_trigger, right_trigger, left_y) = if driving {
        let brake = on(KEY_LT).max(on(KEY_MOVE_DOWN));
        let shift = if any_shift_held(keys) { 1.0 } else { 0.0 };
        let ctrl = if any_ctrl_held(keys) { 1.0 } else { 0.0 };
        let throttle = on(KEY_RT)
            .max(on(KEY_MOVE_UP))
            .max(if brake == 0.0 { shift } else { 0.0 });
        (brake, throttle, shift - ctrl)
    } else {
        (on(KEY_LT), on(KEY_RT), on(KEY_MOVE_UP) - on(KEY_MOVE_DOWN))
    };
    let moving = left_x != 0.0 || left_y != 0.0;
    let buttons = FALLBACK_BUTTONS
        .iter()
        .filter(|&&(vk, _)| !rebound(vk) && on_key(vk) != 0.0)
        .fold(0, |all, &(vk, bit)| {
            match map_button_for_seat(vk, bit, driving, moving) {
                Some(mapped_bit) => all | mapped_bit,
                None => all,
            }
        });
    let buttons = b.buttons.iter().fold(buttons, |all, &(vk, bit)| {
        if keys
            .iter()
            .any(|k| pad_key(k) == vk || same_key(vk, k.virtual_key))
        {
            match map_button_for_seat(vk, bit, driving, moving) {
                Some(mapped_bit) => all | mapped_bit,
                None => all,
            }
        } else {
            all
        }
    });
    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x: on(KEY_LOOK_RIGHT) - on(KEY_LOOK_LEFT),
        right_y: on(KEY_LOOK_UP) - on(KEY_LOOK_DOWN),
    }
}

// ---------------------------------------------------------------------------
// The mouse.
// ---------------------------------------------------------------------------

const LIVE_US: u64 = 100_000;
const BLEND_US: u64 = 1_500;

#[derive(Default)]
struct CameraMotion {
    pending: VecDeque<(u64, i32, i32)>,
    /// `(block, when, delta)` of the last hand-out, for the second camera.
    blend: Option<(usize, u64, (i32, i32))>,
}

impl CameraMotion {
    fn discard_stale(&mut self, now: u64) {
        while self
            .pending
            .front()
            .is_some_and(|&(at, _, _)| now.saturating_sub(at) >= LIVE_US)
        {
            self.pending.pop_front();
        }
    }

    fn take(&mut self, block: usize, now: u64, had_look: bool) -> (i32, i32) {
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
        let delta = self
            .pending
            .drain(..)
            .fold((0i32, 0i32), |(dx, dy), (_, x, y)| {
                (dx.wrapping_add(x), dy.wrapping_add(y))
            });
        self.blend = Some((block, now, delta));
        delta
    }
}

static GAME_HWND: AtomicUsize = AtomicUsize::new(0);
static MOTION: Mutex<CameraMotion> = Mutex::new(CameraMotion {
    pending: VecDeque::new(),
    blend: None,
});
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
static WHEEL_DX: AtomicI32 = AtomicI32::new(0);
static WHEEL_DY: AtomicI32 = AtomicI32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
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

pub fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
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
pub fn take_mouse_delta_for_block(block: usize) -> (i32, i32) {
    if !mouse_captured() {
        clear_camera_motion();
        return (0, 0);
    }
    let mut motion = lock(&MOTION);
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    motion.take(block, now, last != 0)
}

/// Asks for raw mouse input on the title's window (its own thread).
pub(crate) fn register_raw_mouse(hwnd: HWND) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    if !native_mouse_allowed() || hwnd.is_null() {
        return;
    }
    // SAFETY: a plain query.
    if !unsafe { wm::GetParent(hwnd) }.is_null() {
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
        if mousehook::cached_radial_wheel_active() {
            WHEEL_DX.fetch_add(dx, Ordering::Relaxed);
            WHEEL_DY.fetch_add(dy, Ordering::Relaxed);
        } else if !mousehook::active() || mousehook::gameplay_live() {
            let mut motion = lock(&MOTION);
            let now = now_us();
            motion.discard_stale(now);
            motion.pending.push_back((now, dx, dy));
        }
    }
}

/// Keeps the cursor inside the window's client area (1 px in).
pub(crate) fn refresh_cursor_clip(hwnd: HWND) {
    if !mouse_captured() || hwnd.is_null() {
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
    let capture = capture && native_mouse_enabled();
    if CAPTURED.swap(capture, Ordering::SeqCst) == capture {
        return;
    }
    clear_camera_motion();
    WHEEL_DX.store(0, Ordering::Relaxed);
    WHEEL_DY.store(0, Ordering::Relaxed);
    let hwnd = GAME_HWND.load(Ordering::Relaxed) as HWND;
    if capture {
        // Buttons already down (the click that took it) stay the player's own.
        SWALLOWED.store(LATCHED.load(Ordering::Relaxed), Ordering::Relaxed);
        refresh_cursor_clip(hwnd);
        tracing::info!("mouse and keyboard: mouse captured");
    } else {
        SWALLOWED.store(0, Ordering::Relaxed);
        DRIVER_AIMING.store(false, Ordering::Relaxed);
        // SAFETY: lets the cursor go.
        unsafe { wm::ClipCursor(std::ptr::null()) };
        tracing::info!(
            cause = mousehook::menu_or_paused_cause(),
            "mouse and keyboard: mouse let go"
        );
    }
    notify_window_cursor(hwnd);
}

fn focused() -> bool {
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
    } else {
        LATCHED.fetch_and(!bit, Ordering::Relaxed);
        SWALLOWED.fetch_and(!bit, Ordering::Relaxed);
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
    LATCHED.store(0, Ordering::Relaxed);
    DRIVER_AIMING.store(false, Ordering::Relaxed);
    apply_capture(false);
}

/// F6: let the mouse go, or take it back.
pub(crate) fn toggle_capture() {
    let wants = !USER_WANTS.load(Ordering::Relaxed);
    USER_WANTS.store(wants, Ordering::Relaxed);
    tracing::info!(wants, "mouse and keyboard: F6");
}

/// The mouse buttons as the pad, by seat, and the weapon wheel's stick.
fn mouse_pad(seat: VehicleSeat) -> PadState {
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
    if !mouse_captured() {
        DRIVER_AIMING.store(false, Ordering::Relaxed);
        return pad;
    }
    let held = LATCHED.load(Ordering::Relaxed) & !SWALLOWED.load(Ordering::Relaxed);
    let (lmb, rmb, mmb) = (held & 1 << 1 != 0, held & 1 << 2 != 0, held & 1 << 4 != 0);
    let driving = seat == VehicleSeat::Driver;
    let b = &*BINDINGS;
    let mut mmb_bound = false;
    for &(vk, bit) in &b.buttons {
        if matches!(vk, 4..=6) && (held & (1 << vk)) != 0 {
            if vk == 4 {
                mmb_bound = true;
            }
            let mapped = if driving {
                driver_remap_button(vk, bit)
            } else {
                Some(bit)
            };
            if let Some(mapped_bit) = mapped {
                pad.buttons |= mapped_bit;
            }
        }
    }
    if mmb && !mmb_bound {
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
        pad.left_trigger = if rmb { 1.0 } else { 0.0 };
        pad.right_trigger = if lmb { 1.0 } else { 0.0 };
    }
    pad
}

/// One poll's stand-in pad from the keys and the mouse; also takes the mouse
/// or lets it go for what is on the screen.
pub(super) fn pad(keys: &[KeyState]) -> PadState {
    let in_menu = mousehook::is_menu_or_paused() || crate::settings::is_open();
    apply_capture(USER_WANTS.load(Ordering::Relaxed) && focused() && !in_menu);
    let seat = mousehook::vehicle_seat();
    let k = stand_in_pad(keys, seat);
    let m = mouse_pad(seat);
    let further = |a: f32, b: f32| if b.abs() > a.abs() { b } else { a };
    PadState {
        buttons: k.buttons | m.buttons,
        left_trigger: further(k.left_trigger, m.left_trigger),
        right_trigger: further(k.right_trigger, m.right_trigger),
        left_x: k.left_x,
        left_y: k.left_y,
        right_x: further(k.right_x, m.right_x),
        right_y: further(k.right_y, m.right_y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(b.buttons.contains(&(b'X', X)), "X -> X (Action / Melee)");
        assert!(b.buttons.contains(&(0x05, X)), "Mouse4 -> X (Action / Melee)");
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
        assert_eq!(keys_for(PadControl::X), vec![b'X', 0x05]);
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
    fn on_foot_and_driving_space_shift_ctrl_x_and_horn_follow_pc_defaults() {
        let defaults = parse(DEFAULT_BINDINGS).unwrap();
        let eval = |vks: &[u8], seat: VehicleSeat| stand_in_pad_with(&held(vks), &defaults, false, seat);

        // Space: Jump (A) on foot and as passenger, Handbrake (A) when driving.
        assert_eq!(eval(&[0x20], VehicleSeat::None).buttons, A);
        assert_eq!(eval(&[0x20], VehicleSeat::Passenger).buttons, A);
        assert_eq!(eval(&[0x20], VehicleSeat::Driver).buttons, A);

        // X key: Action / Melee (X) on foot.
        assert_eq!(eval(&[b'X'], VehicleSeat::None).buttons, X);

        // Shift while driving: suppresses A | X | LEFT_STICK and drives RT throttle + forward pitch (+1.0).
        let drv_shift = eval(&[0xA0], VehicleSeat::Driver);
        assert_eq!(
            drv_shift.buttons & (A | X | LEFT_STICK),
            0,
            "Shift must not press A, X, or L3 horn while driving"
        );
        assert_eq!(drv_shift.right_trigger, 1.0);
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

    #[test]
    fn driving_rmb_engages_precision_aim_without_triggering_lb_weapon_wheel() {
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
    fn camera_hitch_drops_stale_packets_and_keeps_fresh_aim_for_both_cameras() {
        let mut motion = CameraMotion::default();
        assert_eq!(motion.take(1, 1, false), (0, 0));
        motion.pending.extend([
            (2, 500, 500),
            (50_000, 100, 100),
            (50_001, 3, -2),
            (149_999, -1, 4),
        ]);
        assert_eq!(motion.take(1, 150_000, true), (2, 2));
        assert_eq!(motion.take(2, 150_500, true), (2, 2));
        assert_eq!(motion.take(1, 151_000, true), (0, 0));
    }
}
