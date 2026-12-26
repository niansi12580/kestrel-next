//! Full Mouse & Keyboard support for `kestrel-next` (`KN_CONTROLS=auto|mnk|pad`).
//!
//! - Raw Input (`WM_INPUT`) mouse look mapped smoothly to the right analog stick
//! - Mouse buttons: LMB = Right Trigger (Shoot/Gas), RMB = Left Trigger (Aim/Brake),
//!   MMB = Right Stick Click, Mouse4 = reload in the shipped preset, XButton2 = RB
//! - Scroll wheel (`WM_MOUSEWHEEL`) for weapon/radio cycling (`KN_WHEEL_SENS`, `KN_WHEEL_SCROLL_INVERT`)
//! - Natural PC action keybinds + customizable `controls.ini` beside `kestrel-next`
//! - Auto cursor capture on window click (when in `mnk` mode or no controller used),
//!   auto release on focus loss, `F10` menu open, or `Alt+Tab`

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering};
use std::time::Instant;

use super::scopezoom::ScopeZoom;
use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK,
    UP, VIEW, X, Y, KeyState,
};
use crate::mousehook::{self, VehicleSeat};
pub use crate::vehicle::AutoCenterMode;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}

pub fn controls_mode() -> ControlsMode {
    static MODE: OnceLock<ControlsMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let v = kn_core::env_var("KN_CONTROLS")
            .or_else(|_| std::env::var("DARNER_CONTROLS"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match v.as_str() {
            "mnk" | "kbm" | "kb" | "mouse" | "keyboard" => ControlsMode::Mnk,
            "pad" | "controller" | "gamepad" => ControlsMode::Pad,
            _ => ControlsMode::Auto,
        }
    })
}

pub fn mnk_enabled() -> bool {
    controls_mode() != ControlsMode::Pad
}

static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
static PROMPT_DX: AtomicI32 = AtomicI32::new(0);
static PROMPT_DY: AtomicI32 = AtomicI32::new(0);
static PROMPT_PREV_BUTTONS: AtomicU32 = AtomicU32::new(0);
static WHEEL_ACCUM: AtomicI32 = AtomicI32::new(0);
static MOUSE_BUTTONS: AtomicU32 = AtomicU32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
static REGISTERED: AtomicBool = AtomicBool::new(false);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
static AIM_SENS_BITS: AtomicU32 = AtomicU32::new(DEFAULT_AIM_SENS.to_bits());
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static WHEEL_INVERT: AtomicBool = AtomicBool::new(false);
static KEYBOARD_DRIVING_WANTED: AtomicBool = AtomicBool::new(true);
static VEHICLE_AUTO_CENTER_MODE: AtomicU8 = AtomicU8::new(AutoCenterMode::On as u8);
static AUTO_CENTER_DELAY_BITS: AtomicU32 = AtomicU32::new(1.5_f32.to_bits());
static SCROLL_SCOPE_ZOOM: AtomicBool = AtomicBool::new(true);
static SCOPE_SENS_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
/// Progressive keyboard steering time constant in milliseconds (`0.0` = off).
static SMOOTH_STEER_MS_BITS: AtomicU32 = AtomicU32::new(0.0_f32.to_bits());
static SMOOTH_STEER_ENV_LOCKED: AtomicBool = AtomicBool::new(false);
/// `wheel_phone_back` (on by default; `wheel_phone_back = 0` in `controls.ini` keeps
/// `Ctrl` a lean key even while the phone is open at the wheel, #4559).
static WHEEL_PHONE_BACK: AtomicBool = AtomicBool::new(true);
static F10_SWALLOW_MB: AtomicU32 = AtomicU32::new(0);
static CONTROLS_INI_PATH: OnceLock<PathBuf> = OnceLock::new();
static MONO_START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn mono_now_us() -> u64 {
    MONO_START.elapsed().as_micros() as u64 + 1
}

pub const DEFAULT_AUTO_CENTER_DELAY: f32 = 1.5;
pub const MIN_AUTO_CENTER_DELAY: f32 = 0.5;
pub const MAX_AUTO_CENTER_DELAY: f32 = 2.5;

pub const DEFAULT_AIM_SENS: f32 = 0.60;
const MIN_AIM_SENS: f32 = 0.10;
const MAX_AIM_SENS: f32 = 1.00;

fn aim_gain(value: Option<f32>) -> f32 {
    value
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(DEFAULT_AIM_SENS)
        .clamp(MIN_AIM_SENS, MAX_AIM_SENS)
}

pub const DEFAULT_SCOPE_SENS: f32 = 1.0;
pub const MIN_SCOPE_SENS: f32 = 0.1;
pub const MAX_SCOPE_SENS: f32 = 2.0;
/// Vertical field of view (degrees) at or below which a scoped rifle is looking through its optic.
const SCOPE_VIEW: f32 = 30.0;
/// Title's normal unzoomed vertical field of view (degrees).
const UNZOOMED_VIEW: f32 = 50.0;

pub const DEFAULT_SMOOTH_STEER_MS: f32 = 120.0;
pub const MIN_SMOOTH_STEER_MS: f32 = 30.0;
pub const MAX_SMOOTH_STEER_MS: f32 = 500.0;
const STEER_RELEASE_SCALE: f32 = 0.55;
const DRAG_DEAD_ZONE: f32 = 0.20;
const STEER_MAX_DT_S: f32 = 0.10;
const STEER_SNAP_EPS: f32 = 0.005;
/// Capture handoff across the F10 settings menu open/close lifecycle:
/// 0 = idle, 1 = F10 released capture before the 8 ms poll thread opened the
/// menu, 2 = menu observed open (re-capture once it closes).
const MENU_CAP_IDLE: u8 = 0;
const MENU_CAP_F10_PENDING: u8 = 1;
const MENU_CAP_OPEN: u8 = 2;
static MENU_CAPTURE: AtomicU8 = AtomicU8::new(MENU_CAP_IDLE);

const MB_LEFT: u32 = 1 << 0;
const MB_RIGHT: u32 = 1 << 1;
const MB_MIDDLE: u32 = 1 << 2;
const MB_X1: u32 = 1 << 3;
const MB_X2: u32 = 1 << 4;

/// Drains mouse button rising edges and raw motion deltas since the last poll for live UI prompt switching.
pub(super) fn take_prompt_mouse() -> (bool, i32, i32) {
    let cur = MOUSE_BUTTONS.load(Ordering::Relaxed);
    let prev = PROMPT_PREV_BUTTONS.swap(cur, Ordering::Relaxed);
    let clicked = (cur & !prev) != 0;
    let dx = PROMPT_DX.swap(0, Ordering::Relaxed);
    let dy = PROMPT_DY.swap(0, Ordering::Relaxed);
    (clicked, dx, dy)
}

#[derive(Clone, Default)]
pub(super) struct FlightBinds {
    pub(super) throttle_up: Vec<u8>,
    pub(super) throttle_down: Vec<u8>,
    pub(super) yaw_left: Vec<u8>,
    pub(super) yaw_right: Vec<u8>,
    pub(super) pitch_down: Vec<u8>,
    pub(super) pitch_up: Vec<u8>,
    pub(super) roll_left: Vec<u8>,
    pub(super) roll_right: Vec<u8>,
    pub(super) fire: Vec<u8>,
    pub(super) gear: Vec<u8>,
}

impl FlightBinds {
    pub(super) fn is_empty(&self) -> bool {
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

    /// Classic PC aircraft profile (`W`/`S` throttle, `A`/`D` rudder, numpad or `I`/`J`/`K`/`L` pitch & roll).
    pub(super) fn classic_pc() -> Self {
        Self {
            throttle_up: vec![b'W', 0x6B],
            throttle_down: vec![b'S', 0x6D],
            yaw_left: vec![b'A', 0x67],
            yaw_right: vec![b'D', 0x69],
            pitch_down: vec![0x68, b'I'],
            pitch_up: vec![0x65, b'K'],
            roll_left: vec![0x64, b'J'],
            roll_right: vec![0x66, b'L'],
            fire: vec![0x20, 0x60],
            gear: vec![b'G'],
        }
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
        .any(|list| list.iter().any(|&b| same_vk(b, vk)))
    }
}

struct Bindings {
    // Map of virtual key code -> button bit
    buttons: Vec<(u8, u32)>,
    left_trigger_vk: u8,
    right_trigger_vk: u8,
    move_up: u8,
    move_down: u8,
    move_left: u8,
    move_right: u8,
    keyboard_driving: bool,
    handbrake_vk: u8,
    /// Held while driving: horn (presses LS). None by default.
    horn_vks: Vec<u8>,
    /// Held while driving: radio / vehicle menu (presses D-pad Left). None by default.
    radio_vks: Vec<u8>,
    /// Held while driving: headlights (presses X). None by default.
    headlights_vks: Vec<u8>,
    /// Pilot-seat aircraft bindings (`flight_*`). None by default.
    flight: FlightBinds,
}

fn parse_vk(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_uppercase();
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(b);
        }
    }
    if let Some(hex) = s.strip_prefix("0X") {
        if let Ok(v) = u8::from_str_radix(hex, 16) {
            return Some(v);
        }
    }
    match s.as_str() {
        "MOUSE1" | "LMB" | "LEFTMOUSE" => Some(0x01),
        "MOUSE2" | "RMB" | "RIGHTMOUSE" => Some(0x02),
        "MOUSE3" | "MMB" => Some(0x04),
        "MOUSE4" | "XBUTTON1" => Some(0x05),
        "MOUSE5" | "XBUTTON2" => Some(0x06),
        "SPACE" | "SPACEBAR" => Some(0x20),
        "SHIFT" => Some(0x10),
        "LSHIFT" | "LEFT_SHIFT" | "LEFTSHIFT" => Some(0xA0),
        "RSHIFT" | "RIGHT_SHIFT" | "RIGHTSHIFT" => Some(0xA1),
        "CTRL" | "CONTROL" => Some(0x11),
        "LCTRL" | "LCONTROL" | "LEFT_CTRL" | "LEFTCTRL" => Some(0xA2),
        "RCTRL" | "RCONTROL" | "RIGHT_CTRL" | "RIGHTCTRL" => Some(0xA3),
        "ALT" | "MENU" => Some(0x12),
        "LALT" | "LMENU" | "LEFT_ALT" | "LEFTALT" => Some(0xA4),
        "RALT" | "RMENU" | "RIGHT_ALT" | "RIGHTALT" => Some(0xA5),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "ESC" | "ESCAPE" => Some(0x1B),
        "BACKSPACE" | "BACK" => Some(0x08),
        "UP" | "ARROW_UP" => Some(0x26),
        "DOWN" | "ARROW_DOWN" => Some(0x28),
        "LEFT" | "ARROW_LEFT" => Some(0x25),
        "RIGHT" | "ARROW_RIGHT" => Some(0x27),
        "CAPSLOCK" | "CAPS" => Some(0x14),
        "INSERT" | "INS" => Some(0x2D),
        "DELETE" | "DEL" => Some(0x2E),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PAGEUP" | "PGUP" => Some(0x21),
        "PAGEDOWN" | "PGDN" => Some(0x22),
        "F1" => Some(0x70),
        "F2" => Some(0x71),
        "F3" => Some(0x72),
        "F4" => Some(0x73),
        "F5" => Some(0x74),
        "F6" => Some(0x75),
        "F7" => Some(0x76),
        "F8" => Some(0x77),
        "F9" => Some(0x78),
        "F10" => Some(0x79),
        "F11" => Some(0x7A),
        "F12" => Some(0x7B),
        "NUM0" | "NUMPAD0" => Some(0x60),
        "NUM1" | "NUMPAD1" => Some(0x61),
        "NUM2" | "NUMPAD2" => Some(0x62),
        "NUM3" | "NUMPAD3" => Some(0x63),
        "NUM4" | "NUMPAD4" => Some(0x64),
        "NUM5" | "NUMPAD5" => Some(0x65),
        "NUM6" | "NUMPAD6" => Some(0x66),
        "NUM7" | "NUMPAD7" => Some(0x67),
        "NUM8" | "NUMPAD8" => Some(0x68),
        "NUM9" | "NUMPAD9" => Some(0x69),
        "NUM+" | "NUMPLUS" | "NUMADD" | "NUMPAD_ADD" | "ADD" => Some(0x6B),
        "NUM-" | "NUMMINUS" | "NUMSUBTRACT" | "NUMPAD_SUBTRACT" | "SUBTRACT" => Some(0x6D),
        "MINUS" | "-" => Some(0xBD),
        "EQUALS" | "PLUS" | "=" => Some(0xBB),
        "COMMA" | "," => Some(0xBC),
        "PERIOD" | "DOT" | "." => Some(0xBE),
        "SLASH" | "/" => Some(0xBF),
        "SEMICOLON" | ";" => Some(0xBA),
        "LBRACKET" | "[" => Some(0xDB),
        "RBRACKET" | "]" => Some(0xDD),
        "BACKSLASH" | "\\" => Some(0xDC),
        "GRAVE" | "TILDE" | "`" => Some(0xC0),
        "QUOTE" | "'" => Some(0xDE),
        _ => None,
    }
}

fn parse_ini_text(text: &str) -> HashMap<String, String> {
    let mut custom = HashMap::new();
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let t = line.split([';', '#']).next().unwrap_or("").trim();
        if t.is_empty() || t.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            let key = k.trim().trim_start_matches('\u{FEFF}').to_ascii_lowercase();
            let val = v.trim().to_owned();
            if !key.is_empty() && !val.is_empty() {
                custom.insert(key, val);
            }
        }
    }
    custom
}

fn key_held(keys: &[KeyState], vk: u8) -> bool {
    // `gameinput::host::keys()` intentionally omits generic VK_SHIFT/CONTROL/MENU
    // (0x10..=0x12) and reports left/right virtual keys (0xA0..=0xA5) instead.
    match vk {
        0x10 => keys.iter().any(|k| matches!(k.virtual_key, 0x10 | 0xA0 | 0xA1)),
        0x11 => keys.iter().any(|k| matches!(k.virtual_key, 0x11 | 0xA2 | 0xA3)),
        0x12 => keys.iter().any(|k| matches!(k.virtual_key, 0x12 | 0xA4 | 0xA5)),
        _ => keys.iter().any(|k| k.virtual_key == vk),
    }
}

