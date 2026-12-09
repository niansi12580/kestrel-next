//! Native PC mouse cursor, drag-to-pan, wheel zoom, and click controls on the
//! title's interactive world map (build 1.0.2.1; RVAs from preferred base
//! `0x140000000`), active with mouse and keyboard (`KN_MAP_MOUSE=0` disables
//! interactive map mouse controls).
//!
//! While the world map is open (and `KN_MAP_MOUSE` is not `0` or `wheel`),
//! mouse capture is released so the OS cursor moves freely over the window:
//! - the map's reticle follows the Windows cursor 1:1;
//! - a left click (without dragging) pulses `A` (places/toggles a waypoint or
//!   selects the blip under the cursor);
//! - left-drag or middle-drag pans the map 1:1 under the cursor via the map
//!   camera's own screen-to-world raycast (`KN_MAP_DRAG_SENS`, default `2.5`;
//!   `KN_MAP_DRAG_INVERT=1`);
//! - the scroll wheel zooms smoothly around the cursor (`KN_MAP_WHEEL_INVERT=1`
//!   inverts zoom direction), and scrolling out inside an interior view exits
//!   back to the world map;
//! - middle click (without dragging) pulses `X`, right click pulses `B` (back),
//!   and thumb buttons X1/X2 pulse `LB` and `RB`.
//!
//! `KN_MAP_MOUSE=wheel` keeps mouse capture and routes only the scroll wheel to
//! trigger-based map zoom while panning remains on the keyboard.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use kn_loader::callhook::{self, Regs};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// Pad button/trigger pulses emitted by map clicks during one input poll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MapPad {
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub left_shoulder: bool,
    pub right_shoulder: bool,
    pub left_trigger: bool,
    pub right_trigger: bool,
}

const PREFERRED: usize = 0x1_4000_0000;

const MAP_MGR: usize = 0x074f_c260;
const MAP_INPUT_HANDLER_VTABLE: usize = 0x061b_ae50;
const MAP_UPDATE_ENTRY: usize = 0x0232_2ea0;
const MAP_UPDATE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const MAP_BIND_INPUT: usize = 0x0232_3df0;
const MAP_BIND_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40];
const MAP_UNBIND_INPUT: usize = 0x0232_2a20;
const MAP_UNBIND_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];
const MAP_UNBIND_CHECK: [u8; 10] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x83, 0x79, 0x48, 0x00];
const MAP_DTOR_ENTRY: usize = 0x0232_2dc0;
const MAP_DTOR_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const MAP_GET_CAM_SITE: usize = 0x0232_2ec3;
const MAP_GET_CAM_TARGET: usize = 0x0232_4020;
const MAP_CENTER_CURSOR_SITE: usize = 0x0232_3392;
const MAP_ADD_TARGET_DELTA: usize = 0x022d_aac0;
const MAP_ADD_TARGET_DELTA_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x60];
const MAP_ZOOM_STEP_PIVOT: usize = 0x022d_af20;
const MAP_ZOOM_STEP_PIVOT_PROLOGUE: [u8; 12] =
    [0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0xb9, 0xc0, 0x01, 0x00, 0x00, 0x00];
const MAP_SCREEN_NORM_TO_WORLD: usize = 0x022d_a8c0;
const MAP_SCREEN_NORM_TO_WORLD_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce];
const MAP_SET_INTERIOR_MODE: usize = 0x022d_a980;
const MAP_SET_INTERIOR_MODE_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48];
const MAP_ON_DRAG_POST: usize = 0x022c_9be0;
const MAP_ON_DRAG_POST_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x40, 0xc4, 0xe2, 0x79];
const MAP_SET_CURSOR_NORM: usize = 0x0232_46d0;
const MAP_SET_CURSOR_NORM_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50, 0xc5];
const MAP_INIT_CURSOR: usize = 0x0232_4060;
const MAP_INIT_CURSOR_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x48, 0x48, 0x89];
const MAP_SET_CURSOR_ACTIVE: usize = 0x0232_40c0;
const MAP_SET_CURSOR_ACTIVE_PROLOGUE: [u8; 8] = [0x48, 0x81, 0xc1, 0x59, 0x01, 0x00, 0x00, 0x45];
const MAP_MARK_PANNED: usize = 0x0232_4120;
const MAP_MARK_PANNED_PROLOGUE: [u8; 8] = [0x38, 0x91, 0x5b, 0x01, 0x00, 0x00, 0x75, 0x01];
const MAP_MGR_RESET_IDLE: usize = 0x022d_dfc0;
const MAP_MGR_RESET_IDLE_PROLOGUE: [u8; 8] = [0xc7, 0x81, 0xb8, 0x04, 0x00, 0x00, 0x00, 0x00];

/// The map counts as open while its handler updated within this window.
const MAP_UPDATE_STALE_US: u64 = 250_000;

const DEFAULT_MAP_DRAG_SENS: f32 = 2.5;
const MIN_MAP_DRAG_SENS: f32 = 0.05;
const MAX_MAP_DRAG_SENS: f32 = 50.0;
/// Squared client-pixel threshold before a button press becomes a drag.
const MAP_DRAG_THRESHOLD_SQ: i32 = 16;
/// Minimum pulse hold duration and poll count so the title never misses a click.
const PULSE_MIN_US: u64 = 60_000;
const PULSE_MIN_POLLS: u32 = 2;
const PULSE_MAX_US: u64 = 150_000;

const MK_LBUTTON_MASK: usize = 0x0001;
const MK_MBUTTON_MASK: usize = 0x0010;

fn var_is(name: &str, value: &str) -> bool {
    kn_core::env_var(name).is_ok_and(|v| v.trim() == value)
}

/// Interactive map mouse mode (`KN_MAP_MOUSE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapMouse {
    /// `0`: off; map navigation left exclusively to keyboard/pad.
    Off,
    /// `wheel`: mouse stays captured; only the scroll wheel zooms the map.
    Wheel,
    /// Default: cursor, click, LMB/MMB drag-to-pan, and wheel zoom at cursor.
    Full,
}

fn map_mouse(value: Option<&str>) -> MapMouse {
    match value.map(str::trim) {
        Some("0") => MapMouse::Off,
        Some(v) if v.eq_ignore_ascii_case("wheel") => MapMouse::Wheel,
        _ => MapMouse::Full,
    }
}

static MODE: LazyLock<MapMouse> =
    LazyLock::new(|| map_mouse(kn_core::env_var("KN_MAP_MOUSE").ok().as_deref()));

