//! Kestrel's desktop control policy. The native backend still owns the
//! window, physical devices, mouse sampling and F10 binding editor. Neither
//! profile writes to the other; controller and OpenXR input remain separate.
use super::{B, Bindings, Keys, MENU, PadState, Phone, Seat, key_held};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;

mod pressure;
mod reel;
mod scopezoom;
mod steering;
#[cfg(test)]
mod tests;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn var_is(key: &str, v: &str) -> bool {
    std::env::var(key).as_deref() == Ok(v)
}
pub(crate) fn enabled() -> bool {
    static CLASSIC: LazyLock<bool> = LazyLock::new(|| {
        var_is("KN_CLASSIC_INPUT", "1") && !var_is("KN_VR", "1") && !var_is("DARNER_MNK", "0")
    });
    *CLASSIC
}

#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub ads: f32,
    pub scope: f32,
    pub wheel_zoom: bool,
    pub auto_us: u64,
    pub steering: Option<f32>,
}

impl Options {
    fn read(mut get: impl FnMut(&str) -> Option<String>) -> Self {
        let number = |v: Option<String>, fallback: f32, min: f32, max: f32| {
            v.and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|f| f.is_finite())
                .unwrap_or(fallback)
                .clamp(min, max)
        };
        let steering =
            get("smooth_steering").and_then(|t| match t.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => Some(120.0),
                value => value
                    .parse::<f32>()
                    .ok()
                    .filter(|n| n.is_finite() && *n > 0.0)
                    .map(|v| v.clamp(30., 500.)),
            });
        Self {
            ads: number(
                get("aim_sensitivity").filter(|t| t.trim().parse::<f32>().is_ok_and(|n| n > 0.0)),
                0.60,
                0.10,
                1.0,
            ),
            scope: number(get("scope_sensitivity"), 1.0, 0.10, 2.0),
            wheel_zoom: !matches!(
                get("scroll_scope_zoom")
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase()
                    .as_str(),
                "off" | "0" | "no" | "false"
            ),
            auto_us: (number(get("vehicle_auto_center_delay"), 1.5, 0.5, 2.5) * 1e6) as u64,
            steering,
        }
    }
}

// Read on first use, then update from F10. No file I/O per mouse packet.
static CONFIG: LazyLock<Options> = LazyLock::new(|| {
    let data = crate::controls_ini::all();
    Options::read(|key| data.get(key).cloned())
});
static ADS: AtomicU32 = AtomicU32::new(0);
static SCOPE: AtomicU32 = AtomicU32::new(0);
static ZOOM: AtomicU8 = AtomicU8::new(0);
pub(crate) fn options() -> Options {
    let mut v = *CONFIG;
    let ads = ADS.load(Relaxed);
    let scope = SCOPE.load(Relaxed);
    if ads != 0 {
        v.ads = f32::from_bits(ads);
    }
    if scope != 0 {
        v.scope = f32::from_bits(scope);
    }
    match ZOOM.load(Relaxed) {
        1 => v.wheel_zoom = false,
        2 => v.wheel_zoom = true,
        _ => {}
    }
    v
}

pub(crate) fn keep(key: &str, value: f32) -> bool {
    if !enabled() || !value.is_finite() {
        return false;
    }
    let gain = value.clamp(0.1, if key == "aim_sensitivity" { 1.0 } else { 2.0 });
    let scroll = value >= 0.5;
    let text = match key {
        "aim_sensitivity" | "scope_sensitivity" => format!("{gain:.2}"),
        "scroll_scope_zoom" => u8::from(scroll).to_string(),
        _ => return false,
    };
    if let Err(reason) = crate::controls_ini::keep(&[(key, &text)]) {
        tracing::warn!(%reason, "Kestrel: control setting not saved");
        return false;
    }
    match key {
        "aim_sensitivity" => ADS.store(gain.to_bits(), Relaxed),
        "scope_sensitivity" => SCOPE.store(gain.to_bits(), Relaxed),
        _ => ZOOM.store(if scroll { 2 } else { 1 }, Relaxed),
    }
    true
}