fn parse_bool_flag(raw: &str, default: bool) -> bool {
    let t = raw.trim();
    if t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("on") {
        true
    } else if t == "0" || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("off") {
        false
    } else {
        default
    }
}

pub fn parse_auto_center_mode(raw: &str) -> AutoCenterMode {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("auto") {
        AutoCenterMode::Auto
    } else if t == "0" || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("off") {
        AutoCenterMode::Off
    } else {
        AutoCenterMode::On
    }
}

pub fn parse_smooth_steering_ms(raw: &str) -> Option<f32> {
    let t = raw.trim();
    if t.is_empty() || t == "0" || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("off") {
        None
    } else if t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("on") {
        Some(DEFAULT_SMOOTH_STEER_MS)
    } else if let Ok(ms) = t.parse::<f32>()
        && ms.is_finite()
        && ms > 0.0
    {
        Some(ms.clamp(MIN_SMOOTH_STEER_MS, MAX_SMOOTH_STEER_MS))
    } else {
        None
    }
}

fn update_ini_key_in_text(existing: &str, key: &str, value: &str) -> String {
    let has_bom = existing.starts_with('\u{FEFF}');
    let body = existing.trim_start_matches('\u{FEFF}');
    let line_ending = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;

    for raw_line in body.lines() {
        let code_part = raw_line.split([';', '#']).next().unwrap_or("").trim();
        let comment_idx = raw_line.find([';', '#']);
        if !replaced
            && !code_part.is_empty()
            && !code_part.starts_with('[')
            && let Some((k, _)) = code_part.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            let suffix = comment_idx
                .map(|idx| format!(" {}", raw_line[idx..].trim_end()))
                .unwrap_or_default();
            lines.push(format!("{key} = {value}{suffix}"));
            replaced = true;
        } else {
            lines.push(raw_line.to_owned());
        }
    }

    if !replaced {
        if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
        }
        lines.push(format!("{key} = {value}"));
    }

    let mut out = String::new();
    if has_bom {
        out.push('\u{FEFF}');
    }
    out.push_str(&lines.join(line_ending));
    out.push_str(line_ending);
    out
}

fn resolve_controls_ini_write_path() -> Option<PathBuf> {
    let _ = load_config();
    CONTROLS_INI_PATH.get().cloned()
}

/// Persists a `key = value` control setting to `controls.ini`, preserving comments and BOM.
pub fn save_control_setting(key: &str, value: &str) {
    let Some(path) = resolve_controls_ini_write_path() else {
        return;
    };
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            tracing::warn!(path = %path.display(), key, error = %e, "controls.ini unreadable, not overwriting");
            return;
        }
    };
    let updated = update_ini_key_in_text(&existing, key, value);
    if let Err(e) = std::fs::write(&path, updated) {
        tracing::warn!(path = %path.display(), key, error = %e, "failed to save controls.ini setting");
    }
}

fn load_config() -> &'static Bindings {
    static CONFIG: OnceLock<Bindings> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let mut sens = kn_core::env_var("KN_MOUSE_SENS")
            .or_else(|_| std::env::var("DARNER_MOUSE_SENS"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.05)
            .unwrap_or(1.0);
        let mut invert_y = kn_core::env_var("KN_MOUSE_INVERT_Y")
            .or_else(|_| std::env::var("DARNER_MOUSE_INVERT_Y"))
            .is_ok_and(|v| parse_bool_flag(&v, false));
        let mut wheel_inv = kn_core::env_var("KN_WHEEL_SCROLL_INVERT")
            .or_else(|_| std::env::var("DARNER_WHEEL_SCROLL_INVERT"))
            .is_ok_and(|v| parse_bool_flag(&v, false));
        let env_ac = kn_core::env_var("KN_VEHICLE_AUTO_CENTER")
            .or_else(|_| std::env::var("DARNER_VEHICLE_AUTO_CENTER"))
            .ok();
        let mut auto_center = env_ac
            .as_deref()
            .map_or(AutoCenterMode::On, parse_auto_center_mode);
        let env_ac_delay = kn_core::env_var("KN_VEHICLE_AUTO_CENTER_DELAY").ok();
        let mut auto_center_delay = env_ac_delay
            .as_deref()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_AUTO_CENTER_DELAY)
            .clamp(MIN_AUTO_CENTER_DELAY, MAX_AUTO_CENTER_DELAY);
        let env_scope_zoom = kn_core::env_var("KN_SCROLL_SCOPE_ZOOM").ok();
        let mut scope_zoom = env_scope_zoom
            .as_deref()
            .map_or(true, |v| parse_bool_flag(v, true));
        let env_scope_sens = kn_core::env_var("KN_SCOPE_SENS").ok();
        let mut scope_sens = env_scope_sens
            .as_deref()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(DEFAULT_SCOPE_SENS)
            .clamp(MIN_SCOPE_SENS, MAX_SCOPE_SENS);
        let env_smooth_steer = kn_core::env_var("KN_SMOOTH_STEERING").ok();

        let mut custom: HashMap<String, String> = HashMap::new();
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(explicit) = kn_core::env_var("KN_CONTROLS_INI") {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(root) = exe.parent().and_then(|p| p.parent()) {
                candidates.push(root.join("controls.ini"));
                candidates.push(root.join("data").join("7952987A").join("controls.ini"));
            }
            if let Some(bin) = exe.parent() {
                candidates.push(bin.join("controls.ini"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("controls.ini"));
        }
        let default_write_path = candidates.first().cloned();
        let mut loaded_path: Option<PathBuf> = None;
        for path in candidates {
            if let Ok(text) = std::fs::read_to_string(&path) {
                custom = parse_ini_text(&text);
                tracing::info!(
                    path = %path.display(),
                    entries = custom.len(),
                    "loaded custom controls.ini"
                );
                loaded_path = Some(path);
                break;
            }
        }
        if let Some(write_path) = loaded_path.or(default_write_path) {
            let _ = CONTROLS_INI_PATH.set(write_path);
        }

        if let Some(v) = custom
            .get("sensitivity")
            .or_else(|| custom.get("mouse_sensitivity"))
            .and_then(|s| s.parse::<f32>().ok())
        {
            if v.is_finite() && v >= 0.01 {
                sens = v;
            }
        }
        let aim_sens = aim_gain(custom.get("aim_sensitivity").and_then(|s| s.parse().ok()));
        if let Some(v) = custom.get("invert_y") {
            invert_y = parse_bool_flag(v, invert_y);
        }
        if let Some(v) = custom.get("wheel_invert") {
            wheel_inv = parse_bool_flag(v, wheel_inv);
        }
        if env_ac.is_none()
            && let Some(v) = custom.get("vehicle_auto_center")
        {
            auto_center = parse_auto_center_mode(v);
        }
        if env_ac_delay.is_none()
            && let Some(v) = custom
                .get("vehicle_auto_center_delay")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
        {
            auto_center_delay = v.clamp(MIN_AUTO_CENTER_DELAY, MAX_AUTO_CENTER_DELAY);
        }
        if env_scope_zoom.is_none()
            && let Some(v) = custom.get("scroll_scope_zoom")
        {
            scope_zoom = parse_bool_flag(v, scope_zoom);
        }
        if env_scope_sens.is_none()
            && let Some(v) = custom
                .get("scope_sensitivity")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
        {
            scope_sens = v.clamp(MIN_SCOPE_SENS, MAX_SCOPE_SENS);
        }
        let smooth_steer_ms = if let Some(ref env_val) = env_smooth_steer {
            SMOOTH_STEER_ENV_LOCKED.store(true, Ordering::Relaxed);
            parse_smooth_steering_ms(env_val)
        } else {
            custom
                .get("smooth_steering")
                .and_then(|v| parse_smooth_steering_ms(v))
        };
        let wheel_phone_back = custom
            .get("wheel_phone_back")
            .is_none_or(|v| parse_bool_flag(v, true));

        let bindings = build_bindings(&custom);

        SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
        AIM_SENS_BITS.store(aim_sens.to_bits(), Ordering::Relaxed);
        INVERT_Y.store(invert_y, Ordering::Relaxed);
        WHEEL_INVERT.store(wheel_inv, Ordering::Relaxed);
        KEYBOARD_DRIVING_WANTED.store(bindings.keyboard_driving, Ordering::Relaxed);
        VEHICLE_AUTO_CENTER_MODE.store(auto_center as u8, Ordering::Relaxed);
        AUTO_CENTER_DELAY_BITS.store(auto_center_delay.to_bits(), Ordering::Relaxed);
        SCROLL_SCOPE_ZOOM.store(scope_zoom, Ordering::Relaxed);
        SCOPE_SENS_BITS.store(scope_sens.to_bits(), Ordering::Relaxed);
        SMOOTH_STEER_MS_BITS.store(smooth_steer_ms.unwrap_or(0.0).to_bits(), Ordering::Relaxed);
        WHEEL_PHONE_BACK.store(wheel_phone_back, Ordering::Relaxed);

        tracing::info!(
            sensitivity = sens,
            aim_sensitivity = aim_sens,
            invert_y,
            wheel_invert = wheel_inv,
            vehicle_auto_center = auto_center.as_str(),
            vehicle_auto_center_delay = auto_center_delay,
            scroll_scope_zoom = scope_zoom,
            scope_sensitivity = scope_sens,
            smooth_steering_ms = ?smooth_steer_ms,
            binds = bindings.buttons.len(),
            "mouse & keyboard config ready"
        );

        bindings
    })
}