fn mnk_active() -> bool {
    crate::modules::gameinput::mnk::enabled() || crate::modules::gameinput::mouse::mnk_enabled()
}

/// Whether mouse interactions (full or wheel-only) are enabled on the world map.
pub(crate) fn enabled() -> bool {
    *MODE != MapMouse::Off && mnk_active()
}

/// Whether `KN_MAP_MOUSE=wheel` is active (mouse stays captured when map opens).
pub(crate) fn wheel_only() -> bool {
    enabled() && *MODE == MapMouse::Wheel
}

static WHEEL_INVERT: LazyLock<bool> = LazyLock::new(|| var_is("KN_MAP_WHEEL_INVERT", "1"));
static DRAG_INVERT: LazyLock<bool> = LazyLock::new(|| var_is("KN_MAP_DRAG_INVERT", "1"));
static DRAG_SENS: LazyLock<f32> = LazyLock::new(|| {
    kn_core::env_var("KN_MAP_DRAG_SENS")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(DEFAULT_MAP_DRAG_SENS)
        .clamp(MIN_MAP_DRAG_SENS, MAX_MAP_DRAG_SENS)
});

/// Mapped image base once the map state observers are installed (0: not hooked).
static BASE: AtomicUsize = AtomicUsize::new(0);
static INTERACTIVE_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);
static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);
static ZOOM_OK: AtomicBool = AtomicBool::new(false);
static HELPERS_OK: AtomicBool = AtomicBool::new(false);
static RAYCAST_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_ACTIVE: AtomicBool = AtomicBool::new(false);
static LOGGED_DRAG: AtomicBool = AtomicBool::new(false);
static LOGGED_ZOOM: AtomicBool = AtomicBool::new(false);

/// Normalized Windows client cursor coordinates in `[0.0, 1.0]`.
static CURSOR_NX: AtomicU32 = AtomicU32::new(0x3f00_0000);
static CURSOR_NY: AtomicU32 = AtomicU32::new(0x3f00_0000);
/// Set once the mouse moves or clicks on the open map.
static CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);
static RELEASE_CAPTURE_PENDING: AtomicBool = AtomicBool::new(false);
static WHEEL_DELTA: AtomicI32 = AtomicI32::new(0);
static DRAG_STEP: Mutex<Option<DragStep>> = Mutex::new(None);
static UI: Mutex<Ui> = Mutex::new(Ui::new());

thread_local! {
    /// Pending return addresses for in-flight `MapCam` getter calls on this thread.
    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its PE headers.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    if rva.saturating_add(expected.len()) > image_size(base) {
        return false;
    }
    // SAFETY: range verified inside the mapped image.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct AlignedVec4([f32; 4]);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct DragStep {
    prev_norm: [f32; 2],
    cur_norm: [f32; 2],
    dx_px: i32,
    dy_px: i32,
}

fn cursor_norm() -> [f32; 2] {
    [
        f32::from_bits(CURSOR_NX.load(Ordering::Relaxed)),
        f32::from_bits(CURSOR_NY.load(Ordering::Relaxed)),
    ]
}

unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    // SAFETY: validated widget holder (`+0x10`).
    let w = unsafe { ((holder + 0x10) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

unsafe fn is_widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    // SAFETY: validated `fwuiWidget*`: vtable pointer and visibility flags.
    unsafe {
        let vtbl = (w as *const u64).read_unaligned();
        if !ptr_ok(vtbl) {
            return false;
        }
        let flags = ((w + 0x148) as *const u32).read_unaligned();
        (flags & 0x400) == 0
            && ((w + 0x153) as *const u8).read() == 1
            && ((w + 0x155) as *const u8).read() == 1
    }
}

/// `handler` is the map's input handler, active and bound to input.
unsafe fn is_map_handler_bound(base: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    // SAFETY: pointer-validated; vtable, active byte (`+0x3c`), and live input binding (`+0x48`).
    unsafe {
        if (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64 {
            return false;
        }
        if ((handler + 0x3c) as *const u8).read() == 0 {
            return false;
        }
        ptr_ok(((handler + 0x48) as *const u64).read_unaligned())
    }
}

unsafe fn is_map_active_at(
    base: usize,
    handler: u64,
    map_cam_override: u64,
    recent_update: bool,
) -> bool {
    if !recent_update || !unsafe { is_map_handler_bound(base, handler) } {
        return false;
    }
    // SAFETY: `handler` validated above; checks `MapCam` visibility and viewport context `+0x1c0`.
    unsafe {
        let map_cam = if ptr_ok(map_cam_override) && (map_cam_override & 0x0f) == 0 {
            map_cam_override
        } else {
            match widget_from_holder(((handler + 0x30) as *const u64).read_unaligned()) {
                Some(cam) => cam,
                None => return false,
            }
        };
        is_widget_visible(map_cam) && ptr_ok(((map_cam + 0x1c0) as *const u64).read_unaligned())
    }
}

/// Whether the title's interactive world map is open and updating (and the F10
/// settings overlay is closed).
pub fn is_map_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || crate::settings::is_open() {
        return false;
    }
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let map_cam = LIVE_MAP_CAM.load(Ordering::Acquire) as u64;
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    // SAFETY: `BASE` is set only when build 1.0.2.1 prologues match.
    unsafe { is_map_active_at(base, handler, map_cam, recent) }
}

fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    CURSOR_ACTIVE.store(false, Ordering::Relaxed);
}

unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(handler) {
        return;
    }
    // SAFETY: pointer-validated; vtable checked before binding.
    unsafe {
        if (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64 {
            return;
        }
        if is_map_handler_bound(base, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(handler) {
        return;
    }
    // SAFETY: pointer-validated; vtable and live binding checked.
    unsafe {
        if (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64
            || !is_map_handler_bound(base, handler)
        {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + 0x30) as *const u64).read_unaligned())
            && (cam & 0x0f) == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

unsafe extern "C" fn map_unbind_or_dtor_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

/// Before the title centres the map's cursor: keep it at the Windows cursor.
unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if !enabled() || wheel_only() || crate::settings::is_open() || !CURSOR_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: `callhook`'s saved volatile registers at `call MAP_SET_CURSOR_NORM`.
    let regs = unsafe { &*regs };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    let norm = cursor_norm();
    // SAFETY: `rdx` points to the call's `[f32; 4]` cursor buffer on the stack.
    unsafe {
        (regs.rdx as *mut [f32; 2]).write_unaligned(norm);
        if HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + 0x159) as *const u8).read() == 0 {
            type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
            let set_active: SetCursorActiveFn = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            set_active(regs.rcx, 1);
        }
    }
}

unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    let after = MAP_CAM_AFTER.load(Ordering::Relaxed);
    if after == 0 {
        return;
    }
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = after as u64;
}

/// Client-pixel drag fallback to world delta for `MapCam::AddTargetDelta`,
/// rotated by map heading and scaled by zoom (`[MapCam + 0x314]`).
fn map_drag_world_delta(
    dx_px: i32,
    dy_px: i32,
    heading_deg: f32,
    zoom: f32,
    sens: f32,
    invert: bool,
) -> [f32; 2] {
    if dx_px == 0 && dy_px == 0 {
        return [0.0, 0.0];
    }
    let sign = if invert { -1.0 } else { 1.0 };
    let u = -(dx_px as f32) * sign;
    let v = (dy_px as f32) * sign;
    let safe_zoom = if zoom.is_finite() && zoom > 0.05 { zoom } else { 1.0 };
    let scale = sens / safe_zoom;
    let rad = if heading_deg.is_finite() {
        heading_deg.to_radians()
    } else {
        0.0
    };
    let (sin_h, cos_h) = rad.sin_cos();
    [(u * cos_h + v * sin_h) * scale, (v * cos_h - u * sin_h) * scale]
}

fn clamp_drag_ray_pair(prev_norm: [f32; 2], cur_norm: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let in_safe_viewport =
        |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    if in_safe_viewport(prev_norm) && in_safe_viewport(cur_norm) {
        return (prev_norm, cur_norm);
    }
    let dnx = (cur_norm[0] - prev_norm[0]).clamp(-0.8, 0.8);
    let dny = (cur_norm[1] - prev_norm[1]).clamp(-0.7, 0.7);
    (
        [0.5 - 0.5 * dnx, 0.5 - 0.5 * dny],
        [0.5 + 0.5 * dnx, 0.5 + 0.5 * dny],
    )
}

/// Projects the drag's two cursor positions through the map's own screen-to-world
/// raycast so the map pans 1:1 under the cursor across all zoom levels.
unsafe fn raycast_map_drag_world_delta(
    base: usize,
    map_cam: u64,
    prev_norm: [f32; 2],
    cur_norm: [f32; 2],
    sens: f32,
    invert: bool,
) -> Option<[f32; 2]> {
    if !RAYCAST_OK.load(Ordering::Relaxed)
        || prev_norm == cur_norm
        || !prev_norm.iter().chain(cur_norm.iter()).all(|v| v.is_finite())
    {
        return None;
    }
    // SAFETY: `map_cam` is a live `MapCam*`; prologue matched at install.
    unsafe {
        let vp_ctx = ((map_cam + 0x1c0) as *const u64).read_unaligned();
        if !ptr_ok(vp_ctx) {
            return None;
        }
        let z_plane = ((map_cam + 0x308) as *const f32).read_unaligned();
        if !z_plane.is_finite() {
            return None;
        }
        type NormToWorldFn = unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8;
        let to_world: NormToWorldFn = std::mem::transmute(base + MAP_SCREEN_NORM_TO_WORLD);
        let (safe_prev, safe_cur) = clamp_drag_ray_pair(prev_norm, cur_norm);
        let a = AlignedVec4([safe_prev[0], safe_prev[1], 0.0, 0.0]);
        let b = AlignedVec4([safe_cur[0], safe_cur[1], 0.0, 0.0]);
        let mut wa = AlignedVec4([f32::NAN; 4]);
        let mut wb = AlignedVec4([f32::NAN; 4]);
        if to_world(vp_ctx, &a.0, z_plane, &mut wa.0) == 0
            || to_world(vp_ctx, &b.0, z_plane, &mut wb.0) == 0
        {
            return None;
        }
        let sign = if invert { -1.0 } else { 1.0 };
        let user_mul = (sens / DEFAULT_MAP_DRAG_SENS) * sign;
        let dx = (wa.0[0] - wb.0[0]) * user_mul;
        let dy = (wa.0[1] - wb.0[1]) * user_mul;
        if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) || dx.hypot(dy) > 8_000.0
        {
            return None;
        }
        Some([dx, dy])
    }
}

unsafe fn ensure_map_cursor_ready(base: usize, handler: u64) {
    if !HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: live handler on the map thread; prologues matched at install.
    unsafe {
        if ((handler + 0x159) as *const u8).read() == 0 {
            type InitCursorFn = unsafe extern "C" fn(u64);
            type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
            let init_cursor: InitCursorFn = std::mem::transmute(base + MAP_INIT_CURSOR);
            let set_active: SetCursorActiveFn = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            init_cursor(handler);
            set_active(handler, 1);
        }
    }
}

/// Cancels any active camera auto-pan lerp so mouse drag takes immediate control.
unsafe fn cancel_map_pan_lerp(map_cam: u64) {
    // SAFETY: live `MapCam*` on the map thread.
    unsafe {
        if ((map_cam + 0x350) as *const u32).read_unaligned() != 0 {
            ((map_cam + 0x350) as *mut u32).write_unaligned(0);
            ((map_cam + 0x478) as *mut u32).write_unaligned(0);
        }
    }
}

unsafe fn notify_map_pan_or_zoom(base: usize, handler: u64) {
    if !HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: pointers validated before each call; prologues matched at install.
    unsafe {
        let map_mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
        if ptr_ok(map_mgr) {
            type ResetIdleFn = unsafe extern "C" fn(u64);
            let reset_idle: ResetIdleFn = std::mem::transmute(base + MAP_MGR_RESET_IDLE);
            reset_idle(map_mgr);
        }
        type MarkPannedFn = unsafe extern "C" fn(u64, u8);
        let mark_panned: MarkPannedFn = std::mem::transmute(base + MAP_MARK_PANNED);
        mark_panned(handler, 1);
    }
}

unsafe fn after_pan_or_zoom(base: usize, map_cam: u64, handler: u64) {
    if !HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: live `MapCam*` and handler; prologues matched at install.
    unsafe {
        ((map_cam + 0x48b) as *mut u8).write(2);
        type OnDragPostFn = unsafe extern "C" fn(u64);
        let on_drag_post: OnDragPostFn = std::mem::transmute(base + MAP_ON_DRAG_POST);
        on_drag_post(map_cam);
        notify_map_pan_or_zoom(base, handler);
    }
}