// Reuse the backend's input update. Never classify a stopped camera as
// fishing, or a single cast axis as the two live reel controls.
const ROD_X: u8 = 1;
const ROD_Y: u8 = 2;
const TEXT_Y: u8 = 4;
pub(crate) fn wheel_action(horizontal: bool, hash: u32) -> u8 {
    match (horizontal, hash) {
        (true, 0x4fd4_e558) => ROD_X,
        (false, 0x95f2_f193) => ROD_Y,
        (false, 0x60c6_5eb4) => TEXT_Y,
        _ => 0,
    }
}
static ACTIONS: AtomicU8 = AtomicU8::new(0);
pub(crate) fn observe_actions(bits: u8) {
    ACTIONS.store(bits, Release);
}
fn target(bits: u8) -> reel::Target {
    if bits & (ROD_X | ROD_Y) == (ROD_X | ROD_Y) {
        reel::Target::Reel
    } else if bits & TEXT_Y != 0 {
        reel::Target::Text
    } else {
        reel::Target::Game
    }
}

static HUD: AtomicU32 = AtomicU32::new(0);
fn publish_pressure(levels: Option<[u8; 2]>) {
    let word = levels.map_or(0, |[l, r]| 0x10000 | (u32::from(l) << 8) | u32::from(r));
    if HUD.swap(word, AcqRel) != word {
        crate::tell("KN_CLASSIC_DIAL");
    }
}
pub(crate) fn levels() -> Option<[u8; 2]> {
    let v = HUD.load(Acquire);
    (v != 0).then_some([(v >> 8) as u8, v as u8])
}
static HINT: AtomicU8 = AtomicU8::new(0);
fn tell_wheel(hint: u8) {
    if HINT.swap(hint, AcqRel) != hint {
        crate::tell("KN_CLASSIC_DIAL");
    }
}
pub(crate) fn hint() -> u8 {
    HINT.load(Acquire)
}
pub(crate) fn pressure_on() -> bool {
    pressure::active()
}

static DEVICE: AtomicU8 = AtomicU8::new(0);
pub(crate) fn physical(pad: PadState) {
    let cancel =
        pad.left_trigger > 0.10 || pad.right_trigger > 0.10 || pad.buttons & (B | MENU) != 0;
    let stick = pad.right_x.abs().max(pad.right_y.abs()) > 0.12;
    DEVICE.store(u8::from(cancel) | (u8::from(stick) << 1), Relaxed);
}
static RAW: AtomicU64 = AtomicU64::new(0);
static READING_KEY: AtomicBool = AtomicBool::new(false);
static READ_TURN: AtomicBool = AtomicBool::new(false);
static MAGNIFICATION: Mutex<scopezoom::ScopeZoom> = Mutex::new(scopezoom::ScopeZoom::new());
const SELECTORS: u32 = (1 << 1) | (1 << 2);

fn assigned(b: &Bindings, vk: u8) -> bool {
    b.buttons.iter().any(|&(key, _)| key == vk)
        || b.axes.iter().any(|a| a.contains(&vk))
        || b.focus.contains(&vk)
        || b.sprint.contains(&vk)
        || b.walk.contains(&vk)
        || (vk == pressure::F5
            && ([b.aircraft_gear, b.aircraft_yaw_left, b.aircraft_yaw_right].contains(&vk)
                || crate::actions::kn_assigned(vk)))
        || [
            b.horn,
            b.handbrake,
            b.right_stick_mouse,
            b.native_actions.headlights,
            b.native_actions.quick_throw,
            b.native_actions.switch_shoulder,
            b.native_actions.dive,
            b.native_actions.vehicle_aim,
        ]
        .contains(&vk)
}
pub(super) fn f5_key(down: bool) {
    if enabled() {
        READING_KEY.store(down, Release);
    }
}

fn may_read(screen: Option<&str>) -> bool {
    matches!(
        screen,
        Some("user_pause" | "menu_pause" | "pause_menu" | "extra_pause")
    )
}

// Menus normally own the mouse. Only an explicit, unbound F5 + wheel
// gesture on a paused page may instead drive the right-stick scroll.
pub(super) fn menu_wheel(wparam: usize) -> bool {
    if !READING_KEY.load(Acquire)
        || !crate::ways::on("game_keyboard")
        || key_held(crate::keys::held(), 0x12)
        || pressure_on()
        || !may_read(crate::mouselook::menu_or_paused())
        || super::load_bindings().is_none_or(|b| assigned(&b, pressure::F5))
    {
        return false;
    }
    packet(wparam);
    true
}