fn build_bindings(custom: &HashMap<String, String>) -> Bindings {
    let key_for = |names: &[&str], default: u8| -> Vec<u8> {
        for &name in names {
            if let Some(raw) = custom.get(name) {
                let trimmed = raw.trim();
                if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("unbound")
                {
                    return Vec::new();
                }
                let parsed: Vec<u8> = trimmed
                    .split(',')
                    .filter_map(|part| parse_vk(part.trim()))
                    .collect();
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
        vec![default]
    };

    // Supports both controls.ini names (sprint, jump, action, melee, enter_vehicle, ...)
    // and Darner bindings.ini names (A, X, Y, B, LB, RB, LS, RS, Menu, View, DpadUp, MoveUp, ...),
    // including comma-separated multi-key binds (e.g. `A = Space, Enter`).
    let mut buttons: Vec<(u8, u32)> = Vec::new();
    // Preserve old controls.ini aliases ("action" was pad X, "reload" was B).
    // New presets use the actual pad names. A missing partner picks the first
    // free key; an explicit "none" is an empty list and must stay unbound.
    let legacy = custom.contains_key("action") || custom.contains_key("reload");
    let (reload, back) = if legacy { (b'X', b'R') } else { (b'R', b'X') };
    let x = key_for(&["x", "action"], 0);
    let b = key_for(&["b", "reload"], 0);
    for (keys, other, defaults, bit) in [(&x, &b, [reload, back], X), (&b, &x, [back, reload], B)] {
        if keys.as_slice() == [0] {
            if let Some(key) = defaults.into_iter().find(|k| !other.contains(k)) {
                buttons.push((key, bit));
            }
        } else {
            buttons.extend(keys.iter().map(|&key| (key, bit)));
        }
    }

    let mut push_bind = |names: &[&str], default: u8, bit: u32| {
        for vk in key_for(names, default) {
            buttons.push((vk, bit));
        }
    };
    push_bind(&["menu", "start"], 0x1B, MENU);
    push_bind(&["pause"], b'P', MENU);
    push_bind(&["view", "back", "select"], b'V', VIEW);
    push_bind(&["map"], b'M', MENU);
    push_bind(&["a", "jump"], 0x20, A);
    push_bind(&["confirm"], 0x0D, A);
    push_bind(&["cancel"], 0x08, B);
    push_bind(&["y", "enter_vehicle"], b'F', Y);
    push_bind(&["interact"], b'E', RIGHT);
    push_bind(&["lb", "weapon_wheel"], 0x09, LEFT_SHOULDER);
    push_bind(&["rb", "cover"], b'Q', RIGHT_SHOULDER);
    push_bind(&["ls", "sprint"], 0x10, LEFT_STICK);
    push_bind(&["rs", "crouch"], 0x11, RIGHT_STICK);
    push_bind(&["look_behind"], b'C', RIGHT_STICK);
    push_bind(&["dpadup", "dpad_up"], 0x26, UP);
    push_bind(&["dpaddown", "dpad_down"], 0x28, DOWN);
    push_bind(&["dpadleft", "dpad_left"], 0x25, LEFT);
    push_bind(&["dpadright", "dpad_right"], 0x27, RIGHT);
    // `melee`: additional keys for X beside action's, none by default (#990).
    for vk in key_for(&["melee"], 0) {
        if vk != 0 {
            buttons.push((vk, X));
        }
    }
    // `phone`: optional extra keys for D-pad Up beside `dpad_up` and `1`.
    for vk in key_for(&["phone"], 0) {
        if vk != 0 {
            buttons.push((vk, UP));
        }
    }
    buttons.push((b'1', UP));
    buttons.push((b'2', DOWN));
    buttons.push((b'3', LEFT));
    buttons.push((b'4', RIGHT));

    let single_key = |names: &[&str], default: u8| -> u8 {
        for &name in names {
            if let Some(raw) = custom.get(name) {
                let trimmed = raw.trim();
                if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("unbound")
                {
                    return 0;
                }
                if let Some(vk) = trimmed.split(',').find_map(|part| parse_vk(part.trim())) {
                    return vk;
                }
            }
        }
        default
    };

    let opt_keys = |names: &[&str]| -> Vec<u8> {
        for &name in names {
            if let Some(raw) = custom.get(name) {
                let trimmed = raw.trim();
                if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("unbound")
                {
                    return Vec::new();
                }
                let parsed: Vec<u8> = trimmed
                    .split(',')
                    .filter_map(|part| parse_vk(part.trim()))
                    .filter(|&vk| vk != 0)
                    .collect();
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
        Vec::new()
    };

    let keyboard_driving = custom
        .get("keyboard_driving")
        .map(|v| {
            let t = v.trim();
            !(t == "0" || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("off"))
        })
        .unwrap_or_else(|| {
            kn_core::env_var("KN_KEYBOARD_DRIVING")
                .map_or(true, |v| {
                    let t = v.trim();
                    !(t == "0" || t.eq_ignore_ascii_case("false") || t.eq_ignore_ascii_case("off"))
                })
        });

    let classic_flight = custom
        .get("flight_preset")
        .or_else(|| custom.get("flight_controls"))
        .is_some_and(|v| {
            let t = v.trim();
            t.eq_ignore_ascii_case("classic") || t.eq_ignore_ascii_case("classic_pc")
        })
        || kn_core::env_var("KN_FLIGHT_CONTROLS").is_ok_and(|v| {
            let t = v.trim();
            t.eq_ignore_ascii_case("classic") || t.eq_ignore_ascii_case("classic_pc")
        });
    let preset_flight = if classic_flight {
        FlightBinds::classic_pc()
    } else {
        FlightBinds::default()
    };
    let flight_field = |names: &[&str], fallback: Vec<u8>| -> Vec<u8> {
        for &name in names {
            if let Some(raw) = custom.get(name) {
                let trimmed = raw.trim();
                if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("unbound")
                {
                    return Vec::new();
                }
                let parsed: Vec<u8> = trimmed
                    .split(',')
                    .filter_map(|part| parse_vk(part.trim()))
                    .filter(|&vk| vk != 0)
                    .collect();
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
        fallback
    };

    Bindings {
        buttons,
        left_trigger_vk: single_key(&["lt", "aim_key"], b'Z'),
        right_trigger_vk: single_key(&["rt", "shoot_key"], 0x01),
        move_up: single_key(&["moveup", "move_up"], b'W'),
        move_down: single_key(&["movedown", "move_down"], b'S'),
        move_left: single_key(&["moveleft", "move_left"], b'A'),
        move_right: single_key(&["moveright", "move_right"], b'D'),
        keyboard_driving,
        handbrake_vk: single_key(&["handbrake"], 0x20),
        horn_vks: opt_keys(&["horn"]),
        radio_vks: opt_keys(&["radio_wheel", "radiowheel", "radio"]),
        headlights_vks: opt_keys(&["headlights"]),
        flight: FlightBinds {
            throttle_up: flight_field(
                &["flight_throttle_up", "flightthrottleup"],
                preset_flight.throttle_up,
            ),
            throttle_down: flight_field(
                &["flight_throttle_down", "flightthrottledown"],
                preset_flight.throttle_down,
            ),
            yaw_left: flight_field(
                &["flight_yaw_left", "flightyawleft"],
                preset_flight.yaw_left,
            ),
            yaw_right: flight_field(
                &["flight_yaw_right", "flightyawright"],
                preset_flight.yaw_right,
            ),
            pitch_down: flight_field(
                &["flight_pitch_down", "flightpitchdown"],
                preset_flight.pitch_down,
            ),
            pitch_up: flight_field(
                &["flight_pitch_up", "flightpitchup"],
                preset_flight.pitch_up,
            ),
            roll_left: flight_field(
                &["flight_roll_left", "flightrollleft"],
                preset_flight.roll_left,
            ),
            roll_right: flight_field(
                &["flight_roll_right", "flightrollright"],
                preset_flight.roll_right,
            ),
            fire: flight_field(&["flight_fire", "flightfire"], preset_flight.fire),
            gear: flight_field(&["flight_gear", "flightgear"], preset_flight.gear),
        },
    }
}

pub(super) fn configured_buttons() -> &'static [(u8, u32)] {
    &load_config().buttons
}

pub(super) fn configured_horn_keys() -> Vec<u8> {
    legacy_horn_keys(load_config())
}

fn legacy_horn_keys(cfg: &Bindings) -> Vec<u8> {
    let explicit = cfg.horn_vks.iter().copied();
    let stick = cfg.buttons.iter().filter_map(|&(vk, button)| {
        (button == LEFT_STICK && !is_lean_key(vk)).then_some(vk)
    });
    explicit.chain(stick).filter(|&key| {
        !cfg.buttons.iter().any(|&(vk, bit)| bit == LEFT_SHOULDER && same_vk(key, vk))
    }).collect()
}

pub(super) fn configured_vehicle_and_flight_binds() -> (Vec<u8>, Vec<u8>, Vec<u8>, FlightBinds) {
    let cfg = load_config();
    (
        cfg.horn_vks.clone(),
        cfg.radio_vks.clone(),
        cfg.headlights_vks.clone(),
        cfg.flight.clone(),
    )
}

pub fn sensitivity() -> f32 {
    let _ = load_config();
    f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.01)
}

pub fn set_sensitivity(v: f32) {
    let _ = load_config();
    let clamped = v.clamp(0.05, 5.0);
    SENS_BITS.store(clamped.to_bits(), Ordering::Release);
    save_control_setting("sensitivity", &format!("{clamped:.2}"));
}

/// Relative to ordinary mouse look. This is never baked into the global
/// sensitivity, even if a button-up is lost when leaving the window.
pub fn aim_sensitivity() -> f32 {
    let _ = load_config();
    f32::from_bits(AIM_SENS_BITS.load(Ordering::Acquire))
}

pub fn set_aim_sensitivity(value: f32) {
    let _ = load_config();
    let gain = aim_gain(Some(value));
    AIM_SENS_BITS.store(gain.to_bits(), Ordering::Release);
    save_control_setting("aim_sensitivity", &format!("{gain:.2}"));
    tracing::info!(aim_sensitivity = gain, "mouse: on-foot right-click sensitivity changed");
}

pub fn invert_y() -> bool {
    let _ = load_config();
    INVERT_Y.load(Ordering::Relaxed)
}

pub fn set_invert_y(on: bool) {
    let _ = load_config();
    INVERT_Y.store(on, Ordering::Release);
    super::mnk::set_mouse_invert_y(on);
    save_control_setting("invert_y", if on { "1" } else { "0" });
}

pub fn wheel_invert() -> bool {
    let _ = load_config();
    WHEEL_INVERT.load(Ordering::Relaxed)
}

pub fn set_wheel_invert(on: bool) {
    let _ = load_config();
    WHEEL_INVERT.store(on, Ordering::Release);
    save_control_setting("wheel_invert", if on { "1" } else { "0" });
}

pub fn keyboard_driving_wanted() -> bool {
    let _ = load_config();
    KEYBOARD_DRIVING_WANTED.load(Ordering::Relaxed)
}

pub fn set_keyboard_driving(on: bool) {
    let _ = load_config();
    KEYBOARD_DRIVING_WANTED.store(on, Ordering::Release);
    crate::vehicle::set_keyboard_driving(on);
    save_control_setting("keyboard_driving", if on { "1" } else { "0" });
}

pub fn vehicle_auto_center_mode() -> AutoCenterMode {
    let _ = load_config();
    AutoCenterMode::from_u8(VEHICLE_AUTO_CENTER_MODE.load(Ordering::Relaxed))
}

pub(super) fn sync_auto_center_mode(mode: AutoCenterMode) {
    VEHICLE_AUTO_CENTER_MODE.store(mode as u8, Ordering::Release);
}

pub fn set_vehicle_auto_center_mode(mode: AutoCenterMode) {
    let _ = load_config();
    VEHICLE_AUTO_CENTER_MODE.store(mode as u8, Ordering::Release);
    crate::vehicle::set_auto_center_mode(mode);
    save_control_setting("vehicle_auto_center", mode.as_str());
}

pub fn vehicle_auto_center_delay() -> f32 {
    let _ = load_config();
    f32::from_bits(AUTO_CENTER_DELAY_BITS.load(Ordering::Relaxed))
        .clamp(MIN_AUTO_CENTER_DELAY, MAX_AUTO_CENTER_DELAY)
}

pub fn set_vehicle_auto_center_delay(seconds: f32) {
    let _ = load_config();
    let clamped = seconds.clamp(MIN_AUTO_CENTER_DELAY, MAX_AUTO_CENTER_DELAY);
    AUTO_CENTER_DELAY_BITS.store(clamped.to_bits(), Ordering::Release);
    crate::vehicle::set_auto_center_delay(clamped);
    save_control_setting("vehicle_auto_center_delay", &format!("{clamped:.1}"));
}

pub fn scroll_scope_zoom() -> bool {
    let _ = load_config();
    SCROLL_SCOPE_ZOOM.load(Ordering::Relaxed)
}

pub fn set_scroll_scope_zoom(on: bool) {
    let _ = load_config();
    SCROLL_SCOPE_ZOOM.store(on, Ordering::Release);
    if !on
        && let Ok(mut z) = SCOPE_ZOOM.lock()
    {
        z.reset();
    }
    save_control_setting("scroll_scope_zoom", if on { "1" } else { "0" });
}

pub fn scope_sensitivity() -> f32 {
    let _ = load_config();
    f32::from_bits(SCOPE_SENS_BITS.load(Ordering::Relaxed)).clamp(MIN_SCOPE_SENS, MAX_SCOPE_SENS)
}

pub fn set_scope_sensitivity(v: f32) {
    let _ = load_config();
    let clamped = v.clamp(MIN_SCOPE_SENS, MAX_SCOPE_SENS);
    SCOPE_SENS_BITS.store(clamped.to_bits(), Ordering::Release);
    save_control_setting("scope_sensitivity", &format!("{clamped:.2}"));
}

pub fn smooth_steering_ms() -> Option<f32> {
    let _ = load_config();
    let ms = f32::from_bits(SMOOTH_STEER_MS_BITS.load(Ordering::Relaxed));
    (ms.is_finite() && ms > 0.0).then(|| ms.clamp(MIN_SMOOTH_STEER_MS, MAX_SMOOTH_STEER_MS))
}

pub fn smooth_steering_enabled() -> bool {
    smooth_steering_ms().is_some()
}

pub fn smooth_steering_env_locked() -> bool {
    let _ = load_config();
    SMOOTH_STEER_ENV_LOCKED.load(Ordering::Relaxed)
}

pub fn set_smooth_steering(on: bool) {
    let _ = load_config();
    if SMOOTH_STEER_ENV_LOCKED.load(Ordering::Relaxed) {
        return;
    }
    let ms = if on { DEFAULT_SMOOTH_STEER_MS } else { 0.0 };
    SMOOTH_STEER_MS_BITS.store(ms.to_bits(), Ordering::Release);
    if !on
        && let Ok(mut f) = STEER_FILTER.lock()
    {
        f.reset();
    }
    save_control_setting("smooth_steering", if on { "1" } else { "0" });
}

pub fn wheel_phone_back_enabled() -> bool {
    let _ = load_config();
    WHEEL_PHONE_BACK.load(Ordering::Relaxed)
}

#[cfg(windows)]
pub(super) fn client_norm(
    hwnd: windows_sys::Win32::Foundation::HWND,
    lparam: isize,
) -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    if hwnd.is_null() {
        return None;
    }
    let mut rc = RECT::default();
    // SAFETY: plain client-rect query on a non-null HWND.
    if unsafe { GetClientRect(hwnd, &mut rc) } == 0 {
        return None;
    }
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w <= 0 || h <= 0 {
        return None;
    }
    let x = i32::from((lparam & 0xFFFF) as i16);
    let y = i32::from(((lparam >> 16) & 0xFFFF) as i16);
    Some((
        (x as f32 / w as f32).clamp(0.0, 1.0),
        (y as f32 / h as f32).clamp(0.0, 1.0),
    ))
}

pub fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

pub(super) fn wheel_pending() -> bool {
    WHEEL_ACCUM.load(Ordering::Relaxed) != 0
}

pub(super) fn swallow_selectors() {
    let held = MOUSE_BUTTONS.load(Ordering::Relaxed);
    F10_SWALLOW_MB.fetch_or(held & (MB_LEFT | MB_RIGHT), Ordering::Relaxed);
}

pub(super) fn f5_available() -> bool {
    !claims_pressure_key(load_config())
}

fn claims_pressure_key(b: &Bindings) -> bool {
    use super::pressure::F5;
    [b.left_trigger_vk, b.right_trigger_vk, b.move_up, b.move_down, b.move_left, b.move_right,
        b.handbrake_vk].contains(&F5)
        || b.buttons.iter().any(|&(k, _)| k == F5)
        || b.horn_vks.contains(&F5)
        || b.radio_vks.contains(&F5)
        || b.headlights_vks.contains(&F5)
        || b.flight.claims(F5)
}

#[cfg(windows)]
pub fn register_raw_mouse(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    if !mnk_enabled() || REGISTERED.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = load_config();
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01, // HID_USAGE_PAGE_GENERIC
        usUsage: 0x02,     // HID_USAGE_GENERIC_MOUSE
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    let ok = unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) };
    if ok == 0 {
        tracing::warn!("mouse: RegisterRawInputDevices failed");
    } else {
        tracing::info!("mouse: Raw Input registered for KB+M camera control");
    }
}

#[cfg(windows)]
pub fn set_capture(hwnd: windows_sys::Win32::Foundation::HWND, capture: bool) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect, ShowCursor};
    let prev = CAPTURED.swap(capture, Ordering::Relaxed);
    if prev == capture {
        return;
    }
    if capture {
        if !hwnd.is_null() {
            unsafe {
                let mut rc = RECT::default();
                if GetClientRect(hwnd, &mut rc) != 0 {
                    let mut tl = windows_sys::Win32::Foundation::POINT { x: rc.left, y: rc.top };
                    let mut br = windows_sys::Win32::Foundation::POINT { x: rc.right, y: rc.bottom };
                    ClientToScreen(hwnd, &mut tl);
                    ClientToScreen(hwnd, &mut br);
                    let clip = RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y };
                    ClipCursor(&clip);
                }
                while ShowCursor(0) >= 0 {}
            }
        }
        tracing::debug!("mouse: captured for camera look");
    } else {
        if !hwnd.is_null() {
            unsafe {
                ClipCursor(std::ptr::null());
                while ShowCursor(1) < 0 {}
            }
        }
        super::pressure::suspend();
        MOUSE_BUTTONS.store(0, Ordering::Relaxed);
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
        if let Ok(mut f) = LOOK_FILTER.lock() {
            f.vx = 0.0;
            f.vy = 0.0;
            f.last = None;
            f.last_motion = None;
        }
        tracing::debug!("mouse: released");
    }
}