fn take_map_inputs() -> (Option<DragStep>, i32) {
    (lock(&DRAG_STEP).take(), WHEEL_DELTA.swap(0, Ordering::AcqRel))
}

/// Runs on the title's map thread right after the `MapCam` getter returns:
/// positions the map reticle at the Windows cursor and applies queued drag & zoom.
unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        crate::hook_return_lost("the map camera hook (mapmouse)");
    };
    // SAFETY: `after_stub`'s return-address slot on the stack.
    unsafe { *slot = ret };

    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !enabled() || !ptr_ok(rax) || (rax & 0x0f) != 0 {
        let _ = take_map_inputs();
        return;
    }
    LIVE_MAP_CAM.store(rax as usize, Ordering::Release);
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    // SAFETY: both pointers validated before reading map state.
    if !unsafe { is_map_active_at(base, handler, rax, true) } {
        let _ = take_map_inputs();
        return;
    }
    LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
    if !LOGGED_ACTIVE.swap(true, Ordering::Relaxed) {
        tracing::info!("mouse and keyboard: world map opened (cursor, click, drag-to-pan, and wheel zoom active)");
    }
    // While the map open transition is still animating, preserve queued inputs.
    // SAFETY: `rax` is a validated live `MapCam*`.
    if unsafe { ((rax + 0x450) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let (drag_step, wheel_delta) = take_map_inputs();
    let mouse_cursor = !wheel_only() && CURSOR_ACTIVE.load(Ordering::Relaxed);
    if !mouse_cursor && drag_step.is_none() && wheel_delta == 0 {
        return;
    }

    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `handler` and `rax` validated this frame; helper prologues matched at install.
        unsafe {
            if HELPERS_OK.load(Ordering::Relaxed) && mouse_cursor {
                ensure_map_cursor_ready(base, handler);
                // Prevent blip magnet snap from pulling the map away from the mouse cursor.
                ((rax + 0x48b) as *mut u8).write(2);
                let norm = cursor_norm();
                type SetCursorNormFn = unsafe extern "C" fn(u64, *const [f32; 2]);
                type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
                let set_norm: SetCursorNormFn = std::mem::transmute(base + MAP_SET_CURSOR_NORM);
                let set_active: SetCursorActiveFn =
                    std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }

            if let Some(drag) = drag_step {
                ensure_map_cursor_ready(base, handler);
                cancel_map_pan_lerp(rax);
                let (sens, invert) = (*DRAG_SENS, *DRAG_INVERT);
                let world =
                    raycast_map_drag_world_delta(base, rax, drag.prev_norm, drag.cur_norm, sens, invert)
                        .unwrap_or_else(|| {
                            let heading = ((rax + 0x238) as *const f32).read_unaligned();
                            let zoom = ((rax + 0x314) as *const f32).read_unaligned();
                            map_drag_world_delta(drag.dx_px, drag.dy_px, heading, zoom, sens, invert)
                        });
                if world[0].is_finite() && world[1].is_finite() && (world[0] != 0.0 || world[1] != 0.0)
                {
                    let delta = AlignedVec4([world[0], world[1], 0.0, 0.0]);
                    type AddTargetDeltaFn = unsafe extern "C" fn(u64, *const [f32; 4]) -> u8;
                    let add_delta: AddTargetDeltaFn =
                        std::mem::transmute(base + MAP_ADD_TARGET_DELTA);
                    let _ = add_delta(rax, &delta.0);
                    after_pan_or_zoom(base, rax, handler);
                    if !LOGGED_DRAG.swap(true, Ordering::Relaxed) {
                        tracing::info!(
                            dx_px = drag.dx_px,
                            dy_px = drag.dy_px,
                            world_dx = world[0],
                            world_dy = world[1],
                            "mouse and keyboard: map dragged"
                        );
                    }
                }
            }

            if wheel_delta != 0 && ZOOM_OK.load(Ordering::Relaxed) {
                ensure_map_cursor_ready(base, handler);
                cancel_map_pan_lerp(rax);
                let in_interior = ((rax + 0x3cc) as *const u8).read() != 0;
                if in_interior {
                    if wheel_delta < 0 && HELPERS_OK.load(Ordering::Relaxed) {
                        let map_mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
                        let locked =
                            ptr_ok(map_mgr) && ((map_mgr + 0x486) as *const u8).read() != 0;
                        if !locked {
                            type SetInteriorFn = unsafe extern "C" fn(u64, u8, u8);
                            type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
                            let set_interior: SetInteriorFn =
                                std::mem::transmute(base + MAP_SET_INTERIOR_MODE);
                            let set_active: SetCursorActiveFn =
                                std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                            set_interior(rax, 0, 1);
                            set_active(handler, 1);
                            notify_map_pan_or_zoom(base, handler);
                        }
                    }
                } else {
                    let steps = (wheel_delta as f32 / 120.0).clamp(-12.0, 12.0);
                    let factor = 1.24_f32.powf(steps);
                    if factor.is_finite() && factor > 0.0 {
                        let [nx, ny] = cursor_norm();
                        let pivot = AlignedVec4([nx, ny, 0.0, 0.0]);
                        type ZoomStepPivotFn =
                            unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8;
                        let zoom_step: ZoomStepPivotFn =
                            std::mem::transmute(base + MAP_ZOOM_STEP_PIVOT);
                        let _ = zoom_step(rax, factor, &pivot.0);
                        after_pan_or_zoom(base, rax, handler);
                        if !LOGGED_ZOOM.swap(true, Ordering::Relaxed) {
                            tracing::info!(
                                wheel_delta,
                                factor,
                                nx,
                                ny,
                                "mouse and keyboard: map zoomed at cursor"
                            );
                        }
                    }
                }
            }
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    A,
    B,
    X,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
}

#[derive(Clone, Copy, Debug)]
struct Pulse {
    press: Press,
    start_us: u64,
    polls: u32,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    origin: (i32, i32),
    last: (i32, i32),
    last_norm: [f32; 2],
    dragged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptureOp {
    None,
    Set,
    Release,
}

#[derive(Debug)]
struct Ui {
    on_map: bool,
    win_capture: bool,
    lmb: Option<Held>,
    mmb: Option<Held>,
    swallow_lmb: bool,
    swallow_mmb: bool,
    swallow_rmb: bool,
    pulses: Vec<Pulse>,
}

impl Ui {
    const fn new() -> Self {
        Self {
            on_map: false,
            win_capture: false,
            lmb: None,
            mmb: None,
            swallow_lmb: false,
            swallow_mmb: false,
            swallow_rmb: false,
            pulses: Vec::new(),
        }
    }

    /// Marks Win32 capture for release without calling `ReleaseCapture` under `UI`'s lock
    /// (`ReleaseCapture` synchronously dispatches `WM_CAPTURECHANGED` on the window thread).
    fn take_release_capture(&mut self) -> CaptureOp {
        if self.win_capture {
            self.win_capture = false;
            CaptureOp::Release
        } else {
            CaptureOp::None
        }
    }

    /// Drops stale held state if `WM_MOUSEMOVE`'s `wparam` reports the button
    /// was already released outside our message stream.
    fn reconcile_button_mask(&mut self, wparam: usize) -> CaptureOp {
        if self.lmb.is_some() && (wparam & MK_LBUTTON_MASK) == 0 {
            self.lmb = None;
        }
        if self.mmb.is_some() && (wparam & MK_MBUTTON_MASK) == 0 {
            self.mmb = None;
        }
        if self.lmb.is_none() && self.mmb.is_none() {
            self.take_release_capture()
        } else {
            CaptureOp::None
        }
    }

    fn push(&mut self, press: Press, now: u64) {
        self.pulses.retain(|p| p.press != press);
        self.pulses.push(Pulse {
            press,
            start_us: now,
            polls: 0,
        });
    }

    fn sync(&mut self, on_map: bool, down_buttons: (bool, bool, bool)) -> (bool, CaptureOp) {
        let mut cap = CaptureOp::None;
        if on_map != self.on_map {
            cap = self.take_release_capture();
            *self = Self::new();
            self.on_map = on_map;
            if on_map {
                (self.swallow_lmb, self.swallow_rmb, self.swallow_mmb) = down_buttons;
            }
        }
        (on_map, cap)
    }

    fn moved(&mut self, x: i32, y: i32, norm: [f32; 2]) -> Option<(i32, i32, [f32; 2])> {
        let mut out = None;
        for held in [self.lmb.as_mut(), self.mmb.as_mut()].into_iter().flatten() {
            let step = if held.dragged {
                Some((x - held.last.0, y - held.last.1, held.last_norm))
            } else {
                let (dx, dy) = (x - held.origin.0, y - held.origin.1);
                (dx * dx + dy * dy >= MAP_DRAG_THRESHOLD_SQ).then(|| {
                    held.dragged = true;
                    (dx, dy, held.last_norm)
                })
            };
            if held.dragged {
                held.last = (x, y);
                held.last_norm = norm;
            }
            if out.is_none() {
                out = step;
            }
        }
        out
    }
}

fn client_norm(hwnd: HWND, x: i32, y: i32) -> Option<[f32; 2]> {
    if hwnd.is_null() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: plain query on a live window.
    if unsafe { wm::GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    (w > 0 && h > 0).then(|| {
        [
            (x as f32 / w as f32).clamp(0.0, 1.0),
            (y as f32 / h as f32).clamp(0.0, 1.0),
        ]
    })
}

fn queue_drag(dx: i32, dy: i32, prev_norm: [f32; 2], cur_norm: [f32; 2]) {
    let mut step = lock(&DRAG_STEP);
    match step.as_mut() {
        Some(s) => {
            s.cur_norm = cur_norm;
            s.dx_px = s.dx_px.saturating_add(dx);
            s.dy_px = s.dy_px.saturating_add(dy);
        }
        None => {
            *step = Some(DragStep {
                prev_norm,
                cur_norm,
                dx_px: dx,
                dy_px: dy,
            })
        }
    }
}

fn async_mouse_buttons_down() -> (bool, bool, bool) {
    // SAFETY: plain Win32 key-state queries.
    unsafe {
        (
            km::GetAsyncKeyState(0x01) < 0,
            km::GetAsyncKeyState(0x02) < 0,
            km::GetAsyncKeyState(0x04) < 0,
        )
    }
}

/// Pure lock-isolated message state machine returning any deferred Win32 capture operation
/// so `SetCapture` / `ReleaseCapture` (which synchronously dispatch `WM_CAPTURECHANGED` to
/// `WndProc`) never execute while `UI` or `DRAG_STEP` is held.
fn process_message_state(
    can_capture_hwnd: bool,
    on_map_now: bool,
    down_buttons: (bool, bool, bool),
    pre_norm: Option<[f32; 2]>,
    message: u32,
    wparam: usize,
    lparam: isize,
    now: u64,
) -> CaptureOp {
    let (x, y) = (
        (lparam & 0xffff) as i16 as i32,
        ((lparam >> 16) & 0xffff) as i16 as i32,
    );
    let mut cap_op;
    let mut clear_drag_step = false;
    let mut queued_drag = None;

    {
        let mut ui = lock(&UI);
        let (active, sync_cap) = ui.sync(on_map_now, down_buttons);
        cap_op = sync_cap;
        if !active {
            if cap_op == CaptureOp::Release {
                clear_drag_step = true;
            }
        } else {
            match message {
                wm::WM_CANCELMODE | wm::WM_CAPTURECHANGED => {
                    ui.lmb = None;
                    ui.mmb = None;
                    ui.win_capture = false;
                    clear_drag_step = true;
                }
                wm::WM_MOUSEMOVE => {
                    if !wheel_only() {
                        let rec_cap = ui.reconcile_button_mask(wparam);
                        if rec_cap != CaptureOp::None {
                            cap_op = rec_cap;
                        }
                        if let Some(norm) = pre_norm {
                            CURSOR_NX.store(norm[0].to_bits(), Ordering::Relaxed);
                            CURSOR_NY.store(norm[1].to_bits(), Ordering::Relaxed);
                            CURSOR_ACTIVE.store(true, Ordering::Relaxed);
                            if let Some((dx, dy, prev_norm)) = ui.moved(x, y, norm)
                                && (dx != 0 || dy != 0)
                            {
                                queued_drag = Some((dx, dy, prev_norm, norm));
                            }
                        }
                    }
                }
                wm::WM_LBUTTONDOWN | wm::WM_MBUTTONDOWN if !wheel_only() => {
                    let norm = pre_norm.unwrap_or_else(cursor_norm);
                    CURSOR_NX.store(norm[0].to_bits(), Ordering::Relaxed);
                    CURSOR_NY.store(norm[1].to_bits(), Ordering::Relaxed);
                    CURSOR_ACTIVE.store(true, Ordering::Relaxed);
                    let held = Some(Held {
                        origin: (x, y),
                        last: (x, y),
                        last_norm: norm,
                        dragged: false,
                    });
                    let accepted = if message == wm::WM_LBUTTONDOWN {
                        if !ui.swallow_lmb {
                            ui.lmb = held;
                            true
                        } else {
                            false
                        }
                    } else if !ui.swallow_mmb {
                        ui.mmb = held;
                        true
                    } else {
                        false
                    };
                    if accepted && !ui.win_capture && can_capture_hwnd {
                        ui.win_capture = true;
                        cap_op = CaptureOp::Set;
                    }
                }
                wm::WM_LBUTTONUP if !wheel_only() => {
                    ui.swallow_lmb = false;
                    if let Some(held) = ui.lmb.take()
                        && !held.dragged
                    {
                        ui.push(Press::A, now);
                    }
                    if ui.lmb.is_none() && ui.mmb.is_none() {
                        let rel = ui.take_release_capture();
                        if rel != CaptureOp::None {
                            cap_op = rel;
                        }
                    }
                }
                wm::WM_MBUTTONUP if !wheel_only() => {
                    ui.swallow_mmb = false;
                    if let Some(held) = ui.mmb.take()
                        && !held.dragged
                    {
                        ui.push(Press::X, now);
                    }
                    if ui.lmb.is_none() && ui.mmb.is_none() {
                        let rel = ui.take_release_capture();
                        if rel != CaptureOp::None {
                            cap_op = rel;
                        }
                    }
                }
                wm::WM_RBUTTONDOWN if !wheel_only() => {
                    if !ui.swallow_rmb {
                        ui.push(Press::B, now);
                    }
                }
                wm::WM_RBUTTONUP if !wheel_only() => ui.swallow_rmb = false,
                wm::WM_XBUTTONDOWN if !wheel_only() => match (wparam >> 16) & 0xffff {
                    1 => ui.push(Press::LeftShoulder, now),
                    2 => ui.push(Press::RightShoulder, now),
                    _ => {}
                },
                wm::WM_MOUSEWHEEL => {
                    let delta = wheel_delta(wparam, *WHEEL_INVERT);
                    let only_wheel = *MODE == MapMouse::Wheel;
                    if !only_wheel {
                        CURSOR_ACTIVE.store(true, Ordering::Relaxed);
                    }
                    if ZOOM_OK.load(Ordering::Relaxed) && !only_wheel {
                        WHEEL_DELTA.fetch_add(delta, Ordering::Relaxed);
                    } else if let Some(press) = wheel_press(delta) {
                        ui.push(press, now);
                    }
                }
                _ => {}
            }
        }
    }

    if clear_drag_step {
        *lock(&DRAG_STEP) = None;
    }
    if let Some((dx, dy, prev_norm, norm)) = queued_drag {
        queue_drag(dx, dy, prev_norm, norm);
    }
    cap_op
}

/// Observes Win32 mouse messages on the title window while the world map is open.
pub(crate) fn on_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    if !enabled() || !INTERACTIVE_HOOKED.load(Ordering::Relaxed) {
        return;
    }
    if RELEASE_CAPTURE_PENDING.swap(false, Ordering::AcqRel) {
        // SAFETY: window thread with zero locks held; synchronous `WM_CAPTURECHANGED` is safe.
        unsafe {
            let _ = km::ReleaseCapture();
        }
    }
    let on_map_now = is_map_active();
    let down_buttons = if on_map_now {
        async_mouse_buttons_down()
    } else {
        (false, false, false)
    };
    let (x, y) = (
        (lparam & 0xffff) as i16 as i32,
        ((lparam >> 16) & 0xffff) as i16 as i32,
    );
    let pre_norm = if on_map_now
        && matches!(
            message,
            wm::WM_MOUSEMOVE | wm::WM_LBUTTONDOWN | wm::WM_MBUTTONDOWN
        )
    {
        client_norm(hwnd, x, y)
    } else {
        None
    };

    let cap_op = process_message_state(
        !hwnd.is_null(),
        on_map_now,
        down_buttons,
        pre_norm,
        message,
        wparam,
        lparam,
        now_us(),
    );

    // Execute Win32 capture changes strictly AFTER `UI` and `DRAG_STEP` are unlocked,
    // because `SetCapture` / `ReleaseCapture` synchronously re-enter `WndProc` with
    // `WM_CAPTURECHANGED` on the same thread.
    match cap_op {
        CaptureOp::None => {}
        CaptureOp::Set => unsafe {
            km::SetCapture(hwnd);
        },
        CaptureOp::Release => unsafe {
            let _ = km::ReleaseCapture();
        },
    }
}

fn wheel_delta(wparam: usize, invert: bool) -> i32 {
    let delta = i32::from(((wparam >> 16) & 0xffff) as i16);
    if invert { -delta } else { delta }
}

fn wheel_press(delta: i32) -> Option<Press> {
    match delta.signum() {
        1 => Some(Press::RightTrigger),
        -1 => Some(Press::LeftTrigger),
        _ => None,
    }
}

/// Clears held map-mouse drags and queued deltas when the window loses focus.
pub(crate) fn on_focus_lost() {
    let cap_op = {
        let mut ui = lock(&UI);
        let on_map = ui.on_map;
        let cap = ui.take_release_capture();
        *ui = Ui::new();
        ui.on_map = on_map;
        cap
    };
    *lock(&DRAG_STEP) = None;
    WHEEL_DELTA.store(0, Ordering::Relaxed);
    if cap_op == CaptureOp::Release {
        // SAFETY: `on_focus_lost` runs on the window thread with all locks dropped.
        unsafe {
            let _ = km::ReleaseCapture();
        }
    }
}

/// Drains one input poll's active map button/trigger pulses.
pub(crate) fn pad() -> MapPad {
    let mut pad = MapPad::default();
    if !enabled() || !INTERACTIVE_HOOKED.load(Ordering::Relaxed) {
        return pad;
    }
    let on_map_now = is_map_active();
    let down_buttons = if on_map_now {
        async_mouse_buttons_down()
    } else {
        (false, false, false)
    };
    let (active, cap_op) = {
        let mut ui = lock(&UI);
        let (active, cap_op) = ui.sync(on_map_now, down_buttons);
        if active {
            let now = now_us();
            ui.pulses.retain(|p| {
                let age = now.saturating_sub(p.start_us);
                age < PULSE_MAX_US && (age < PULSE_MIN_US || p.polls < PULSE_MIN_POLLS)
            });
            for p in &mut ui.pulses {
                p.polls += 1;
                match p.press {
                    Press::A => pad.a = true,
                    Press::B => pad.b = true,
                    Press::X => pad.x = true,
                    Press::LeftShoulder => pad.left_shoulder = true,
                    Press::RightShoulder => pad.right_shoulder = true,
                    Press::LeftTrigger => pad.left_trigger = true,
                    Press::RightTrigger => pad.right_trigger = true,
                }
            }
        }
        (active, cap_op)
    };
    if !active && cap_op == CaptureOp::Release {
        *lock(&DRAG_STEP) = None;
        RELEASE_CAPTURE_PENDING.store(true, Ordering::Release);
    }
    pad
}

/// Installs the world-map state observers and (unless `KN_MAP_MOUSE=0`) the
/// interactive map cursor, drag-to-pan, and wheel-zoom hooks for build 1.0.2.1.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if !bytes_match(base, MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE)
        || !bytes_match(base, MAP_BIND_INPUT, &MAP_BIND_PROLOGUE)
        || !bytes_match(base, MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE)
    {
        tracing::info!("mouse and keyboard: map functions differ from build 1.0.2.1: map mouse inactive");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: caller guarantees `base` is mapped and no title thread runs yet.
    if let Err(e) =
        unsafe { callhook::hook_entry(base + MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE, map_update_entered) }
    {
        BASE.store(0, Ordering::Release);
        tracing::warn!(error = %e, "mouse and keyboard: map update hook not placed");
        return;
    }
    // SAFETY: as above; prologues checked.
    unsafe {
        if let Err(e) = callhook::hook_entry(base + MAP_BIND_INPUT, &MAP_BIND_PROLOGUE, map_bind_entered)
        {
            tracing::warn!(error = %e, "mouse and keyboard: map bind hook not placed");
        }
        if bytes_match(base, MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK)
            && let Err(e) = callhook::hook_entry(
                base + MAP_UNBIND_INPUT,
                &MAP_UNBIND_PROLOGUE,
                map_unbind_or_dtor_entered,
            )
        {
            tracing::warn!(error = %e, "mouse and keyboard: map unbind hook not placed");
        }
        if let Err(e) =
            callhook::hook_entry(base + MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE, map_unbind_or_dtor_entered)
        {
            tracing::warn!(error = %e, "mouse and keyboard: map destructor hook not placed");
        }
    }
    if *MODE == MapMouse::Off {
        tracing::info!("mouse and keyboard: map mouse disabled (KN_MAP_MOUSE=0)");
        return;
    }
    INTERACTIVE_HOOKED.store(true, Ordering::Release);
    if !bytes_match(base, MAP_ADD_TARGET_DELTA, &MAP_ADD_TARGET_DELTA_PROLOGUE) {
        tracing::warn!(
            "mouse and keyboard: map pan function differs: clicks only, no cursor, drag, or wheel zoom"
        );
        return;
    }
    let stub = match callhook::after_stub(map_cam_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "mouse and keyboard: map cursor, drag, and zoom off (after_stub failed)");
            return;
        }
    };
    MAP_CAM_AFTER.store(stub, Ordering::Relaxed);
    // SAFETY: caller's promise; `redirect_call` verifies the call target.
    if let Err(e) = unsafe {
        callhook::redirect_call(
            base + MAP_GET_CAM_SITE,
            base + MAP_GET_CAM_TARGET,
            map_get_cam_before,
        )
    } {
        tracing::warn!(error = %e, "mouse and keyboard: map cursor, drag, and zoom off (call site differs)");
        return;
    }
    let zoom_ok = bytes_match(base, MAP_ZOOM_STEP_PIVOT, &MAP_ZOOM_STEP_PIVOT_PROLOGUE);
    ZOOM_OK.store(zoom_ok, Ordering::Release);
    let raycast_ok =
        bytes_match(base, MAP_SCREEN_NORM_TO_WORLD, &MAP_SCREEN_NORM_TO_WORLD_PROLOGUE);
    RAYCAST_OK.store(raycast_ok, Ordering::Release);
    let helpers_ok = bytes_match(base, MAP_SET_INTERIOR_MODE, &MAP_SET_INTERIOR_MODE_PROLOGUE)
        && bytes_match(base, MAP_ON_DRAG_POST, &MAP_ON_DRAG_POST_PROLOGUE)
        && bytes_match(base, MAP_SET_CURSOR_NORM, &MAP_SET_CURSOR_NORM_PROLOGUE)
        && bytes_match(base, MAP_INIT_CURSOR, &MAP_INIT_CURSOR_PROLOGUE)
        && bytes_match(base, MAP_SET_CURSOR_ACTIVE, &MAP_SET_CURSOR_ACTIVE_PROLOGUE)
        && bytes_match(base, MAP_MARK_PANNED, &MAP_MARK_PANNED_PROLOGUE)
        && bytes_match(base, MAP_MGR_RESET_IDLE, &MAP_MGR_RESET_IDLE_PROLOGUE);
    HELPERS_OK.store(helpers_ok, Ordering::Release);
    let cursor_kept = helpers_ok
        // SAFETY: caller's promise; `redirect_call` verifies the call target.
        && match unsafe {
            callhook::redirect_call(
                base + MAP_CENTER_CURSOR_SITE,
                base + MAP_SET_CURSOR_NORM,
                map_center_cursor_before,
            )
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "mouse and keyboard: map cursor centring hook not placed");
                false
            }
        };
    tracing::info!(
        at = format_args!("{:#x}", PREFERRED + MAP_GET_CAM_SITE),
        zoom_ok,
        raycast_ok,
        helpers_ok,
        cursor_kept,
        drag_sens = *DRAG_SENS,
        "mouse and keyboard: map mouse hooks installed (click = A, drag pans, wheel zooms, right click = B)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_mouse_is_full_unless_set_to_0_or_wheel() {
        assert_eq!(map_mouse(None), MapMouse::Full);
        assert_eq!(map_mouse(Some("")), MapMouse::Full);
        assert_eq!(map_mouse(Some("1")), MapMouse::Full);
        assert_eq!(map_mouse(Some(" 0 ")), MapMouse::Off);
        assert_eq!(map_mouse(Some("wheel")), MapMouse::Wheel);
        assert_eq!(map_mouse(Some("Wheel ")), MapMouse::Wheel);
    }

    #[test]
    fn wheel_message_parses_delta_and_trigger_direction() {
        let wparam = |delta: i16| usize::from(delta as u16) << 16;
        assert_eq!(wheel_delta(wparam(120), false), 120);
        assert_eq!(wheel_delta(wparam(-120), false), -120);
        assert_eq!(wheel_delta(wparam(120) | 0x0001, false), 120);
        assert_eq!(wheel_delta(wparam(360), false), 360);
        assert_eq!(wheel_delta(wparam(-30), false), -30);
        assert_eq!(wheel_delta(wparam(120), true), -120);
        assert_eq!(wheel_delta(wparam(-240), true), 240);
        assert_eq!(wheel_press(120), Some(Press::RightTrigger));
        assert_eq!(wheel_press(-120), Some(Press::LeftTrigger));
        assert_eq!(wheel_press(0), None);

        let mut ui = Ui::new();
        ui.push(Press::RightTrigger, 0);
        ui.push(Press::RightTrigger, 10);
        assert_eq!(ui.pulses.len(), 1);
        assert_eq!(ui.pulses[0].start_us, 10);
    }

    #[test]
    fn short_press_does_not_drag_while_longer_move_drags_and_steps() {
        let mut ui = Ui::new();
        ui.lmb = Some(Held {
            origin: (100, 100),
            last: (100, 100),
            last_norm: [0.5, 0.5],
            dragged: false,
        });
        assert_eq!(ui.moved(102, 102, [0.5, 0.5]), None);
        assert!(!ui.lmb.unwrap().dragged);

        ui.lmb = Some(Held {
            origin: (100, 100),
            last: (100, 100),
            last_norm: [0.1, 0.1],
            dragged: false,
        });
        assert_eq!(ui.moved(105, 100, [0.2, 0.1]), Some((5, 0, [0.1, 0.1])));
        assert_eq!(ui.moved(107, 103, [0.3, 0.2]), Some((2, 3, [0.2, 0.1])));
    }

    #[test]
    fn released_button_mask_clears_stale_drag_on_mousemove() {
        let mut ui = Ui::new();
        ui.win_capture = true;
        ui.lmb = Some(Held {
            origin: (50, 50),
            last: (70, 50),
            last_norm: [0.4, 0.5],
            dragged: true,
        });
        assert_eq!(ui.reconcile_button_mask(MK_LBUTTON_MASK), CaptureOp::None);
        assert!(ui.lmb.is_some());
        assert_eq!(ui.reconcile_button_mask(0), CaptureOp::Release);
        assert!(ui.lmb.is_none());
        assert!(!ui.win_capture);
    }

    #[test]
    fn synchronous_reentrant_capturechanged_on_release_or_mousemove_never_deadlocks() {
        // Simulates Win32 `SetCapture` / `ReleaseCapture` synchronously re-entering
        // `WndProc` -> `process_message_state(WM_CAPTURECHANGED)` on the same thread.
        let dispatch_with_reentrant_win32 =
            |on_map: bool, pre_norm: Option<[f32; 2]>, msg: u32, wparam: usize, x: i16, y: i16| {
                let lparam = ((y as u16 as isize) << 16) | (x as u16 as isize);
                let op = process_message_state(
                    true,
                    on_map,
                    (false, false, false),
                    pre_norm,
                    msg,
                    wparam,
                    lparam,
                    1_000,
                );
                if matches!(op, CaptureOp::Set | CaptureOp::Release) {
                    // Must acquire `UI` and `DRAG_STEP` cleanly on the same thread without deadlocking.
                    assert!(UI.try_lock().is_ok(), "UI mutex must not be held across SetCapture/ReleaseCapture");
                    assert!(
                        DRAG_STEP.try_lock().is_ok(),
                        "DRAG_STEP mutex must not be held across SetCapture/ReleaseCapture"
                    );
                    if op == CaptureOp::Release {
                        let nested = process_message_state(
                            true,
                            on_map,
                            (false, false, false),
                            None,
                            wm::WM_CAPTURECHANGED,
                            0,
                            0,
                            1_001,
                        );
                        assert_eq!(nested, CaptureOp::None);
                    }
                }
                op
            };

        // 1. LMB drag -> LMB release -> synchronous WM_CAPTURECHANGED.
        *lock(&UI) = Ui::new();
        *lock(&DRAG_STEP) = None;
        assert_eq!(
            dispatch_with_reentrant_win32(true, Some([0.4, 0.4]), wm::WM_LBUTTONDOWN, MK_LBUTTON_MASK, 100, 100),
            CaptureOp::Set
        );
        assert_eq!(
            dispatch_with_reentrant_win32(true, Some([0.5, 0.5]), wm::WM_MOUSEMOVE, MK_LBUTTON_MASK, 120, 120),
            CaptureOp::None
        );
        assert!(lock(&DRAG_STEP).is_some());
        assert_eq!(
            dispatch_with_reentrant_win32(true, None, wm::WM_LBUTTONUP, 0, 120, 120),
            CaptureOp::Release
        );

        // 2. Missed button-up outside window -> WM_MOUSEMOVE with wparam=0 -> synchronous WM_CAPTURECHANGED.
        assert_eq!(
            dispatch_with_reentrant_win32(true, Some([0.5, 0.5]), wm::WM_LBUTTONDOWN, MK_LBUTTON_MASK, 120, 120),
            CaptureOp::Set
        );
        assert_eq!(
            dispatch_with_reentrant_win32(true, Some([0.6, 0.6]), wm::WM_MOUSEMOVE, 0, 140, 140),
            CaptureOp::Release
        );

        // 3. Map closing while button still held -> synchronous WM_CAPTURECHANGED.
        assert_eq!(
            dispatch_with_reentrant_win32(true, Some([0.5, 0.5]), wm::WM_MBUTTONDOWN, MK_MBUTTON_MASK, 100, 100),
            CaptureOp::Set
        );
        assert_eq!(
            dispatch_with_reentrant_win32(false, None, wm::WM_MOUSEMOVE, 0, 100, 100),
            CaptureOp::Release
        );
    }

    #[test]
    fn drag_fallback_rotates_with_map_heading() {
        let d = map_drag_world_delta(10, 0, 0.0, 1.0, 1.0, false);
        assert!((d[0] + 10.0).abs() < 1e-4 && d[1].abs() < 1e-4);
        let d = map_drag_world_delta(10, 0, 90.0, 1.0, 1.0, false);
        assert!(d[0].abs() < 1e-3 && (d[1] - 10.0).abs() < 1e-3);
    }
}