// WM_MOUSEWHEEL uses MK flags in the low word. The selectors can already
// have been released by the time the next input poll arrives.
pub(super) fn packet(wparam: usize) {
    if pressure::wheel(wparam) {
        return;
    }
    let delta = (wparam >> 16) as i16;
    if delta == 0 {
        return;
    }
    if READING_KEY.load(Acquire) {
        READ_TURN.store(true, Release);
    }
    let _ = RAW.fetch_update(AcqRel, Acquire, |prev| {
        Some(reel::wheel_packet(prev, delta))
    });
}
fn clear_native_wheel() {
    *super::wheel() = super::Wheel::default();
    crate::native_actions::clear_wheel();
}
fn swallow(physical: u32) {
    super::SWALLOWED.fetch_or(physical & SELECTORS, Relaxed);
    crate::mouselook::clear_motion();
}
pub(super) fn cancel(physical: u32) {
    if !enabled() {
        return;
    }
    if pressure_on() {
        swallow(physical);
    }
    pressure::suspend();
    reel::suspend();
    RAW.store(0, Release);
    READ_TURN.store(false, Release);
    READING_KEY.store(false, Release);
    ACTIONS.store(0, Release);
    lock(&MAGNIFICATION).reset();
    steering::reset();
    reset_aim();
}

#[derive(Default)]
pub(super) struct Routed {
    movement: reel::Output,
    pub zoom_buttons: u32,
    pub wheel: i32,
    pub selectors: bool,
    pub active: bool,
}
impl Routed {
    pub fn wheel_stick(&self) -> bool {
        self.movement.driving()
    }
    pub fn stick_mode(&self, wheel: bool, manual: bool, locked: bool, radio: bool) -> u8 {
        if self.active || self.wheel_stick() {
            0
        } else {
            super::positional_mode(wheel, manual, locked, radio)
        }
    }

    pub fn apply(&self, mut pad: PadState) -> PadState {
        if self.active {
            return pressure::apply(pad);
        }
        pad.buttons |= self.zoom_buttons;
        self.movement.apply(pad)
    }
}

#[derive(Clone, Copy)]
pub(super) struct World {
    pub captured: bool,
    pub paused: bool,
    pub radial: bool,
    pub phone: Phone,
    pub seat: Seat,
    pub device: u8,
    pub scoped: bool,
}
pub(super) fn route(b: &Bindings, keys: Keys, physical: u32, now: Instant, state: World) -> Routed {
    let eligible =
        state.captured && !state.radial && state.phone == Phone::Away && state.seat == Seat::None;
    let packets = RAW.swap(0, AcqRel);
    let raw = (packets >> 32) as i32;
    let wheel = packets as i32;
    let manual = READ_TURN.swap(false, AcqRel);
    let down = keys.has(pressure::F5);
    let f5_ok = (!down && !manual) || !assigned(b, pressure::F5);
    let alt = key_held(keys, 0x12);
    let read = f5_ok && (manual || down) && !alt;
    let cancel = alt
        || [0x08, 0x09, 0x1b, b'X'].into_iter().any(|k| keys.has(k))
        || b.buttons
            .iter()
            .any(|&(key, bit)| bit & (B | MENU) != 0 && key_held(keys, key));
    let was = pressure_on();
    let active = pressure::update(
        now,
        down,
        eligible && !cancel && !state.paused && state.device & 1 == 0 && f5_ok,
        packets != 0 || manual,
    );
    if was && !active {
        swallow(physical);
    }
    let mut routed = Routed {
        active,
        selectors: active || was,
        ..Default::default()
    };
    if active || was {
        reel::suspend();
        lock(&MAGNIFICATION).reset();
        if active != was {
            clear_native_wheel();
            crate::mouselook::clear_motion();
        }
        return routed;
    }

    static START: OnceLock<Instant> = OnceLock::new();
    let us = now
        .saturating_duration_since(*START.get_or_init(|| now))
        .as_micros() as u64;
    let zoom = eligible && !state.paused && state.scoped && options().wheel_zoom;
    let direct =
        state.device & 2 != 0 || b.axes[6..10].iter().flatten().any(|&v| key_held(keys, v));
    let prior = hint();
    routed.movement = reel::poll(
        us,
        raw,
        reel::Context {
            captured_play: eligible,
            menu: state.paused,
            seat: state.seat,
            zoom,
            alt,
            read_held: read,
            direct_stick: direct,
        },
        target(ACTIONS.load(Acquire)),
    );
    let configured = if crate::ways::on("wheel_invert") {
        wheel.saturating_neg()
    } else {
        wheel
    };
    if zoom {
        let (up, down) = lock(&MAGNIFICATION).poll(configured, us);
        routed.zoom_buttons = if up {
            super::UP
        } else if down {
            super::DOWN
        } else {
            0
        };
        if wheel != 0 {
            clear_native_wheel();
        }
    } else {
        lock(&MAGNIFICATION).reset();
        routed.wheel = routed.movement.remaining_wheel(configured);
    }
    if hint() != prior && hint() != 0 {
        clear_native_wheel();
    }
    routed
}
pub(super) fn for_frame(
    b: &Bindings,
    keys: Keys,
    physical: u32,
    now: Instant,
    controlled: bool,
    phone: Phone,
) -> Routed {
    if !enabled() {
        return Routed::default();
    }
    let screen = crate::mouselook::menu_or_paused();
    let paused = screen.is_some();
    let controlled = controlled && (!paused || may_read(screen));
    let seat = if paused {
        Seat::None
    } else {
        crate::vehicle::seat()
    };
    let wants_scope = controlled
        && !paused
        && seat == Seat::None
        && phone == Phone::Away
        && (b.axes[0].iter().any(|&key| key_held(keys, key))
            || (keys.has(b'Z') && !assigned(b, b'Z')));
    request_scope(wants_scope);
    let state = World {
        captured: controlled,
        paused,
        radial: crate::mouselook::radial_wheel_active(),
        phone,
        seat,
        device: DEVICE.load(Relaxed),
        scoped: wants_scope && scoped(),
    };
    route(b, keys, physical, now, state)
}