#[cfg(windows)]
pub fn handle_window_message(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> bool {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    if !mnk_enabled() {
        return false;
    }
    if !REGISTERED.load(Ordering::Relaxed) {
        register_raw_mouse(hwnd);
    }

    let menu_open = crate::settings::is_open();
    if menu_open && matches!(message, wm::WM_CANCELMODE | wm::WM_KILLFOCUS | wm::WM_CAPTURECHANGED | wm::WM_SIZE) {
        crate::settings::on_mouse_release(None);
    }
    let map_open = !menu_open && mousehook::is_map_active();
    let release_ui = menu_open || (map_open && !crate::mapmouse::wheel_only());
    if release_ui {
        if CAPTURED.load(Ordering::Relaxed) {
            set_capture(hwnd, false);
            MENU_CAPTURE.store(MENU_CAP_OPEN, Ordering::Relaxed);
        } else if MENU_CAPTURE.load(Ordering::Relaxed) == MENU_CAP_F10_PENDING {
            MENU_CAPTURE.store(MENU_CAP_OPEN, Ordering::Relaxed);
        }
    } else if MENU_CAPTURE.load(Ordering::Relaxed) == MENU_CAP_OPEN
        && matches!(message, wm::WM_MOUSEMOVE | wm::WM_INPUT)
    {
        MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
        set_capture(hwnd, true);
    }
    if !menu_open {
        crate::mapmouse::on_message(hwnd, message, wparam, lparam);
    }

    match message {
        wm::WM_KILLFOCUS => {
            MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
            crate::mapmouse::on_focus_lost();
            set_capture(hwnd, false);
            false
        }
        wm::WM_ACTIVATE => {
            if (wparam & 0xFFFF) == 0 {
                MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
                crate::mapmouse::on_focus_lost();
                set_capture(hwnd, false);
            }
            false
        }
        wm::WM_MOUSEMOVE => {
            if menu_open
                && let Some((nx, ny)) = client_norm(hwnd, lparam)
            {
                crate::settings::on_mouse_motion(nx, ny, wparam & 1 != 0);
                return true;
            }
            false
        }
        wm::WM_LBUTTONDOWN => {
            if menu_open {
                if let Some((nx, ny)) = client_norm(hwnd, lparam) {
                    crate::settings::on_mouse_click(nx, ny);
                    if !crate::settings::is_open() {
                        F10_SWALLOW_MB.fetch_or(MB_LEFT, Ordering::Relaxed);
                    }
                    return true;
                }
                return false;
            }
            if !CAPTURED.load(Ordering::Relaxed)
                && !(map_open && !crate::mapmouse::wheel_only())
                && (controls_mode() == ControlsMode::Mnk
                    || !super::HOST_PAD_USED.load(Ordering::Relaxed))
            {
                MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
                set_capture(hwnd, true);
                return true;
            }
            MOUSE_BUTTONS.fetch_or(MB_LEFT, Ordering::Relaxed);
            super::pressure::active()
        }
        wm::WM_LBUTTONUP => {
            if menu_open {
                crate::settings::on_mouse_release(client_norm(hwnd, lparam).map(|p| p.0));
            }
            MOUSE_BUTTONS.fetch_and(!MB_LEFT, Ordering::Relaxed);
            F10_SWALLOW_MB.fetch_and(!MB_LEFT, Ordering::Relaxed);
            menu_open || super::pressure::active()
        }
        wm::WM_RBUTTONDOWN => {
            if menu_open {
                crate::settings::on_mouse_right_click();
                if !crate::settings::is_open() {
                    F10_SWALLOW_MB.fetch_or(MB_RIGHT, Ordering::Relaxed);
                }
                return true;
            }
            MOUSE_BUTTONS.fetch_or(MB_RIGHT, Ordering::Relaxed);
            super::pressure::active()
        }
        wm::WM_RBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_RIGHT, Ordering::Relaxed);
            F10_SWALLOW_MB.fetch_and(!MB_RIGHT, Ordering::Relaxed);
            menu_open || super::pressure::active()
        }
        wm::WM_MBUTTONDOWN => {
            if menu_open {
                return true;
            }
            MOUSE_BUTTONS.fetch_or(MB_MIDDLE, Ordering::Relaxed);
            false
        }
        wm::WM_MBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_MIDDLE, Ordering::Relaxed);
            menu_open
        }
        wm::WM_XBUTTONDOWN => {
            if menu_open {
                return true;
            }
            let hi = (wparam >> 16) as u16;
            if hi == 1 {
                MOUSE_BUTTONS.fetch_or(MB_X1, Ordering::Relaxed);
            } else if hi == 2 {
                MOUSE_BUTTONS.fetch_or(MB_X2, Ordering::Relaxed);
            }
            false
        }
        wm::WM_XBUTTONUP => {
            let hi = (wparam >> 16) as u16;
            if hi == 1 {
                MOUSE_BUTTONS.fetch_and(!MB_X1, Ordering::Relaxed);
            } else if hi == 2 {
                MOUSE_BUTTONS.fetch_and(!MB_X2, Ordering::Relaxed);
            }
            menu_open
        }
        wm::WM_MOUSEWHEEL => {
            if menu_open {
                let delta = ((wparam >> 16) as u16) as i16;
                crate::settings::on_mouse_wheel(i32::from(delta));
                return true;
            }
            if map_open && crate::mapmouse::enabled() {
                return true;
            }
            if CAPTURED.load(Ordering::Relaxed) {
                let delta = ((wparam >> 16) as u16) as i16;
                if super::pressure::wheel(wparam) {
                    return true;
                }
                let signed = if WHEEL_INVERT.load(Ordering::Relaxed) {
                    -i32::from(delta)
                } else {
                    i32::from(delta)
                };
                WHEEL_ACCUM.fetch_add(signed, Ordering::Relaxed);
            }
            false
        }
        wm::WM_SYSKEYDOWN => {
            // On Windows, F10 delivers WM_SYSKEYDOWN rather than WM_KEYDOWN.
            // Release capture when opening the menu and mark it to re-capture on close.
            if wparam == 0x79 /* VK_F10 */ && CAPTURED.load(Ordering::Relaxed) && !menu_open {
                set_capture(hwnd, false);
                MENU_CAPTURE.store(MENU_CAP_F10_PENDING, Ordering::Relaxed);
            }
            false
        }
        wm::WM_KEYDOWN => {
            // F10 releases mouse capture cleanly (and re-captures on close)
            if wparam == 0x79 /* VK_F10 */ && CAPTURED.load(Ordering::Relaxed) && !menu_open {
                set_capture(hwnd, false);
                MENU_CAPTURE.store(MENU_CAP_F10_PENDING, Ordering::Relaxed);
            }
            false
        }
        wm::WM_INPUT => {
            if !CAPTURED.load(Ordering::Relaxed) {
                return false;
            }
            let mut raw = std::mem::MaybeUninit::<RAWINPUT>::zeroed();
            let mut size = size_of::<RAWINPUT>() as u32;
            let got = unsafe {
                GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_INPUT,
                    raw.as_mut_ptr().cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if got != u32::MAX {
                let raw = unsafe { raw.assume_init() };
                if raw.header.dwType == RIM_TYPEMOUSE as u32 {
                    let m = unsafe { raw.data.mouse };
                    if (m.usFlags & 1) == 0 {
                        // Relative motion
                        RAW_DX.fetch_add(m.lLastX, Ordering::Relaxed);
                        RAW_DY.fetch_add(m.lLastY, Ordering::Relaxed);
                        PROMPT_DX.fetch_add(m.lLastX, Ordering::Relaxed);
                        PROMPT_DY.fetch_add(m.lLastY, Ordering::Relaxed);
                    }
                }
            }
            false
        }
        _ => false,
    }
}

struct LookFilter {
    vx: f32,
    vy: f32,
    last: Option<Instant>,
    last_motion: Option<Instant>,
}

static LOOK_FILTER: Mutex<LookFilter> = Mutex::new(LookFilter {
    vx: 0.0,
    vy: 0.0,
    last: None,
    last_motion: None,
});

/// Converts raw mouse counts into a responsive right-stick vector using Darner's
/// velocity-filtered radial deadzone-clear curve (`0.24 + 0.76 * len.min(1.0)`).
/// Clearing the game's ~0.24 right-stick deadzone radially preserves exact aim
/// direction while keeping slow and fast mouse sweeps responsive (Issues #11, #30).
fn smooth_mouse_stick(dx: f32, dy: f32, sens: f32, invert_y: bool) -> (f32, f32) {
    let now = Instant::now();
    let (vx, vy) = {
        let mut f = LOOK_FILTER.lock().unwrap_or_else(|e| e.into_inner());
        let dt = f
            .last
            .replace(now)
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(0.004)
            .clamp(0.001, 0.05);
        if dx != 0.0 || dy != 0.0 {
            f.last_motion = Some(now);
        }
        if f.last_motion
            .is_none_or(|t| now.duration_since(t).as_millis() >= 40)
        {
            f.vx = 0.0;
            f.vy = 0.0;
            return (0.0, 0.0);
        }
        // Exponential smoothing (~20 ms tau, matching Darner's mnk.rs)
        let weight = 1.0 - (-dt / 0.020).exp();
        // Scale so `sensitivity = 1.0` maps ~800 counts/sec to full stick deflection
        // (responsive PC-like feel; scales linearly with `sensitivity` in controls.ini).
        let scale = sens * 0.00125 / dt;
        let y_sign = if invert_y { 1.0 } else { -1.0 };
        let target_x = dx * scale;
        let target_y = dy * y_sign * scale;
        f.vx += weight * (target_x - f.vx);
        f.vy += weight * (target_y - f.vy);
        (f.vx, f.vy)
    };

    let length = vx.hypot(vy);
    if length <= 0.001 {
        return (0.0, 0.0);
    }
    // Darner radial deadzone clear (0.24 floor, linear to 1.0) preserving exact angle.
    let gain = (0.24 + 0.76 * length.min(1.0)) / length;
    ((vx * gain).clamp(-1.0, 1.0), (vy * gain).clamp(-1.0, 1.0))
}

fn bound_vk_held(keys: &[KeyState], mb: u32, vk: u8) -> bool {
    match vk {
        0x01 => mb & MB_LEFT != 0,
        0x02 => mb & MB_RIGHT != 0,
        0x04 => mb & MB_MIDDLE != 0,
        0x05 => mb & MB_X1 != 0,
        0x06 => mb & MB_X2 != 0,
        0 => false,
        _ => key_held(keys, vk),
    }
}

fn is_mouse_vk(vk: u8) -> bool {
    matches!(vk, 0x01 | 0x02 | 0x04 | 0x05 | 0x06)
}

fn is_shift_vk(vk: u8) -> bool {
    matches!(vk, 0x10 | 0xA0 | 0xA1)
}

fn same_vk(a: u8, b: u8) -> bool {
    a != 0
        && (a == b
            || matches!(
                (a, b),
                (0x10, 0xA0 | 0xA1)
                    | (0xA0 | 0xA1, 0x10)
                    | (0x11, 0xA2 | 0xA3)
                    | (0xA2 | 0xA3, 0x11)
                    | (0x12, 0xA4 | 0xA5)
                    | (0xA4 | 0xA5, 0x12)
            ))
}

fn any_bound_vk_held(keys: &[KeyState], mb: u32, vks: &[u8]) -> bool {
    vks.iter().any(|&vk| bound_vk_held(keys, mb, vk))
}

fn normalize_unit_circle(x: f32, y: f32) -> (f32, f32) {
    let len_sq = x * x + y * y;
    if len_sq > 1.0 {
        let inv = len_sq.sqrt().recip();
        (x * inv, y * inv)
    } else {
        (x, y)
    }
}

/// Shift / Ctrl (either side): the lean keys at the wheel.
pub(super) fn is_lean_key(vk: u8) -> bool {
    matches!(vk, 0x10 | 0x11 | 0xA0..=0xA3)
}

/// The generic key (Shift 0x10 / Ctrl 0x11) of a lean key, either side.
pub(super) fn lean_side(vk: u8) -> u8 {
    match vk {
        0x10 | 0xA0 | 0xA1 => 0x10,
        _ => 0x11,
    }
}

/// Determines which lean side (`(shift_b, ctrl_b)`) acts as `B` (phone back /
/// put-away) while the phone is open at the wheel (#4559):
/// - Any lean side explicitly bound to `B` (Classic PC: `Ctrl -> B`) acts as `B`.
/// - When neither lean key is explicitly bound to `B` (default `Ctrl -> RS`,
///   `B -> X, Backspace`) and `Ctrl` is not bound to another non-stick button,
///   `Ctrl` also acts as `B` while the phone is open so pressing `Ctrl` puts the
///   phone away at the wheel out of the box.
pub(super) fn wheel_phone_lean_b_sides(buttons_list: &[(u8, u32)]) -> (bool, bool) {
    let explicit_b = |side: u8| {
        buttons_list
            .iter()
            .any(|&(vk, bit)| bit == B && is_lean_key(vk) && lean_side(vk) == side)
    };
    let ctrl_other_action = buttons_list.iter().any(|&(vk, bit)| {
        is_lean_key(vk)
            && lean_side(vk) == 0x11
            && (bit & !(LEFT_STICK | RIGHT_STICK | B)) != 0
    });
    let shift_b = explicit_b(0x10);
    let ctrl_b = explicit_b(0x11) || (!shift_b && !ctrl_other_action);
    (shift_b, ctrl_b)
}

/// How long after the last phone input (D-pad, A or B) the phone counts as open
/// at the wheel. Past it a lean key leans again, as before.
pub(super) const WHEEL_PHONE_IDLE: std::time::Duration = std::time::Duration::from_secs(8);

/// Tracks whether the phone is likely open at the wheel: pressing D-pad Up at
/// the wheel opens it, phone input (D-pad, A, B) keeps it open, and
/// [`WHEEL_PHONE_IDLE`] without any — or leaving the wheel — closes it (#4559).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WheelPhone {
    up_was_held: bool,
    last_input: Option<Instant>,
}

impl WheelPhone {
    pub(super) const fn new() -> Self {
        Self {
            up_was_held: false,
            last_input: None,
        }
    }

    pub(super) fn step(
        &mut self,
        now: Instant,
        at_wheel: bool,
        up_held: bool,
        phone_input: bool,
    ) -> bool {
        if !at_wheel {
            *self = Self::new();
            return false;
        }
        if up_held && !self.up_was_held {
            self.last_input = Some(now);
        }
        self.up_was_held = up_held;
        match self.last_input {
            Some(t) if now.duration_since(t) < WHEEL_PHONE_IDLE => {
                if phone_input {
                    self.last_input = Some(now);
                }
                true
            }
            _ => {
                self.last_input = None;
                false
            }
        }
    }
}

static WHEEL_PHONE: Mutex<WheelPhone> = Mutex::new(WheelPhone::new());

fn apply_wheel_phone_back(
    cfg: &Bindings,
    keys: &[KeyState],
    phone_open: bool,
    buttons: &mut u32,
    left_y: &mut f32,
) {
    if !phone_open {
        return;
    }
    let (shift_b, ctrl_b) = wheel_phone_lean_b_sides(&cfg.buttons);
    let (shift, ctrl) = (key_held(keys, 0x10), key_held(keys, 0x11));
    if (shift_b && shift) || (ctrl_b && ctrl) {
        *buttons |= B;
    }
    let lean = |held: bool, is_b: bool| if held && !is_b { 1.0 } else { 0.0 };
    *left_y = lean(shift, shift_b) - lean(ctrl, ctrl_b);
}

/// The phone inputs that keep [`WheelPhone`] open: keys bound to the D-pad,
/// A or B (plus the active phone-back lean key), not counting the handbrake (A)
/// or radio (D-pad Left) keys.
fn phone_input_held(cfg: &Bindings, keys: &[KeyState], mb: u32) -> bool {
    let (shift_b, ctrl_b) = wheel_phone_lean_b_sides(&cfg.buttons);
    let lean_b_held = (shift_b && key_held(keys, 0x10)) || (ctrl_b && key_held(keys, 0x11));
    lean_b_held
        || cfg.buttons.iter().any(|&(vk, bit)| {
            bit & (UP | DOWN | LEFT | RIGHT | A | B) != 0
                && !same_vk(vk, cfg.handbrake_vk)
                && !cfg.radio_vks.iter().any(|&r| same_vk(r, vk))
                && bound_vk_held(keys, mb, vk)
        })
}

/// A key (or mouse button) bound to LB, the weapon / item wheel, is held.
fn lb_key_held(cfg: &Bindings, keys: &[KeyState], mb: u32) -> bool {
    cfg.buttons
        .iter()
        .any(|&(vk, bit)| bit == LEFT_SHOULDER && bound_vk_held(keys, mb, vk))
}

fn eval_buttons(
    cfg: &Bindings,
    keys: &[KeyState],
    mb: u32,
    driving: bool,
    cinematic: bool,
    flying: bool,
    moving: bool,
) -> u32 {
    // The caller already used the current F10 switch. The parsed INI is
    // only its initial value; checking it here would undo a live toggle.
    let driving_active = driving;
    // Horn / radio / headlights keys act only at the wheel; while the weapon / item
    // wheel key (LB, Tab) is held they keep their on-foot action so Tab + Q (RB)
    // switches item-wheel panels on a bike or in a car as it does on foot.
    let vehicle_extras_active = driving_active && !lb_key_held(cfg, keys, mb);
    // In Cinematic Camera and other non-gameplay vehicle cameras (body / mod shop
    // menus), Shift / Ctrl and Space yield back to their normal bindings so Classic
    // PC Ctrl is B (back / exit) and Space toggles Auto-Drive (#3227, #3449).
    let lean_active = driving_active && !cinematic;
    let handbrake_active = lean_active && cfg.handbrake_vk != 0;
    let driving_claimed = |vk: u8| -> bool {
        (vehicle_extras_active
            && (cfg.horn_vks.iter().any(|&v| same_vk(v, vk))
                || cfg.radio_vks.iter().any(|&v| same_vk(v, vk))
                || cfg.headlights_vks.iter().any(|&v| same_vk(v, vk))))
            || (handbrake_active && same_vk(cfg.handbrake_vk, vk))
    };
    let flight_claimed = |vk: u8| -> bool { flying && cfg.flight.claims(vk) };

    let mut deferred_shift = false;
    let mut buttons = cfg
        .buttons
        .iter()
        .filter(|&&(vk, _)| {
            bound_vk_held(keys, mb, vk)
                && !driving_claimed(vk)
                && !flight_claimed(vk)
                && !(lean_active && is_lean_key(vk))
        })
        .fold(0u32, |all, &(vk, bit)| {
            if !driving_active && bit == LEFT_STICK && is_shift_vk(vk) && !moving {
                deferred_shift = true;
                all
            } else {
                all | bit
            }
        });
    buttons = super::resolve_stick_chord(buttons, deferred_shift && !driving && !flying);

    if vehicle_extras_active {
        if any_bound_vk_held(keys, mb, &cfg.horn_vks) {
            buttons |= LEFT_STICK;
        }
        if any_bound_vk_held(keys, mb, &cfg.radio_vks) {
            buttons |= LEFT;
        }
        if any_bound_vk_held(keys, mb, &cfg.headlights_vks) {
            buttons |= X;
        }
    }
    if handbrake_active && bound_vk_held(keys, mb, cfg.handbrake_vk) {
        buttons |= A;
    }

    let mouse_claimed = |vk: u8| {
        cfg.buttons.iter().any(|&(b, _)| b == vk)
            || cfg.left_trigger_vk == vk
            || cfg.right_trigger_vk == vk
            || driving_claimed(vk)
            || flight_claimed(vk)
    };
    if mb & MB_MIDDLE != 0 && !mouse_claimed(0x04) {
        buttons |= RIGHT_STICK;
    }
    if mb & MB_X1 != 0 && !mouse_claimed(0x05) {
        buttons |= LEFT_SHOULDER;
    }
    if mb & MB_X2 != 0 && !mouse_claimed(0x06) {
        buttons |= RIGHT_SHOULDER;
    }
    buttons
}

/// The pilot's-seat keys on the pad the game's aircraft read (RT / LT throttle
/// or climb / descend, X / B yaw, the left stick pitch and roll, RB fire, L3
/// the landing gear). Move keys that are not flight keys still move the left
/// stick; LMB / RMB stay RT / LT unless claimed by a flight binding.
#[allow(clippy::too_many_arguments)]
fn apply_flight_overrides(
    cfg: &Bindings,
    keys: &[KeyState],
    mb: u32,
    buttons: &mut u32,
    left_trigger: &mut f32,
    right_trigger: &mut f32,
    left_x: &mut f32,
    left_y: &mut f32,
) {
    let f = &cfg.flight;
    if any_bound_vk_held(keys, mb, &f.throttle_up) {
        *right_trigger = 1.0;
    }
    if any_bound_vk_held(keys, mb, &f.throttle_down) {
        *left_trigger = 1.0;
    }
    if any_bound_vk_held(keys, mb, &f.yaw_left) {
        *buttons |= X;
    }
    if any_bound_vk_held(keys, mb, &f.yaw_right) {
        *buttons |= B;
    }
    if any_bound_vk_held(keys, mb, &f.fire) {
        *buttons |= RIGHT_SHOULDER;
    }
    if any_bound_vk_held(keys, mb, &f.gear) {
        *buttons |= LEFT_STICK;
    }
    let axis = |pos: &[u8], neg: &[u8]| -> Option<f32> {
        let p = any_bound_vk_held(keys, mb, pos);
        let n = any_bound_vk_held(keys, mb, neg);
        (p || n).then(|| f32::from(u8::from(p)) - f32::from(u8::from(n)))
    };
    if let Some(roll) = axis(&f.roll_right, &f.roll_left) {
        *left_x = roll;
    }
    if let Some(pitch) = axis(&f.pitch_down, &f.pitch_up) {
        *left_y = pitch;
    }
    (*left_x, *left_y) = normalize_unit_circle(*left_x, *left_y);
}

/// Evaluates a trigger (`LT` or `RT`) from its configured bind and its hard
/// mouse-button fallback (`MB_RIGHT` / `MB_LEFT`). Rebinding the trigger to a
/// mouse button frees the hard mouse button; in the pilot's seat, any key or
/// mouse button claimed by `flight` (e.g. `flight_fire = Mouse1`) is suppressed
/// here so it does not bleed into throttle/brake.
fn trigger_for_seat(
    keys: &[KeyState],
    mb: u32,
    vk: u8,
    hard_bit: u32,
    hard_vk: u8,
    flying: bool,
    flight: &FlightBinds,
) -> f32 {
    if !(flying && flight.claims(vk)) && bound_vk_held(keys, mb, vk) {
        1.0
    } else if !is_mouse_vk(vk) && !(flying && flight.claims(hard_vk)) && mb & hard_bit != 0 {
        1.0
    } else {
        0.0
    }
}

/// Keyboard arrow-style fallback for the right stick (`I/J/K/L`), normalized
/// to the unit circle. While flying, any of `I/J/K/L` claimed by a pilot-seat
/// flight bind (e.g. `flight_pitch_down = I`) is excluded so aircraft controls
/// do not spin the camera.
fn ijkl_right_stick(keys: &[KeyState], flying: bool, flight: &FlightBinds) -> (f32, f32) {
    let axis = |vk: u8| -> f32 {
        if !(flying && flight.claims(vk)) && key_held(keys, vk) {
            1.0
        } else {
            0.0
        }
    };
    normalize_unit_circle(axis(b'L') - axis(b'J'), axis(b'I') - axis(b'K'))
}

#[cfg(test)]
fn move_and_buttons(cfg: &Bindings, keys: &[KeyState], mb: u32) -> (u32, f32, f32) {
    move_and_buttons_for_seat(cfg, keys, mb, false, false, false)
}

fn apply_drive_triggers(cfg: &Bindings, keys: &[KeyState], brake: &mut f32, gas: &mut f32) {
    if cfg.move_up != 0 && key_held(keys, cfg.move_up) {
        *gas = 1.0;
    }
    if cfg.move_down != 0 && key_held(keys, cfg.move_down) {
        *brake = 1.0;
    }
}

fn move_and_buttons_for_seat(
    cfg: &Bindings,
    keys: &[KeyState],
    mb: u32,
    driving: bool,
    cinematic: bool,
    flying: bool,
) -> (u32, f32, f32) {
    let on = |vk: u8| -> f32 {
        if vk != 0 && !(flying && cfg.flight.claims(vk)) && key_held(keys, vk) {
            1.0
        } else {
            0.0
        }
    };
    let left_x = on(cfg.move_right) - on(cfg.move_left);
    let left_y = if !driving {
        on(cfg.move_up) - on(cfg.move_down)
    } else if cinematic {
        0.0
    } else {
        on(0x10) - on(0x11)
    };
    let moving = left_x != 0.0 || left_y != 0.0;
    let buttons = eval_buttons(cfg, keys, mb, driving, cinematic, flying, moving);
    (buttons, left_x, left_y)
}

static SCOPE_ZOOM: Mutex<ScopeZoom> = Mutex::new(ScopeZoom::new());

fn through_scope(weapon: Option<u32>, view: Option<f32>) -> bool {
    weapon.is_some_and(crate::vehicle::is_scoped_rifle)
        && view.is_some_and(|v| (1.0..=SCOPE_VIEW).contains(&v))
}

/// Whether the local player is currently looking through a sniper or marksman rifle scope.
pub(crate) fn currently_through_scope() -> bool {
    through_scope(
        crate::vehicle::equipped_weapon_hash(),
        crate::fov::title_view(),
    )
}

fn magnified_scale(title: f32, view: Option<f32>) -> f32 {
    let Some(v) = view.filter(|&v| (1.0..=SCOPE_VIEW).contains(&v)) else {
        return title;
    };
    let ratio = ((v.to_radians() * 0.5).tan() / (UNZOOMED_VIEW.to_radians() * 0.5).tan())
        .clamp(0.02, 1.0);
    if (0.95..=1.05).contains(&title) {
        ratio
    } else {
        title.min(ratio)
    }
}

/// Scales the title's look-block zoom factor by optical magnification when aiming
/// through a scoped rifle, so higher zoom levels turn proportionally slower.
pub(crate) fn scoped_zoom_scale(title: f32) -> f32 {
    if currently_through_scope() {
        magnified_scale(title, crate::fov::title_view())
    } else {
        title
    }
}

fn select_look_gains(zoomed: bool, zoom: f32, aim: f32) -> (f32, f32) {
    if zoomed {
        (zoom, 1.0)
    } else {
        (1.0, aim)
    }
}

/// (whole-camera gain, extra gain on right-button samples). Magnification
/// has its own control and must not be slowed twice.
pub(crate) fn look_gains() -> (f32, f32) {
    select_look_gains(currently_through_scope(), scope_sensitivity(), aim_sensitivity())
}

/// Converts mouse wheel detents into D-pad buttons: `UP`/`DOWN` via [`ScopeZoom`]
/// when `zooming_scope` is active, or `LEFT`/`RIGHT` weapon/radio steps otherwise.
pub(super) fn wheel_buttons(wheel: i32, now_us: u64, zooming_scope: bool) -> u32 {
    let mut z = SCOPE_ZOOM.lock().unwrap_or_else(|e| e.into_inner());
    if zooming_scope {
        let (up, down) = z.poll(wheel, now_us);
        (if up { UP } else { 0 }) | (if down { DOWN } else { 0 })
    } else {
        z.reset();
        if wheel > 0 {
            LEFT
        } else if wheel < 0 {
            RIGHT
        } else {
            0
        }
    }
}

struct SteerFilter {
    value: f32,
    last: Option<Instant>,
}

impl SteerFilter {
    const fn new() -> Self {
        Self {
            value: 0.0,
            last: None,
        }
    }

    fn reset(&mut self) {
        self.value = 0.0;
        self.last = None;
    }

    fn step_dt(&mut self, target: f32, tau_ms: f32, dt_s: f32) -> f32 {
        let target = target.clamp(-1.0, 1.0);
        let dt = dt_s.clamp(0.0, STEER_MAX_DT_S);
        // Clear the vehicle steering deadzone immediately on press or reversal.
        if target != 0.0 && self.value * target.signum() < DRAG_DEAD_ZONE {
            self.value = target.signum() * DRAG_DEAD_ZONE;
        }
        let releasing_or_reversing = target == 0.0 || self.value * target < 0.0;
        let tau_s = (tau_ms * 0.001 * if releasing_or_reversing { STEER_RELEASE_SCALE } else { 1.0 })
            .max(0.001);
        let alpha = 1.0 - (-dt / tau_s).exp();
        self.value += (target - self.value) * alpha;
        if (target - self.value).abs() <= STEER_SNAP_EPS {
            self.value = target;
        }
        self.value.clamp(-1.0, 1.0)
    }