// Title vertical FOV is observed before widening, using the existing
// publisher. A low FOV alone must never redirect the wheel.
static WANTS_VIEW: AtomicBool = AtomicBool::new(false);
static VIEW: AtomicU32 = AtomicU32::new(0);
static SCOPED_RIFLE: AtomicBool = AtomicBool::new(false);
static BUTTON: AtomicBool = AtomicBool::new(false);
static LOOK_MODE: AtomicU8 = AtomicU8::new(0);
pub(crate) fn wants_view() -> bool {
    WANTS_VIEW.load(Relaxed)
}
pub(crate) fn lens(value: f32) {
    VIEW.store(
        if value.is_finite() {
            value.to_bits()
        } else {
            0
        },
        Relaxed,
    );
}
fn request_scope(requested: bool) {
    WANTS_VIEW.store(requested, Relaxed);
    if !requested {
        lens(0.);
    }
    let known =
        requested && crate::vehicle::kn_equipped().is_some_and(|w| SCOPED_RIFLES.contains(&w));
    SCOPED_RIFLE.store(known, Relaxed);
}
fn reset_aim() {
    BUTTON.store(false, Relaxed);
    request_scope(false);
    LOOK_MODE.store(0, Relaxed);
}
fn scoped() -> bool {
    SCOPED_RIFLE.load(Relaxed) && (1.0..=SCOPE_VIEW).contains(&f32::from_bits(VIEW.load(Relaxed)))
}
pub(super) fn look_mode(on: bool, seat: Seat) {
    let v = if !on {
        0
    } else if matches!(seat, Seat::Driver | Seat::BoatDriver) {
        2
    } else if seat == Seat::None {
        1
    } else {
        0
    };
    LOOK_MODE.store(v, Relaxed);
}
pub(crate) fn button(down: bool) {
    BUTTON.store(down, Relaxed);
}
pub(crate) fn held_packet() -> bool {
    enabled()
        && BUTTON.load(Relaxed)
        && super::ignored_buttons() & (1 << 2) == 0
        && LOOK_MODE.load(Relaxed) != 0
        && !pressure_on()
}
pub(crate) fn raw_button(flags: u16) {
    if flags & 0x0008 != 0 {
        button(false);
    } else if flags & 0x0004 != 0 {
        button(true);
    }
}
pub(crate) fn mute_motion() -> bool {
    pressure_on() || reel::moving()
}
pub(crate) fn gain(
    free: (i32, i32),
    held: (i32, i32),
    driver: bool,
    zooming: bool,
    prefs: Options,
) -> [f32; 2] {
    let right = if driver {
        0.60
    } else if zooming {
        1.0
    } else {
        prefs.ads
    };
    let all = if zooming && !driver { prefs.scope } else { 1.0 };
    [
        (free.0 as f32 + held.0 as f32 * right) * all,
        (free.1 as f32 + held.1 as f32 * right) * all,
    ]
}
pub(crate) fn counts(free: (i32, i32), held: (i32, i32)) -> [f32; 2] {
    gain(
        free,
        held,
        LOOK_MODE.load(Relaxed) == 2,
        scoped(),
        options(),
    )
}
pub(crate) fn optical(scale: f32) -> f32 {
    if scoped() {
        magnified_scale(scale, Some(f32::from_bits(VIEW.load(Relaxed))))
    } else {
        scale
    }
}