    fn poll(&mut self, target: f32, tau_ms: f32, now: Instant) -> f32 {
        let dt = self
            .last
            .replace(now)
            .map_or(0.008, |prev| now.duration_since(prev).as_secs_f32());
        self.step_dt(target, tau_ms, dt)
    }
}

static STEER_FILTER: Mutex<SteerFilter> = Mutex::new(SteerFilter::new());

/// Applies opt-in progressive keyboard steering (`smooth_steering`) when `active`
/// (driver's seat, not in a dual-stick minigame, weapon wheel, or map).
pub(super) fn filter_vehicle_steering(raw_left_x: f32, active: bool) -> f32 {
    let Some(tau_ms) = smooth_steering_ms() else {
        return raw_left_x;
    };
    let mut filter = STEER_FILTER.lock().unwrap_or_else(|e| e.into_inner());
    if !active {
        filter.reset();
        return raw_left_x;
    }
    filter.poll(raw_left_x, tau_ms, Instant::now())
}

const MENU_PULSE_HOLD_US: u64 = 48_000;
const MENU_PULSE_GAP_US: u64 = 16_000;
const MENU_MOVE_STEP_Y: f32 = 120.0;
const MENU_MOVE_STEP_X: f32 = 160.0;
const MENU_WHEEL_NOTCH: i32 = 120;
const MENU_QUEUE_CAP: usize = 6;

struct GameMenuMouse {
    was_active: bool,
    acc_x: f32,
    acc_y: f32,
    wheel_part: i32,
    queue: VecDeque<u32>,
    held_btn: u32,
    until_us: u64,
    swallow_mb: u32,
}

impl GameMenuMouse {
    const fn new() -> Self {
        Self {
            was_active: false,
            acc_x: 0.0,
            acc_y: 0.0,
            wheel_part: 0,
            queue: VecDeque::new(),
            held_btn: 0,
            until_us: 0,
            swallow_mb: 0,
        }
    }

    fn reset_motion(&mut self) {
        self.acc_x = 0.0;
        self.acc_y = 0.0;
        self.wheel_part = 0;
        self.queue.clear();
        self.held_btn = 0;
        self.until_us = 0;
    }

    fn enqueue(&mut self, dir: u32, opposite: u32, steps: usize) {
        if steps == 0 {
            return;
        }
        if self.queue.iter().any(|&b| b == opposite) {
            self.queue.retain(|&b| b != opposite);
        }
        if self.held_btn == opposite {
            self.held_btn = 0;
            self.until_us = 0;
        }
        for _ in 0..steps {
            if self.queue.len() >= MENU_QUEUE_CAP {
                break;
            }
            self.queue.push_back(dir);
        }
    }

    fn poll(
        &mut self,
        active: bool,
        dx: i32,
        dy: i32,
        wheel: i32,
        mb: u32,
        alt_override: bool,
        now_us: u64,
    ) -> (Option<u32>, u32) {
        let click_mask = MB_LEFT | MB_RIGHT;
        if active != self.was_active {
            self.reset_motion();
            // Swallow LMB/RMB held across either menu open or menu close until release.
            self.swallow_mb = mb & click_mask;
            self.was_active = active;
        } else {
            self.swallow_mb &= mb & click_mask;
        }

        if !active {
            return (None, self.swallow_mb);
        }

        if wheel != 0 {
            if (self.wheel_part > 0 && wheel < 0) || (self.wheel_part < 0 && wheel > 0) {
                self.wheel_part = 0;
            }
            let total = self.wheel_part.saturating_add(wheel);
            let notches = total / MENU_WHEEL_NOTCH;
            self.wheel_part = total % MENU_WHEEL_NOTCH;
            if notches > 0 {
                self.enqueue(UP, DOWN, notches.unsigned_abs() as usize);
            } else if notches < 0 {
                self.enqueue(DOWN, UP, notches.unsigned_abs() as usize);
            }
        }

        if !alt_override && (dx != 0 || dy != 0) {
            let (fdx, fdy) = (dx as f32, dy as f32);
            if fdx.abs() >= fdy.abs() {
                self.acc_y *= 0.5;
                self.acc_x += fdx;
                let steps = (self.acc_x.abs() / MENU_MOVE_STEP_X).floor() as usize;
                if steps > 0 {
                    if self.acc_x > 0.0 {
                        self.acc_x -= (steps as f32) * MENU_MOVE_STEP_X;
                        self.enqueue(RIGHT, LEFT, steps);
                    } else {
                        self.acc_x += (steps as f32) * MENU_MOVE_STEP_X;
                        self.enqueue(LEFT, RIGHT, steps);
                    }
                }
            } else {
                self.acc_x *= 0.5;
                self.acc_y += fdy;
                let steps = (self.acc_y.abs() / MENU_MOVE_STEP_Y).floor() as usize;
                if steps > 0 {
                    if self.acc_y > 0.0 {
                        self.acc_y -= (steps as f32) * MENU_MOVE_STEP_Y;
                        self.enqueue(DOWN, UP, steps);
                    } else {
                        self.acc_y += (steps as f32) * MENU_MOVE_STEP_Y;
                        self.enqueue(UP, DOWN, steps);
                    }
                }
            }
        }

        if self.held_btn != 0 && now_us >= self.until_us {
            self.held_btn = 0;
            self.until_us = if self.queue.is_empty() {
                0
            } else {
                now_us + MENU_PULSE_GAP_US
            };
        }
        if self.held_btn == 0
            && now_us >= self.until_us
            && let Some(next) = self.queue.pop_front()
        {
            self.held_btn = next;
            self.until_us = now_us + MENU_PULSE_HOLD_US;
        }

        let eff_mb = mb & !self.swallow_mb;
        let mut buttons = self.held_btn;
        if eff_mb & MB_LEFT != 0 {
            buttons |= A;
        }
        if eff_mb & MB_RIGHT != 0 {
            buttons |= B;
        }
        if mb & MB_X1 != 0 {
            buttons |= LEFT_SHOULDER;
        }
        if mb & MB_X2 != 0 {
            buttons |= RIGHT_SHOULDER;
        }
        (Some(buttons), self.swallow_mb)
    }
}

static GAME_MENU_MOUSE: Mutex<GameMenuMouse> = Mutex::new(GameMenuMouse::new());

/// Polls modal title menu mouse navigation (Pause, Frontend, Shop) when neither the
/// world map, radial wheel, nor F10 settings overlay is open.
pub(super) fn poll_game_menu_mouse(
    active: bool,
    dx: i32,
    dy: i32,
    wheel: i32,
    mb: u32,
    alt_override: bool,
    now_us: u64,
) -> (Option<u32>, u32) {
    let mut menu = GAME_MENU_MOUSE.lock().unwrap_or_else(|e| e.into_inner());
    menu.poll(active, dx, dy, wheel, mb, alt_override, now_us)
}