// On-foot Shift is not a free-standing L3 click. When Ctrl is already
// held the combination still requests focus, even at rest.
pub(super) fn foot_shift(b: &Bindings, vk: u8, bit: u32, held: &impl Fn(u8) -> bool) -> bool {
    if bit != super::LEFT_STICK || !matches!(vk, 0x10 | 0xa0 | 0xa1) {
        return true;
    }
    b.axes[2..6].iter().flatten().copied().any(held)
        || b.buttons
            .iter()
            .any(|&(key, mask)| mask == super::RIGHT_STICK && held(key))
}

pub(super) fn phone_ctrl(b: &Bindings, keys: Keys) -> bool {
    let lean = |side| {
        b.buttons.iter().any(|&(k, m)| {
            m == B
                && super::key_sides(k)
                    .iter()
                    .any(|v| super::key_sides(side).contains(v))
        })
    };
    let shift_b = lean(0x10);
    let other = b.buttons.iter().any(|&(k, m)| {
        matches!(k, 0x11 | 0xa2 | 0xa3) && m & !(super::LEFT_STICK | super::RIGHT_STICK | B) != 0
    });
    (shift_b && key_held(keys, 0x10))
        || ((lean(0x11) || (!shift_b && !other)) && key_held(keys, 0x11))
}

pub(super) fn legacy(
    b: &Bindings,
    held: &impl Fn(u8) -> bool,
    driving: bool,
    radial: bool,
    quick_nav: bool,
    free: bool,
    pad: &mut PadState,
) {
    if free || quick_nav || crate::ways::on("bindings_only") {
        return;
    }
    // The Classic stand-in table fills gaps only. Never bind a fallback
    // over a user assignment, including the native actions and axes.
    if held(b'E') && !assigned(b, b'E') {
        pad.buttons |= if driving && !radial {
            super::LEFT_STICK
        } else {
            super::RIGHT_SHOULDER
        };
    }
    if !driving && held(b'Y') && !assigned(b, b'Y') {
        pad.buttons |= super::Y;
    }
    if held(b'C') && !assigned(b, b'C') {
        pad.right_trigger = 1.;
    }
    if held(b'Z') && !assigned(b, b'Z') {
        pad.left_trigger = 1.;
    }
}
pub(super) fn steer(raw: f32, driver: bool, now: Instant) -> f32 {
    steering::filter(raw, driver, options().steering, now)
}
pub(crate) fn preflight() -> Result<(), String> {
    if !enabled() {
        return Ok(());
    }
    let path = std::env::var_os("DARNER_MNK_BINDINGS").ok_or("No Native bindings path")?;
    let text = super::text_of(std::path::Path::new(&path)).map_err(|e| e.to_string())?;
    let (b, wrong) = super::understood(&text, false)?;
    let o = options();
    tracing::info!(horn=b.horn, focus=b.focus.len(), center=b.vehicle.auto_center.as_str(), ads=o.ads,scope=o.scope,
        scope_wheel=o.wheel_zoom, steering_ms=?o.steering,skipped=wrong.len(),f5_available=!assigned(&b,pressure::F5),
        "KN_NATIVE_KBM classic-v1 title_started=false");
    Ok(())
}