/// Builds a `PadState` from PC Mouse & Keyboard when `KN_CONTROLS=mnk` or mouse is captured.
pub(super) fn mnk_pad(keys: &[KeyState]) -> PadState {
    let cfg = load_config();
    let now_us = mono_now_us();
    let seat = mousehook::vehicle_seat();
    let kb_driving = keyboard_driving_wanted();
    let driving = seat == VehicleSeat::Driver && kb_driving;
    let cinematic = driving && crate::vehicle::is_cinematic_camera_active();
    if !driving {
        WHEEL_PHONE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .step(Instant::now(), false, false, false);
    }
    let flying = seat != VehicleSeat::None
        && seat != VehicleSeat::Driver
        && seat != VehicleSeat::Passenger;
    let map_open = mousehook::is_map_active();
    let wheel_open = mousehook::cached_radial_wheel_active();
    let settings_open = crate::settings::is_open();
    let game_menu_open =
        !settings_open && !map_open && !wheel_open && mousehook::is_game_menu_active();
    let alt_held = key_held(keys, 0x12);

    let raw_mb = if CAPTURED.load(Ordering::Relaxed) && !settings_open {
        MOUSE_BUTTONS.load(Ordering::Relaxed) & !F10_SWALLOW_MB.load(Ordering::Relaxed)
    } else {
        0
    };
    let raw_dx = RAW_DX.swap(0, Ordering::Relaxed);
    let raw_dy = RAW_DY.swap(0, Ordering::Relaxed);
    let wheel = WHEEL_ACCUM.swap(0, Ordering::Relaxed);

    let (game_menu_btns, menu_swallow) = poll_game_menu_mouse(
        game_menu_open,
        raw_dx,
        raw_dy,
        wheel,
        raw_mb,
        alt_held,
        now_us,
    );
    let mb = raw_mb & !menu_swallow;
    let mb = if super::pressure::active() { mb & !(MB_LEFT | MB_RIGHT) } else { mb };

    let (mut buttons, mut left_x, mut left_y) =
        move_and_buttons_for_seat(cfg, keys, mb, driving, cinematic, flying);

    if let Some(menu_btns) = game_menu_btns {
        super::driver_prompt(false, 0);
        buttons |= menu_btns;
        left_x = filter_vehicle_steering(left_x, false);
        let (mut rx, mut ry) = if alt_held {
            let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.01);
            smooth_mouse_stick(
                raw_dx as f32,
                raw_dy as f32,
                sens,
                INVERT_Y.load(Ordering::Relaxed),
            )
        } else {
            (0.0, 0.0)
        };
        if rx == 0.0 && ry == 0.0 {
            (rx, ry) = ijkl_right_stick(keys, false, &cfg.flight);
        }
        return PadState {
            buttons,
            left_trigger: 0.0,
            right_trigger: 0.0,
            left_x,
            left_y,
            right_x: rx,
            right_y: ry,
        };
    }

    if super::pressure::active() {
        let _ = wheel_buttons(0, now_us, false);
        let (right_x, right_y) = ijkl_right_stick(keys, false, &cfg.flight);
        return super::pressure::apply(PadState {
            buttons, left_x, left_y, right_x, right_y, ..PadState::default()
        });
    }

    // Triggers: a mouse-button bind (e.g. `rt = Mouse4`) is read from the
    // mouse buttons; the hard LMB/RMB claims only stand while that trigger
    // is not itself bound to a mouse button and, in the pilot's seat, while no
    // flight binding (e.g. `flight_fire = Mouse1`) claims that key or button.
    let mut left_trigger =
        trigger_for_seat(keys, mb, cfg.left_trigger_vk, MB_RIGHT, 0x02, flying, &cfg.flight);
    let mut right_trigger =
        trigger_for_seat(keys, mb, cfg.right_trigger_vk, MB_LEFT, 0x01, flying, &cfg.flight);

    let zooming_scope =
        scroll_scope_zoom() && !driving && !flying && left_trigger > 0.5 && currently_through_scope();
    buttons |= wheel_buttons(wheel, now_us, zooming_scope);

    let mut driver_axes = false;
    if driving {
        apply_drive_triggers(cfg, keys, &mut left_trigger, &mut right_trigger);
        let up_held = cfg
            .buttons
            .iter()
            .any(|&(vk, bit)| bit == UP && bound_vk_held(keys, mb, vk));
        let phone_open = WHEEL_PHONE_BACK.load(Ordering::Relaxed)
            && !cinematic
            && WHEEL_PHONE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .step(
                    Instant::now(),
                    true,
                    up_held,
                    phone_input_held(cfg, keys, mb),
                );
        apply_wheel_phone_back(cfg, keys, phone_open, &mut buttons, &mut left_y);
        driver_axes = !cinematic && !phone_open && !settings_open && !wheel_open && !map_open;
    } else if flying {
        apply_flight_overrides(
            cfg,
            keys,
            mb,
            &mut buttons,
            &mut left_trigger,
            &mut right_trigger,
            &mut left_x,
            &mut left_y,
        );
    }

    super::driver_prompt(driver_axes, buttons);
    left_x = filter_vehicle_steering(
        left_x,
        seat == VehicleSeat::Driver && !wheel_open && !map_open && !alt_held,
    );

    if raw_dx != 0 || raw_dy != 0 {
        crate::vehicle::note_mouse_motion();
    }
    let base_sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.01);
    let (zoom_gain, aim_gain) = look_gains();
    let right_look = seat == VehicleSeat::None
        && !map_open && !wheel_open && !settings_open && !alt_held && !crate::vr::enabled()
        && mb & MB_RIGHT != 0 && left_trigger > 0.5
        && (!is_mouse_vk(cfg.left_trigger_vk) || cfg.left_trigger_vk == 0x02);
    let sens = base_sens * zoom_gain * scoped_zoom_scale(1.0)
        * if right_look { aim_gain } else { 1.0 };
    let (mut rx, mut ry) =
        smooth_mouse_stick(raw_dx as f32, raw_dy as f32, sens, INVERT_Y.load(Ordering::Relaxed));

    // Keyboard arrow-style fallback for right stick (I/J/K/L) normalized to unit circle
    // so diagonal minigame sweeps stay circular instead of sqrt(2) corners.
    if rx == 0.0 && ry == 0.0 {
        (rx, ry) = ijkl_right_stick(keys, flying, &cfg.flight);
    }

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

    PadState {
        buttons,
        left_trigger,
        right_trigger,
        left_x,
        left_y,
        right_x: rx,
        right_y: ry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(vk: u8) -> KeyState {
        KeyState {
            virtual_key: vk,
            ..Default::default()
        }
    }

    #[test]
    fn right_click_gain_is_separate_and_invalid_settings_fall_back() {
        for v in [None, Some(f32::NAN), Some(f32::INFINITY), Some(-1.), Some(0.)] {
            assert_eq!(aim_gain(v), 0.60);
        }
        assert_eq!(aim_gain(Some(0.02)), 0.10);
        assert_eq!(aim_gain(Some(1.2)), 1.0);
        assert_eq!(aim_gain(Some(0.57)), 0.57);
        assert_eq!(select_look_gains(false, 0.75, 0.60), (1.0, 0.60));
        assert_eq!(select_look_gains(true, 0.75, 0.60), (0.75, 1.0));
        assert_eq!(select_look_gains(false, 0.75, 1.0), (1.0, 1.0));
    }

    #[test]
    fn right_click_ini_round_trip_preserves_other_mouse_settings() {
        let src = "\u{FEFF}sensitivity = 1.25\r\nscope_sensitivity = 0.75\r\nwheel_invert = 1\r\n";
        let first = update_ini_key_in_text(src, "aim_sensitivity", "0.55");
        let second = update_ini_key_in_text(&first, "aim_sensitivity", "0.65");
        assert!(second.starts_with(src));
        assert_eq!(second.matches("aim_sensitivity = ").count(), 1);
        let got = parse_ini_text(&second);
        assert_eq!(got["sensitivity"], "1.25");
        assert_eq!(got["scope_sensitivity"], "0.75");
        assert_eq!(got["wheel_invert"], "1");
        assert_eq!(got["aim_sensitivity"], "0.65");
    }

    #[test]
    fn ini_parses_with_utf8_bom_comments_and_sections() {
        let raw = "\u{FEFF}sensitivity = 2.5 ; fast\r\n[Controls]\r\njump = E # remap jump\r\nsprint = LSHIFT\r\n";
        let map = parse_ini_text(raw);
        assert_eq!(map.get("sensitivity").map(String::as_str), Some("2.5"));
        assert_eq!(map.get("jump").map(String::as_str), Some("E"));
        assert_eq!(map.get("sprint").map(String::as_str), Some("LSHIFT"));
    }

    #[test]
    fn modifier_vks_match_left_and_right_host_keys() {
        // Host reports VK_LSHIFT (0xA0), VK_RCONTROL (0xA3), VK_LMENU (0xA4)
        let keys = [ks(0xA0), ks(0xA3), ks(0xA4)];
        assert!(key_held(&keys, 0x10), "generic SHIFT must match VK_LSHIFT");
        assert!(key_held(&keys, 0xA0), "explicit LSHIFT must match VK_LSHIFT");
        assert!(!key_held(&keys, 0xA1), "explicit RSHIFT must not match VK_LSHIFT");
        assert!(key_held(&keys, 0x11), "generic CTRL must match VK_RCONTROL");
        assert!(key_held(&keys, 0x12), "generic ALT must match VK_LMENU");
    }

    #[test]
    fn parse_vk_supports_extended_keys() {
        assert_eq!(parse_vk("SHIFT"), Some(0x10));
        assert_eq!(parse_vk("LSHIFT"), Some(0xA0));
        assert_eq!(parse_vk("RCTRL"), Some(0xA3));
        assert_eq!(parse_vk("F5"), Some(0x74));
        assert_eq!(parse_vk("NUM0"), Some(0x60));
        assert_eq!(parse_vk("0x45"), Some(0x45));
        assert_eq!(parse_vk("Mouse1"), Some(0x01));
        assert_eq!(parse_vk("Mouse4"), Some(0x05));
    }

    #[test]
    fn reload_defaults_do_not_override_explicit_or_partial_controls() {
        for (text, reload, back) in [
            ("", b'R', b'X'),
            ("x = R, Mouse4\nb = X", b'R', b'X'),
            ("action = X\nreload = R", b'X', b'R'),
            ("x = X", b'X', b'R'),
            ("b = R", b'X', b'R'),
            ("x = U\nb = O", b'U', b'O'),
        ] {
            let cfg = build_bindings(&parse_ini_text(text));
            let press = |vk| move_and_buttons(&cfg, &[ks(vk)], 0).0;
            assert_eq!(press(reload), X, "{text}");
            assert_eq!(press(back), B, "{text}");
            assert_eq!(press(0x08), B, "{text}");
            if text.contains("Mouse4") {
                assert_eq!(move_and_buttons(&cfg, &[], MB_X1).0, X);
            }
        }
        for (text, expected) in [("x = R, X", X), ("b = R, X", B), ("x = none\nb = none", 0)] {
            let cfg = build_bindings(&parse_ini_text(text));
            for &key in b"RX" {
                assert_eq!(move_and_buttons(&cfg, &[ks(key)], 0).0, expected, "{text}");
            }
        }
    }

    #[test]
    fn melee_adds_a_key_for_x_beside_action_and_jump_maps_to_a() {
        let mouse4 = |b: &Bindings| eval_buttons(b, &[], MB_X1, false, false, false, false);
        let space = |b: &Bindings| eval_buttons(b, &[ks(0x20)], 0, false, false, false, false);
        let key_x = |b: &Bindings| eval_buttons(b, &[ks(b'X')], 0, false, false, false, false);
        // Preserve explicit pre-0.20.7 assignments in custom files.
        let b = build_bindings(&parse_ini_text(
            "jump = SPACE\naction = X\nmelee = Mouse4\n",
        ));
        assert_eq!(mouse4(&b), X, "Mouse4 presses X, not LB");
        assert_eq!(key_x(&b), X, "X presses action (X)");
        assert_eq!(space(&b), A, "Space jumps (A)");
        // Melee alone keeps jump's and action's default keys.
        let b = build_bindings(&parse_ini_text("melee = Mouse4\n"));
        assert_eq!(space(&b), A, "Space still jumps (A)");
        assert_eq!(key_x(&b), B);
        assert_eq!(move_and_buttons(&b, &[ks(b'R')], 0).0, X);
        // Each is cleared on its own.
        let b = build_bindings(&parse_ini_text("jump = none\naction = none\nmelee = Mouse4\n"));
        assert_eq!(mouse4(&b), X);
        assert_eq!(space(&b), 0);
        assert_eq!(key_x(&b), 0);
        let b = build_bindings(&parse_ini_text("jump = SPACE\nmelee = none\n"));
        assert_eq!(space(&b), A);
    }

    #[test]
    fn focus_chord_respects_the_actual_crouch_binding_and_seat() {
        let normal = build_bindings(&parse_ini_text("keyboard_driving=1\n"));
        let custom = build_bindings(&parse_ini_text("crouch=C\nlook_behind=none\nb=Ctrl\n"));
        let both = LEFT_STICK | RIGHT_STICK;
        for shift in [ks(0xA0), ks(0xA1)] {
            for ctrl in [ks(0xA2), ks(0xA3)] {
                assert_eq!(move_and_buttons(&normal, &[shift, ctrl], 0), (both, 0.0, 0.0));
                assert_eq!(move_and_buttons(&normal, &[ctrl, shift], 0).0, both);
                assert_eq!(move_and_buttons(&normal, &[shift], 0).0, 0);
                assert_eq!(move_and_buttons(&normal, &[ctrl], 0).0, RIGHT_STICK);
                assert_eq!(move_and_buttons(&custom, &[shift, ctrl], 0).0, B);
                assert_eq!(move_and_buttons(&custom, &[shift, ks(b'C')], 0).0, both);
                assert_eq!(eval_buttons(&normal, &[shift, ctrl], 0, true, false, false, false) & both, 0);
                assert_eq!(eval_buttons(&normal, &[shift, ctrl], 0, false, false, true, false) & both, RIGHT_STICK);
            }
        }
    }

    #[test]
    fn pressure_respects_custom_f5_in_controls_ini() {
        assert!(!claims_pressure_key(&build_bindings(&parse_ini_text(""))));
        for key in ["move_up", "lt", "rt", "horn", "radio_wheel", "headlights", "flight_fire"] {
            let cfg = build_bindings(&parse_ini_text(&format!("{key} = F5\n")));
            assert!(claims_pressure_key(&cfg), "{key}");
        }
    }

    #[test]
    fn shift_sprint_gates_l3_on_movement_and_default_layout_matches_title() {
        let b = build_bindings(&HashMap::new());
        // Stationary Shift (LShift / RShift) must not assert L3 before WASD movement starts.
        assert_eq!(move_and_buttons(&b, &[ks(0xA0)], 0), (0, 0.0, 0.0));
        assert_eq!(move_and_buttons(&b, &[ks(0xA1)], 0), (0, 0.0, 0.0));

        // Shift-then-W and W-then-Shift both transition cleanly 0 -> LEFT_STICK.
        assert_eq!(move_and_buttons(&b, &[ks(0xA0), ks(b'W')], 0), (LEFT_STICK, 0.0, 1.0));
        assert_eq!(move_and_buttons(&b, &[ks(b'W')], 0), (0, 0.0, 1.0));
        assert_eq!(move_and_buttons(&b, &[ks(b'W'), ks(0xA0)], 0), (LEFT_STICK, 0.0, 1.0));

        // Releasing W while keeping Shift held drops L3 to 0 and re-fires 0 -> LEFT_STICK on resume.
        assert_eq!(move_and_buttons(&b, &[ks(0xA0)], 0), (0, 0.0, 0.0));
        assert_eq!(move_and_buttons(&b, &[ks(0xA0), ks(b'D')], 0), (LEFT_STICK, 1.0, 0.0));

        // Ctrl crouches (RIGHT_STICK), Space/Enter confirms/jumps (A), R reloads (X).
        assert_eq!(move_and_buttons(&b, &[ks(0xA2)], 0), (RIGHT_STICK, 0.0, 0.0));
        assert_eq!(move_and_buttons(&b, &[ks(0x20)], 0), (A, 0.0, 0.0));
        assert_eq!(move_and_buttons(&b, &[ks(0x0D)], 0), (A, 0.0, 0.0));
        assert_eq!(move_and_buttons(&b, &[ks(b'R')], 0), (X, 0.0, 0.0));
        assert_eq!(move_and_buttons(&b, &[ks(b'X')], 0), (B, 0.0, 0.0));
    }

    #[test]
    fn legacy_horn_prompt_matches_the_actual_config_without_replacing_sprint() {
        for (ini,expected) in [
            ("horn=G", &b"G"[..]),
            ("horn=N,G", &b"NG"[..]),
            ("horn=Tab,G", &b"G"[..]),
            ("horn=none", &b""[..]),
            ("horn=Mouse4", &[5][..]),
        ] {
            let cfg = build_bindings(&parse_ini_text(ini));
            assert_eq!(legacy_horn_keys(&cfg), expected);
        }
    }

    #[test]
    fn vehicle_driving_maps_horn_radio_and_headlights_to_xbox_x() {
        let mut b = build_bindings(&parse_ini_text("horn = G\nradio_wheel = Q\n"));
        assert_eq!(eval_buttons(&b, &[ks(b'G')], 0, true, false, false, false), LEFT_STICK);
        // On foot Q is cover (RB); driving, Q is replaced by radio_wheel (D-pad Left).
        assert_eq!(eval_buttons(&b, &[ks(b'Q')], 0, false, false, false, false), RIGHT_SHOULDER);
        assert_eq!(eval_buttons(&b, &[ks(b'Q')], 0, true, false, false, false), LEFT);

        b.headlights_vks = vec![b'H'];
        // On foot H does nothing; driving, H is headlights (X).
        assert_eq!(eval_buttons(&b, &[ks(b'H')], 0, false, false, false, false), 0);
        assert_eq!(eval_buttons(&b, &[ks(b'H')], 0, true, false, false, false), X);
        // Space handbrake is A while driving.
        assert_eq!(eval_buttons(&b, &[ks(0x20)], 0, true, false, false, false), A);
    }

    #[test]
    fn vehicle_keys_keep_their_on_foot_action_while_the_wheel_key_is_held() {
        let b = build_bindings(&parse_ini_text("horn = G\nradio_wheel = Q\nheadlights = H\n"));
        let tab_q = [ks(0x09), ks(b'Q')];
        // At the wheel, Tab + Q is LB + RB (switch the item wheel's panel), not LB + D-pad Left.
        assert_eq!(
            eval_buttons(&b, &tab_q, 0, true, false, false, false),
            LEFT_SHOULDER | RIGHT_SHOULDER
        );
        // Q alone at the wheel is still the radio / vehicle menu.
        assert_eq!(eval_buttons(&b, &[ks(b'Q')], 0, true, false, false, false), LEFT);
        // On foot nothing changes.
        assert_eq!(
            eval_buttons(&b, &tab_q, 0, false, false, false, false),
            LEFT_SHOULDER | RIGHT_SHOULDER
        );
        // Tab + H at the wheel: H has no on-foot action, so no headlights (X) either.
        assert_eq!(
            eval_buttons(&b, &[ks(0x09), ks(b'H')], 0, true, false, false, false),
            LEFT_SHOULDER
        );
    }

    #[test]
    fn excavator_legacy_controls_obey_the_live_keyboard_driving_switch() {
        for ini in ["keyboard_driving = 0", "keyboard_driving = 1"] {
            let cfg = build_bindings(&parse_ini_text(ini));
            for mask in 0u8..128 {
                let keys: Vec<_> = [b'W', b'S', b'A', b'D', 0xA0, 0xA2, b'Q'].into_iter()
                    .enumerate().filter_map(|(i, vk)| (mask & (1 << i) != 0).then_some(ks(vk))).collect();
                let on = |i: u8| f32::from((mask >> i) & 1);
                let (buttons, x, y) = move_and_buttons_for_seat(&cfg, &keys, 0, true, false, false);
                let (mut brake, mut gas) = (0., 0.);
                apply_drive_triggers(&cfg, &keys, &mut brake, &mut gas);
                assert_eq!((brake, gas, x, y), (on(1), on(0), on(3)-on(2), on(4)-on(5)));
                assert_eq!(buttons, if mask & 64 != 0 { RIGHT_SHOULDER } else { 0 });
            }
            let w = [ks(b'W')];
            assert_eq!(move_and_buttons_for_seat(&cfg, &w, 0, false, false, false).2, 1.0);
            assert_eq!(move_and_buttons_for_seat(&cfg, &w, 0, true, true, false).2, 0.0);
        }
    }

    #[test]
    fn lean_keys_keep_their_bindings_in_non_gameplay_vehicle_cameras() {
        let classic =
            build_bindings(&parse_ini_text("b = CTRL\ncrouch = C\njump = X\naction = SPACE\n"));
        for vk in [0xA2u8, 0xA3] {
            let (buttons, _, ly) = move_and_buttons_for_seat(&classic, &[ks(vk)], 0, true, true, false);
            assert_eq!(buttons, B);
            assert_eq!(ly, 0.0, "no lean in a non-gameplay camera");
            // With the gameplay camera Ctrl still only leans.
            let (buttons_gp, _, ly_gp) =
                move_and_buttons_for_seat(&classic, &[ks(vk)], 0, true, false, false);
            assert_eq!(buttons_gp, 0);
            assert_eq!(ly_gp, -1.0);
        }
        assert_eq!(
            eval_buttons(&classic, &[ks(0xA0)], 0, true, true, false, false),
            LEFT_STICK
        );
        // Space yields back from handbrake (A) to its on-foot binding (X) in Cinematic Camera.
        assert_eq!(
            eval_buttons(&classic, &[ks(0x20)], 0, true, true, false, false),
            X
        );
        assert_eq!(
            eval_buttons(&classic, &[ks(0x20)], 0, true, false, false, false),
            A
        );
    }

    #[test]
    fn wheel_phone_ctrl_presses_b_while_the_phone_is_open_and_closes_when_idle_or_off_wheel() {
        // Both Classic PC (`b = CTRL`) and Kestrel-Next default bindings (`Ctrl = RS`, `B = X, Backspace`)
        // let Ctrl put the phone away at the wheel when `phone_open` is true.
        for b in [
            build_bindings(&parse_ini_text("b = CTRL\ncrouch = C\n")),
            build_bindings(&HashMap::new()),
        ] {
            let ctrl = [ks(0xA2)];
            let run = |open: bool, keys: &[KeyState]| {
                let (mut buttons, _, mut ly) =
                    move_and_buttons_for_seat(&b, keys, 0, true, false, false);
                apply_wheel_phone_back(&b, keys, open, &mut buttons, &mut ly);
                (buttons, ly)
            };
            // Phone closed: Ctrl leans back, as before.
            assert_eq!(run(false, &ctrl), (0, -1.0));
            // Phone open: Ctrl is B and does not lean; Shift still leans forward.
            assert_eq!(run(true, &ctrl), (B, 0.0));
            assert_eq!(run(true, &[ks(0xA0)]), (0, 1.0));
            assert_eq!(run(true, &[ks(0xA0), ks(0xA3)]), (B, 1.0));
        }

        let t0 = Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let mut p = WheelPhone::new();
        assert!(!p.step(at(0), true, false, false), "closed until the phone key");
        assert!(p.step(at(10), true, true, false), "D-pad Up opens it");
        assert!(p.step(at(20), true, true, false), "held, still open");
        assert!(p.step(at(7_000), true, false, true), "phone input keeps it open");
        assert!(p.step(at(14_000), true, false, false), "8 s after the last input");
        assert!(!p.step(at(15_100), true, false, false), "idle 8 s: closed");
        assert!(!p.step(at(15_200), true, false, true), "other input does not reopen it");
        assert!(p.step(at(15_300), true, true, false), "a new press does");
        assert!(!p.step(at(15_400), false, false, false), "leaving the wheel closes it");

        let b = build_bindings(&parse_ini_text("radio_wheel = Q\nphone = T\n"));
        // The handbrake (Space, A) and radio (Q, D-pad Left) keys are not phone input.
        assert!(!phone_input_held(&b, &[ks(0x20)], 0));
        assert!(!phone_input_held(&b, &[ks(b'Q')], 0));
        assert!(phone_input_held(&b, &[ks(b'T')], 0));
        assert!(phone_input_held(&b, &[ks(0x26)], 0));
        assert!(phone_input_held(&b, &[ks(0x0D)], 0));
        assert!(phone_input_held(&b, &[ks(0x08)], 0));
        assert!(phone_input_held(&b, &[ks(0xA2)], 0));
    }

    #[test]
    fn flight_claimed_mouse_trigger_and_ijkl_do_not_bleed_into_throttle_or_camera() {
        let map = parse_ini_text(
            "rt = X\n\
             flight_throttle_up = W\n\
             flight_pitch_down = I\n\
             flight_pitch_up = K\n\
             flight_roll_left = A, J\n\
             flight_roll_right = D, L\n\
             flight_yaw_left = X\n\
             flight_fire = SPACE, MOUSE1\n",
        );
        let cfg = build_bindings(&map);

        // On foot: LMB still drives RT via the hard fallback, and shoot_key (X) drives RT.
        assert_eq!(
            trigger_for_seat(&[], MB_LEFT, cfg.right_trigger_vk, MB_LEFT, 0x01, false, &cfg.flight),
            1.0
        );
        assert_eq!(
            trigger_for_seat(
                &[ks(b'X')],
                0,
                cfg.right_trigger_vk,
                MB_LEFT,
                0x01,
                false,
                &cfg.flight
            ),
            1.0
        );

        // Flying: LMB claimed by flight_fire and X claimed by flight_yaw_left do not bleed into RT,
        // while unclaimed RMB still drives LT.
        assert_eq!(
            trigger_for_seat(&[], MB_LEFT, cfg.right_trigger_vk, MB_LEFT, 0x01, true, &cfg.flight),
            0.0
        );
        assert_eq!(
            trigger_for_seat(
                &[ks(b'X')],
                0,
                cfg.right_trigger_vk,
                MB_LEFT,
                0x01,
                true,
                &cfg.flight
            ),
            0.0
        );
        assert_eq!(
            trigger_for_seat(
                &[],
                MB_RIGHT,
                cfg.left_trigger_vk,
                MB_RIGHT,
                0x02,
                true,
                &cfg.flight
            ),
            1.0
        );

        // I/J/K/L drive the right-stick fallback on foot, but not while claimed by flight keys.
        assert_eq!(ijkl_right_stick(&[ks(b'I')], false, &cfg.flight), (0.0, 1.0));
        assert_eq!(ijkl_right_stick(&[ks(b'I')], true, &cfg.flight), (0.0, 0.0));
        assert_eq!(ijkl_right_stick(&[ks(b'J')], true, &cfg.flight), (0.0, 0.0));
        assert_eq!(ijkl_right_stick(&[ks(b'K')], true, &cfg.flight), (0.0, 0.0));
        assert_eq!(ijkl_right_stick(&[ks(b'L')], true, &cfg.flight), (0.0, 0.0));
    }

    #[cfg(windows)]
    #[test]
    fn syskeydown_f10_releases_mouse_capture_without_releasing_on_other_syskeys() {
        use std::sync::Mutex;
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;

        static CAPTURE_TEST_LOCK: Mutex<()> = Mutex::new(());
        let _guard = CAPTURE_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        struct Reset {
            captured: bool,
            registered: bool,
            menu_open: bool,
            menu_capture: u8,
        }
        impl Drop for Reset {
            fn drop(&mut self) {
                CAPTURED.store(self.captured, Ordering::Relaxed);
                REGISTERED.store(self.registered, Ordering::Relaxed);
                crate::settings::set_menu_open_for_test(self.menu_open);
                MENU_CAPTURE.store(self.menu_capture, Ordering::Relaxed);
                MOUSE_BUTTONS.store(0, Ordering::Relaxed);
            }
        }
        let _reset = Reset {
            captured: CAPTURED.load(Ordering::Relaxed),
            registered: REGISTERED.load(Ordering::Relaxed),
            menu_open: crate::settings::is_open(),
            menu_capture: MENU_CAPTURE.load(Ordering::Relaxed),
        };

        REGISTERED.store(true, Ordering::Relaxed);
        crate::settings::set_menu_open_for_test(false);
        MENU_CAPTURE.store(MENU_CAP_IDLE, Ordering::Relaxed);
        CAPTURED.store(true, Ordering::Relaxed);
        let hwnd = std::ptr::null_mut();

        // Non-F10 system key (VK_MENU / Alt) must leave capture intact.
        assert!(!handle_window_message(hwnd, wm::WM_SYSKEYDOWN, 0x12, 0));
        assert!(mouse_captured());
        assert_eq!(MENU_CAPTURE.load(Ordering::Relaxed), MENU_CAP_IDLE);

        // Windows delivers F10 via WM_SYSKEYDOWN: releases capture and arms handoff.
        assert!(!handle_window_message(hwnd, wm::WM_SYSKEYDOWN, 0x79, 0));
        assert!(!mouse_captured());
        assert_eq!(MENU_CAPTURE.load(Ordering::Relaxed), MENU_CAP_F10_PENDING);

        // Mouse motion before the 8 ms poll thread opens the menu must not re-capture early.
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        assert!(!mouse_captured());

        // Once the menu opens, the handoff promotes to MENU_CAP_OPEN while staying released.
        crate::settings::set_menu_open_for_test(true);
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        assert!(!mouse_captured());
        assert_eq!(MENU_CAPTURE.load(Ordering::Relaxed), MENU_CAP_OPEN);

        // Closing the menu by any route restores mouse capture on the next mouse event.
        crate::settings::set_menu_open_for_test(false);
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        assert!(mouse_captured());
        assert_eq!(MENU_CAPTURE.load(Ordering::Relaxed), MENU_CAP_IDLE);

        // If capture was already off before F10, opening/closing does not hijack it.
        CAPTURED.store(false, Ordering::Relaxed);
        assert!(!handle_window_message(hwnd, wm::WM_KEYDOWN, 0x79, 0));
        crate::settings::set_menu_open_for_test(true);
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        crate::settings::set_menu_open_for_test(false);
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        assert!(!mouse_captured());

        // Losing focus while the menu is open cancels pending re-capture.
        CAPTURED.store(true, Ordering::Relaxed);
        assert!(!handle_window_message(hwnd, wm::WM_SYSKEYDOWN, 0x79, 0));
        crate::settings::set_menu_open_for_test(true);
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        assert!(!handle_window_message(hwnd, wm::WM_KILLFOCUS, 0, 0));
        crate::settings::set_menu_open_for_test(false);
        assert!(!handle_window_message(hwnd, wm::WM_MOUSEMOVE, 0, 0));
        assert!(!mouse_captured());
    }

    #[test]
    fn scope_detection_and_magnified_turn_scale_follow_fov_ratio() {
        assert!(through_scope(Some(0x05fc_3c11), Some(20.0)));
        assert!(!through_scope(Some(0x05fc_3c11), Some(45.0)));
        assert!(!through_scope(Some(0xa271_9263), Some(20.0)));

        let s20 = magnified_scale(1.0, Some(20.0));
        let s8 = magnified_scale(1.0, Some(8.0));
        assert!(s20 < 0.5 && s20 > s8, "s20={s20}, s8={s8}");
        assert_eq!(magnified_scale(0.8, Some(48.0)), 0.8);
    }

    #[test]
    fn smooth_steering_clears_deadzone_immediately_and_releases_faster() {
        assert_eq!(parse_smooth_steering_ms("off"), None);
        assert_eq!(parse_smooth_steering_ms("0"), None);
        assert_eq!(parse_smooth_steering_ms("on"), Some(120.0));
        assert_eq!(parse_smooth_steering_ms("1"), Some(120.0));
        assert_eq!(parse_smooth_steering_ms("10"), Some(30.0));
        assert_eq!(parse_smooth_steering_ms("900"), Some(500.0));

        let mut f = SteerFilter::new();
        let first = f.step_dt(1.0, 120.0, 0.008);
        assert!(first > DRAG_DEAD_ZONE && first < 0.4, "first={first}");
        for _ in 0..40 {
            f.step_dt(1.0, 120.0, 0.016);
        }
        assert!((f.value - 1.0).abs() < 1e-4);

        // Releasing drops faster than 120 ms attack.
        let rel = f.step_dt(0.0, 120.0, 0.066);
        assert!(rel < 0.4, "rel={rel}");
    }

    #[test]
    fn game_menu_mouse_pulses_dpad_on_wheel_and_sweeps_and_swallows_closing_click() {
        let mut m = GameMenuMouse::new();
        // LMB held before menu opened is swallowed on entry.
        assert_eq!(m.poll(true, 0, 0, 0, MB_LEFT, false, 1_000), (Some(0), MB_LEFT));
        assert_eq!(m.poll(true, 0, 0, 0, 0, false, 2_000), (Some(0), 0));

        // Wheel down queues DOWN for 48 ms, then 16 ms gap, then second DOWN.
        assert_eq!(m.poll(true, 0, 0, -240, 0, false, 10_000), (Some(DOWN), 0));
        assert_eq!(
            m.poll(true, 0, 0, 0, 0, false, 10_000 + MENU_PULSE_HOLD_US),
            (Some(0), 0)
        );
        assert_eq!(
            m.poll(
                true,
                0,
                0,
                0,
                0,
                false,
                10_000 + MENU_PULSE_HOLD_US + MENU_PULSE_GAP_US
            ),
            (Some(DOWN), 0)
        );

        // Fresh LMB click asserts A; closing the menu while LMB stays held swallows LMB until release.
        let t = 200_000;
        assert_eq!(m.poll(true, 0, 0, 0, MB_LEFT, false, t), (Some(A), 0));
        assert_eq!(m.poll(false, 0, 0, 0, MB_LEFT, false, t + 8_000), (None, MB_LEFT));
        assert_eq!(m.poll(false, 0, 0, 0, 0, false, t + 16_000), (None, 0));
    }

    #[test]
    fn classic_pc_flight_preset_uses_ws_throttle_and_numadd_numsubtract() {
        let map = parse_ini_text("flight_preset = classic\n");
        let cfg = build_bindings(&map);
        assert_eq!(cfg.flight.throttle_up, vec![b'W', 0x6B]);
        assert_eq!(cfg.flight.throttle_down, vec![b'S', 0x6D]);
        assert_eq!(cfg.flight.yaw_left, vec![b'A', 0x67]);
        assert_eq!(cfg.flight.yaw_right, vec![b'D', 0x69]);
        assert_eq!(parse_vk("NUMADD"), Some(0x6B));
        assert_eq!(parse_vk("NUMSUBTRACT"), Some(0x6D));
    }

    #[test]
    fn ini_writer_updates_existing_key_or_appends_preserving_bom_and_comments() {
        let src = "\u{FEFF}; header\r\nsensitivity = 1.0 ; keep comment\r\n";
        let out = update_ini_key_in_text(src, "sensitivity", "1.25");
        assert!(out.starts_with('\u{FEFF}'));
        assert!(out.contains("sensitivity = 1.25 ; keep comment\r\n"));
        let out2 = update_ini_key_in_text(&out, "smooth_steering", "1");
        assert!(out2.contains("smooth_steering = 1\r\n"));
    }
}
