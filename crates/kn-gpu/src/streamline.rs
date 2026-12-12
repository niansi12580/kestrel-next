// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted for Kestrel-Next (2026-12-13) from VODKA v0.7.0 by the VODKA
// and Larp contributors, https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d
// See THIRD-PARTY-NOTICES.md for attribution, changes and SDK terms.
//! Optional Streamline 2.14.16 production runtime. Callers do not link it.
//! Only the selected D3D12 device can opt in. The title, command queues,
//! saves and all non-DLSS presentation paths remain Kestrel's. No OTA.
//! The Streamline proxy, not the internal pacer, owns a DLSS-G present.

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{
    AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource};
use windows::core::Interface;

/// Streamline 2.14.16, the SDK these structures are from.
const SDK_VERSION: u64 = (2 << 48) | (14 << 32) | (16 << 16) | 0xfedc;

const FEATURE_REFLEX: u32 = 3;
const FEATURE_PCL: u32 = 4;
const FEATURE_DLSS_G: u32 = 1000;

/// `PreferenceFlags`.
const DISABLE_CL_STATE_TRACKING: u64 = 1 << 0;
const USE_MANUAL_HOOKING: u64 = 1 << 2;
/// Needed for slSetTagForFrame (tags by frame token); without it every tag is refused.
const USE_FRAME_BASED_RESOURCE_TAGGING: u64 = 1 << 7;
/// `PreferenceFlags::eDisableDebugText`: keep Streamline's on-screen debug text off.
const DISABLE_DEBUG_TEXT: u64 = 1 << 1;
// Ask for an independent factory proxy, leaving the native factory untouched.
const USE_DXGI_FACTORY_PROXY: u64 = 1 << 5;

const RESULT_OK: i32 = 0;
/// `sl::Result::eWarnOutOfVRAM` in Streamline v2.14.16 (`sl_result.h`: 39; 24 is `eErrorExceptionHandler`).
const RESULT_WARN_OUT_OF_VRAM: i32 = 39;

/// Both `slDLSSGSetOptions` and `slDLSSGGetState` still succeed and populate
/// state when returning `eWarnOutOfVRAM` (39) on tight-VRAM cards (e.g. 8 GB
/// GPUs past ~7 GB used). Treating 39 as a failure caused the stuck-FG watchdog
/// to kill working DLSS Frame Generation every 90 presents.
#[inline]
const fn dlssg_result_ok(result: i32) -> bool {
    result == RESULT_OK || result == RESULT_WARN_OUT_OF_VRAM
}

const BUFFER_DEPTH: u32 = 0;
const BUFFER_MOTION_VECTORS: u32 = 1;
const BUFFER_HUDLESS: u32 = 2;

/// `ResourceLifecycle::eOnlyValidNow`: Streamline copies the resource on
/// the list it is tagged with.
const ONLY_VALID_NOW: u32 = 0;

/// `DLSSGFlags::eRetainResourcesWhenOff`.
const RETAIN_RESOURCES_WHEN_OFF: u32 = 1 << 3;

const INVALID_FLOAT: f32 = f32::MAX;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `sl::BaseStructure`.
#[repr(C)]
struct Base {
    next: *mut c_void,
    kind: Guid,
    version: usize,
}

impl Base {
    const fn new(kind: Guid, version: usize) -> Self {
        Base {
            next: std::ptr::null_mut(),
            kind,
            version,
        }
    }
}

#[repr(C)]
struct Preferences {
    base: Base,
    show_console: bool,
    log_level: u32,
    paths_to_plugins: *const *const u16,
    num_paths_to_plugins: u32,
    path_to_logs_and_data: *const u16,
    allocate_callback: *const c_void,
    release_callback: *const c_void,
    log_message_callback: Option<unsafe extern "C" fn(u32, *const c_char)>,
    flags: u64,
    features_to_load: *const u32,
    num_features_to_load: u32,
    application_id: u32,
    engine: u32,
    engine_version: *const c_char,
    project_id: *const c_char,
    render_api: u32,
}

/// `sl::AdapterInfo`.
#[repr(C)]
struct AdapterInfo {
    base: Base,
    device_luid: *mut u8,
    device_luid_size_in_bytes: u32,
    vk_physical_device: *mut c_void,
}

#[repr(C)]
struct Viewport {
    base: Base,
    value: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Extent {
    pub top: u32,
    pub left: u32,
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
struct Resource {
    base: Base,
    kind: u8,
    native: *mut c_void,
    memory: *mut c_void,
    view: *mut c_void,
    state: u32,
    width: u32,
    height: u32,
    native_format: u32,
    mip_levels: u32,
    array_layers: u32,
    gpu_virtual_address: u64,
    flags: u32,
    usage: u32,
    internal_flags: u16,
    reserved: u16,
}

#[repr(C)]
struct ResourceTag {
    base: Base,
    resource: *mut Resource,
    kind: u32,
    lifecycle: u32,
    extent: Extent,
}

/// `sl::Constants` (version 2). Matrices are row-major, without jitter.
#[repr(C)]
pub(crate) struct Constants {
    base: Base,
    pub view_to_clip: [[f32; 4]; 4],
    pub clip_to_view: [[f32; 4]; 4],
    pub clip_to_lens_clip: [[f32; 4]; 4],
    pub clip_to_prev_clip: [[f32; 4]; 4],
    pub prev_clip_to_clip: [[f32; 4]; 4],
    /// In render pixels.
    pub jitter: [f32; 2],
    pub mvec_scale: [f32; 2],
    pub pinhole_offset: [f32; 2],
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
    pub near: f32,
    pub far: f32,
    /// Vertical, radians.
    pub fov: f32,
    pub aspect: f32,
    motion_vectors_invalid_value: f32,
    pub depth_inverted: u8,
    pub camera_motion_included: u8,
    pub motion_vectors_3d: u8,
    pub reset: u8,
    pub orthographic: u8,
    pub motion_vectors_dilated: u8,
    pub motion_vectors_jittered: u8,
    pub min_relative_linear_depth_object_separation: f32,
}

impl Default for Constants {
    fn default() -> Self {
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        Constants {
            base: Base::new(
                Guid(
                    0xdcd35ad7,
                    0x4e4a,
                    0x4bad,
                    [0xa9, 0x0c, 0xe0, 0xc4, 0x9e, 0xb2, 0x3a, 0xfe],
                ),
                2,
            ),
            view_to_clip: identity,
            clip_to_view: identity,
            clip_to_lens_clip: identity,
            clip_to_prev_clip: identity,
            prev_clip_to_clip: identity,
            jitter: [0.0; 2],
            mvec_scale: [1.0; 2],
            pinhole_offset: [0.0; 2],
            position: [0.0; 3],
            up: [0.0, 1.0, 0.0],
            right: [1.0, 0.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            near: INVALID_FLOAT,
            far: INVALID_FLOAT,
            fov: INVALID_FLOAT,
            aspect: INVALID_FLOAT,
            motion_vectors_invalid_value: INVALID_FLOAT,
            depth_inverted: 0,
            camera_motion_included: 1,
            motion_vectors_3d: 0,
            reset: 0,
            orthographic: 0,
            motion_vectors_dilated: 0,
            motion_vectors_jittered: 0,
            min_relative_linear_depth_object_separation: 40.0,
        }
    }
}

/// `sl::DLSSGOptions` (version 5).
#[repr(C)]
struct DlssgOptions {
    base: Base,
    mode: u32,
    num_frames_to_generate: u32,
    flags: u32,
    dynamic_res_width: u32,
    dynamic_res_height: u32,
    num_back_buffers: u32,
    mvec_depth_width: u32,
    mvec_depth_height: u32,
    color_width: u32,
    color_height: u32,
    color_buffer_format: u32,
    mvec_buffer_format: u32,
    depth_buffer_format: u32,
    hudless_buffer_format: u32,
    ui_buffer_format: u32,
    on_error_callback: *const c_void,
    reserved15: u8,
    queue_parallelism_mode: u32,
    enable_user_interface_recomposition: u8,
    dynamic_target_frame_rate: f32,
}

/// `sl::DLSSGState` (version 4).
#[repr(C)]
struct DlssgState {
    base: Base,
    estimated_vram_usage_in_bytes: u64,
    status: u32,
    min_width_or_height: u32,
    num_frames_actually_presented: u32,
    num_frames_to_generate_max: u32,
    reserved4: u8,
    is_vsync_support_available: u8,
    inputs_processing_completion_fence: *mut c_void,
    last_present_inputs_processing_completion_fence_value: u64,
    is_dynamic_mfg_supported: u8,
}

/// `sl::ReflexOptions`.
#[repr(C)]
struct ReflexOptions {
    base: Base,
    mode: u32,
    frame_limit_us: u32,
    use_markers_to_optimize: bool,
    virtual_key: u16,
    id_thread: u32,
}

const _: () = {
    assert!(size_of::<Base>() == 32);
    assert!(size_of::<Preferences>() == 144);
    assert!(size_of::<Viewport>() == 40);
    assert!(size_of::<AdapterInfo>() == 56);
    assert!(size_of::<Resource>() == 112);
    assert!(size_of::<ResourceTag>() == 64);
    assert!(size_of::<Constants>() == 456);
    assert!(size_of::<DlssgOptions>() == 120);
    assert!(size_of::<DlssgState>() == 88);
    assert!(size_of::<ReflexOptions>() == 48);
    // Offsets verified against the x64 SDK with MSVC, not just total size.
    assert!(std::mem::offset_of!(Preferences, flags) == 88);
    assert!(std::mem::offset_of!(Preferences, project_id) == 128);
    assert!(std::mem::offset_of!(Preferences, render_api) == 136);
    assert!(std::mem::offset_of!(Resource, native) == 40);
    assert!(std::mem::offset_of!(Resource, state) == 64);
    assert!(std::mem::offset_of!(ResourceTag, extent) == 48);
    assert!(std::mem::offset_of!(Constants, mvec_scale) == 360);
    assert!(std::mem::offset_of!(Constants, depth_inverted) == 444);
    assert!(std::mem::offset_of!(Constants, min_relative_linear_depth_object_separation) == 452);
    assert!(std::mem::offset_of!(DlssgOptions, on_error_callback) == 96);
    assert!(std::mem::offset_of!(DlssgOptions, queue_parallelism_mode) == 108);
    assert!(std::mem::offset_of!(DlssgOptions, dynamic_target_frame_rate) == 116);
    assert!(std::mem::offset_of!(DlssgState, num_frames_actually_presented) == 48);
    assert!(std::mem::offset_of!(DlssgState, inputs_processing_completion_fence) == 64);
    assert!(std::mem::offset_of!(ReflexOptions, use_markers_to_optimize) == 40);
    assert!(std::mem::offset_of!(ReflexOptions, id_thread) == 44);
};

type Token = *const c_void;

type Upgrade = unsafe extern "C" fn(*mut *mut c_void) -> i32;
type Native = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32;
type Free = unsafe extern "C" fn(u32, *const Viewport) -> i32;

struct Api {
    // Keep the proxy device alive for the lifetime of its command queues.
    queue_device: ID3D12Device,
    graphics_proxy: OnceLock<windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue>,
    native: Native,
    free: Free,
    upgrade_interface: Upgrade,
    new_frame_token: unsafe extern "C" fn(*mut Token, *const u32) -> i32,
    set_constants: unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32,
    set_tag_for_frame: unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32,
    dlssg_set_options: unsafe extern "C" fn(*const Viewport, *const DlssgOptions) -> i32,
    dlssg_get_state: unsafe extern "C" fn(*const Viewport, *mut DlssgState, *const DlssgOptions) -> i32,
    reflex_set_options: unsafe extern "C" fn(*const ReflexOptions) -> i32,
    reflex_sleep: unsafe extern "C" fn(Token) -> i32,
    pcl_set_marker: unsafe extern "C" fn(u32, Token) -> i32,
}

mod diagnostic;
mod dxgi;
mod selection;
pub use diagnostic::diagnose;
pub(crate) use dxgi::{create_queue, make_swap};

type SetDevice = unsafe extern "C" fn(*mut c_void) -> i32;
type FeatureFunction = unsafe extern "C" fn(u32, *const c_char, *mut *mut c_void) -> i32;
type FeatureSupported = unsafe extern "C" fn(u32, *const AdapterInfo) -> i32;
type Shutdown = unsafe extern "C" fn() -> i32;
struct Core {
    native: Native,
    free: Free,
    shutdown: Shutdown,
    supported: FeatureSupported,
    set_device: SetDevice,
    feature_function: FeatureFunction,
    upgrade_interface: Upgrade,
    new_frame_token: unsafe extern "C" fn(*mut Token, *const u32) -> i32,
    set_constants: unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32,
    set_tag_for_frame: unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32,
    dir: std::path::PathBuf,
}

static CORE: OnceLock<Result<Core, String>> = OnceLock::new();
static API: OnceLock<Result<Api, String>> = OnceLock::new();

// Never conflate a loaded SDK, a device with support, and an actual proxy.
// A failed factory upgrade must not send a single frame down the SL path.
const UNBOUND: u32 = 0;
const PREPARED: u32 = 1;
const PRESENTING: u32 = 2;
const FALLBACK: u32 = 3;
static PHASE: AtomicU32 = AtomicU32::new(UNBOUND);

/// Run once, on a normal gameplay launch only. The SDK requires slInit
/// before the first DirectX call, but the GPU is not selected until later.
pub fn preflight() {
    let Some(request) = selection::requested() else { return };
    match CORE.get_or_init(load) {
        Ok(_) => tracing::info!(
            ?request,
            "Streamline 2.14.16: runtime ready; waiting for the actual D3D12 adapter"
        ),
        Err(why) => tracing::warn!(?request, %why, "Streamline unavailable; keeping the built-in path"),
    }
}

pub(crate) fn models() -> Option<&'static std::path::Path> {
    // NGX and Streamline must use the same model directory for this device.
    // Never change the legacy NGX search path on an unsupported host.
    if !ready() {
        return None;
    }
    Some(CORE.get()?.as_ref().ok()?.dir.as_path())
}

pub(crate) fn ready() -> bool {
    matches!(PHASE.load(Acquire), PREPARED | PRESENTING)
}

pub(crate) fn active() -> bool {
    PHASE.load(Acquire) == PRESENTING
}

fn api() -> Option<&'static Api> {
    if !ready() {
        return None;
    }
    API.get()?.as_ref().ok()
}

fn supported_adapter(vendor: Option<u32>, fsr_selected: bool) -> bool {
    vendor == Some(0x10de) && !fsr_selected
}

/// Only publish the function table after checking the selected adapter, not
/// the machine's list of GPUs. Failed probes are shut down before NGX init.
pub(crate) fn bind(device: &ID3D12Device, vendor: Option<u32>) {
    let Some(Ok(core)) = CORE.get() else { return };
    API.get_or_init(|| {
        let result = if supported_adapter(vendor, crate::dlssfg::fsr_selected()) {
            attach(core, device)
        } else {
            Err("the active adapter or the user's FSR selection does not use DLSS-G".to_owned())
        };
        if let Err(why) = &result {
            // SAFETY: initialization succeeded; no caller can yet see an API.
            unsafe { (core.shutdown)() };
            tracing::info!(%why, "Streamline skipped; using the existing device path");
        }
        result
    });
    if matches!(API.get(), Some(Ok(_))) {
        let _ = PHASE.compare_exchange(UNBOUND, PREPARED, Release, Relaxed);
        tracing::info!("Streamline: DLSS-G and Reflex supported on the active NVIDIA adapter");
    }
}

fn fallback(reason: &str) {
    // Do not shut down the SDK behind existing device/NGX references or
    // replace a live swap chain. Use native presentation from the start.
    let _ = reflex_mode(0);
    PHASE.store(FALLBACK, Release);
    crate::reflex::backend_changed();
    tracing::warn!(
        reason,
        "Streamline: switching to legacy NGX/NVAPI before the first Present"
    );
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(Some(0)).collect()
}

unsafe extern "C" fn log_message(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: Streamline's terminated message, for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    match kind {
        2 => tracing::error!("Streamline: {text}"),
        1 => tracing::warn!("Streamline: {text}"),
        _ => tracing::debug!("Streamline: {text}"),
    }
}

fn load() -> Result<Core, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let dir = selection::folder()?;
    let interposer = dir.join("sl.interposer.dll");
    if !interposer.is_file() {
        return Err(format!("no {}", interposer.display()));
    }
    verify_signature(&interposer)?;
    let path = wide(interposer.as_os_str());
    // SAFETY: a terminated full path to a signed library.
    let module = unsafe {
        LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(format!("{} would not load", interposer.display()));
    }
    let export = |name: &CStr| {
        // SAFETY: a loaded module and a terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *mut c_void)
            .ok_or_else(|| format!("sl.interposer.dll has no {}", name.to_string_lossy()))
    };
    type Init = unsafe extern "C" fn(*const Preferences, u64) -> i32;
    // SAFETY: each export is Streamline's function of that name, with its
    // signature from the SDK's `sl_core_api.h`.
    let (
        sl_init,
        shutdown,
        supported,
        set_device,
        feature_function,
        upgrade_interface,
        native,
        free,
        new_frame_token,
        set_constants,
        set_tag_for_frame,
    ) = unsafe {
        (
            std::mem::transmute::<*mut c_void, Init>(export(c"slInit")?),
            std::mem::transmute::<*mut c_void, Shutdown>(export(c"slShutdown")?),
            std::mem::transmute::<*mut c_void, FeatureSupported>(export(c"slIsFeatureSupported")?),
            std::mem::transmute::<*mut c_void, SetDevice>(export(c"slSetD3DDevice")?),
            std::mem::transmute::<*mut c_void, FeatureFunction>(export(c"slGetFeatureFunction")?),
            std::mem::transmute::<*mut c_void, Upgrade>(export(c"slUpgradeInterface")?),
            std::mem::transmute::<*mut c_void, Native>(export(c"slGetNativeInterface")?),
            std::mem::transmute::<*mut c_void, Free>(export(c"slFreeResources")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Token, *const u32) -> i32>(export(
                c"slGetNewFrameToken",
            )?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32>(
                export(c"slSetConstants")?,
            ),
            std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32,
            >(export(c"slSetTagForFrame")?),
        )
    };
    // Kept for the run: Streamline may read the preferences' strings later.
    // The SDK and NGX share a single version-matched production folder.
    let path = Box::leak(wide(dir.as_os_str()).into_boxed_slice()).as_ptr();
    let paths = Box::leak(Box::new([path]));
    let features: &'static [u32; 3] = &[FEATURE_DLSS_G, FEATURE_REFLEX, FEATURE_PCL];
    let preferences = Preferences {
        base: Base::new(
            Guid(
                0x1ca10965,
                0xbf8e,
                0x432b,
                [0x8d, 0xa1, 0x67, 0x16, 0xd8, 0x79, 0xfb, 0x14],
            ),
            1,
        ),
        show_console: false,
        log_level: 1,
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: std::ptr::null(),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(log_message),
        // No over-the-air updates: only the signed files in the folder.
        flags: USE_MANUAL_HOOKING
            | USE_DXGI_FACTORY_PROXY
            | DISABLE_CL_STATE_TRACKING
            | USE_FRAME_BASED_RESOURCE_TAGGING
            | DISABLE_DEBUG_TEXT,
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: 0,
        engine_version: c"1.0".as_ptr(),
        project_id: crate::dlss::PROJECT.as_ptr(),
        render_api: 1,
    };
    // SAFETY: preferences of the SDK's layout, alive for the call (its
    // pointers for the run).
    let result = unsafe { sl_init(&preferences, SDK_VERSION) };
    if result != 0 {
        return Err(format!("slInit: result {result} ({})", support_reason(result)));
    }

    Ok(Core {
        shutdown,
        supported,
        set_device,
        feature_function,
        upgrade_interface,
        native,
        free,
        new_frame_token,
        set_constants,
        set_tag_for_frame,
        dir,
    })
}

fn support_reason(code: i32) -> &'static str {
    match code {
        2 => "update the NVIDIA graphics driver",
        3 => "update Windows",
        4 => "enable Hardware-accelerated GPU scheduling (HAGS) in Windows and reboot",
        6 | 7 | 32 => "unsupported on the selected GPU",
        8 | 31 | 34 | 36 => "check the production plugins and driver",
        _ => "see NVIDIA Streamline sl_result.h",
    }
}

fn check_support(supported: FeatureSupported, device: &ID3D12Device) -> Result<(), String> {
    // Frame generation on this card, system and driver, before anything
    // is made for it: the card the host device is on.
    // SAFETY: the host device.
    let mut luid = unsafe { device.GetAdapterLuid() };
    let adapter = AdapterInfo {
        base: Base::new(
            Guid(
                0x0677315f,
                0xa746,
                0x4492,
                [0x9f, 0x42, 0xcb, 0x61, 0x42, 0xc9, 0xc3, 0xd4],
            ),
            1,
        ),
        device_luid: std::ptr::from_mut(&mut luid).cast(),
        device_luid_size_in_bytes: size_of_val(&luid) as u32,
        vk_physical_device: std::ptr::null_mut(),
    };
    for (feature, name) in [(FEATURE_DLSS_G, "DLSS-G"), (FEATURE_REFLEX, "Reflex")] {
        // SAFETY: adapter description of the SDK's layout, alive for this call.
        let result = unsafe { supported(feature, &adapter) };
        if result != RESULT_OK {
            return Err(format!(
                "{name}: {} (slIsFeatureSupported {result})",
                support_reason(result)
            ));
        }
    }
    Ok(())
}

fn attach(core: &Core, device: &ID3D12Device) -> Result<Api, String> {
    let Core {
        supported,
        set_device,
        feature_function,
        upgrade_interface,
        native,
        free,
        new_frame_token,
        set_constants,
        set_tag_for_frame,
        ..
    } = *core;
    check_support(supported, device)?;
    // SAFETY: the host device, which lives as long as the process.
    let result = unsafe { set_device(device.as_raw()) };
    if result != 0 {
        return Err(format!("slSetD3DDevice: result {result}"));
    }
    // Feature functions must resolve before any proxy or timing
    // marker becomes visible to the rest of the application.
    let function = |feature: u32, name: &CStr| {
        let mut f = std::ptr::null_mut();
        // SAFETY: a feature number, a terminated name and the out pointer.
        let result = unsafe { feature_function(feature, name.as_ptr(), &mut f) };
        if result != 0 || f.is_null() {
            Err(format!(
                "{}: result {result} (is its plugin in the folder?)",
                name.to_string_lossy()
            ))
        } else {
            Ok(f)
        }
    };
    // SAFETY: each is the feature's function of that name, with its
    // signature from the SDK's `sl_dlss_g.h`, `sl_reflex.h` and `sl_pcl.h`.
    let api = unsafe {
        Api {
            queue_device: dxgi::upgrade(device, upgrade_interface)?,
            graphics_proxy: OnceLock::new(),
            native,
            free,
            upgrade_interface,
            new_frame_token,
            set_constants,
            set_tag_for_frame,
            dlssg_set_options: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(*const Viewport, *const DlssgOptions) -> i32,
            >(function(FEATURE_DLSS_G, c"slDLSSGSetOptions")?),
            dlssg_get_state: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(*const Viewport, *mut DlssgState, *const DlssgOptions) -> i32,
            >(function(FEATURE_DLSS_G, c"slDLSSGGetState")?),
            reflex_set_options: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const ReflexOptions) -> i32>(
                function(FEATURE_REFLEX, c"slReflexSetOptions")?,
            ),
            reflex_sleep: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Token) -> i32>(function(
                FEATURE_REFLEX,
                c"slReflexSleep",
            )?),
            pcl_set_marker: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32, Token) -> i32>(function(
                FEATURE_PCL,
                c"slPCLSetMarker",
            )?),
        }
    };
    Ok(api)
}

/// Checks the Authenticode signature of `path` (`WinVerifyTrust`, no
/// prompt, no revocation lookup).
fn verify_signature(path: &std::path::Path) -> Result<(), String> {
    #[repr(C)]
    struct FileInfo {
        size: u32,
        path: *const u16,
        file: *mut c_void,
        subject: *const Guid,
    }
    #[repr(C)]
    struct TrustData {
        size: u32,
        policy_callback_data: *mut c_void,
        sip_client_data: *mut c_void,
        ui_choice: u32,
        revocation_checks: u32,
        union_choice: u32,
        file: *mut FileInfo,
        state_action: u32,
        state_data: *mut c_void,
        url_reference: *const u16,
        provider_flags: u32,
        ui_context: u32,
        signature_settings: *mut c_void,
    }
    #[link(name = "wintrust")]
    unsafe extern "system" {
        fn WinVerifyTrust(window: *mut c_void, action: *const Guid, data: *mut TrustData) -> i32;
    }
    const GENERIC_VERIFY_V2: Guid = Guid(
        0x00aac56b,
        0xcd44,
        0x11d0,
        [0x8c, 0xc2, 0x00, 0xc0, 0x4f, 0xc2, 0x95, 0xee],
    );
    let name = wide(path.as_os_str());
    let mut file = FileInfo {
        size: size_of::<FileInfo>() as u32,
        path: name.as_ptr(),
        file: std::ptr::null_mut(),
        subject: std::ptr::null(),
    };
    let mut data = TrustData {
        size: size_of::<TrustData>() as u32,
        policy_callback_data: std::ptr::null_mut(),
        sip_client_data: std::ptr::null_mut(),
        ui_choice: 2,         // WTD_UI_NONE
        revocation_checks: 0, // WTD_REVOKE_NONE
        union_choice: 1,      // WTD_CHOICE_FILE
        file: &mut file,
        state_action: 1, // WTD_STATEACTION_VERIFY
        state_data: std::ptr::null_mut(),
        url_reference: std::ptr::null(),
        provider_flags: 0x10, // WTD_REVOCATION_CHECK_NONE
        ui_context: 0,
        signature_settings: std::ptr::null_mut(),
    };
    // SAFETY: structures of the layouts `wintrust.h` gives, alive for the
    // calls; the state is closed again.
    let status = unsafe {
        let status = WinVerifyTrust(std::ptr::null_mut(), &GENERIC_VERIFY_V2, &mut data);
        data.state_action = 2; // WTD_STATEACTION_CLOSE
        WinVerifyTrust(std::ptr::null_mut(), &GENERIC_VERIFY_V2, &mut data);
        status
    };
    if status != 0 {
        return Err(format!(
            "{} is not validly signed (WinVerifyTrust {:#010x})",
            path.display(),
            status as u32
        ));
    }
    Ok(())
}

fn token(api: &Api, frame: u64) -> Option<Token> {
    let index = (frame as u32).max(1);
    let mut token: Token = std::ptr::null();
    // SAFETY: the out pointer and the frame's number.
    let result = unsafe { (api.new_frame_token)(&mut token, &index) };
    (result == 0 && !token.is_null()).then_some(token)
}

fn viewport() -> Viewport {
    Viewport {
        base: Base::new(
            Guid(
                0x171b6435,
                0x9b3c,
                0x4fc8,
                [0x99, 0x94, 0xfb, 0xe5, 0x25, 0x69, 0xaa, 0xa4],
            ),
            1,
        ),
        value: 0,
    }
}

/// Results other than success, said once each per call.
fn said(call: &'static str, result: i32) {
    use std::sync::Mutex;
    static SAID: Mutex<Vec<(&str, i32)>> = Mutex::new(Vec::new());
    if result == 0 {
        return;
    }
    let mut seen = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(call, result)) {
        seen.push((call, result));
        tracing::warn!(
            result,
            "Streamline: {call} did not succeed (sl_result.h; said once per result)"
        );
    }
}

/// Reflex's mode through Streamline: 0 off, 1 low latency, 2 with boost.
/// False if Streamline refused it.
pub(crate) fn reflex_mode(mode: u32) -> bool {
    let Some(api) = api() else { return false };
    let options = ReflexOptions {
        base: Base::new(
            Guid(
                0xf03af81a,
                0x6d0b,
                0x4902,
                [0xa6, 0x51, 0xc4, 0x96, 0x5e, 0x21, 0x54, 0x34],
            ),
            1,
        ),
        mode,
        frame_limit_us: 0,
        use_markers_to_optimize: false, // SDK default; independent of sending PCL markers.
        virtual_key: 0,
        id_thread: 0,
    };
    // SAFETY: options of the SDK's layout, alive for the call.
    let result = unsafe { (api.reflex_set_options)(&options) };
    said("slReflexSetOptions", result);
    result == 0
}

/// Reflex's sleep before the simulation of frame `frame`.
pub(crate) fn reflex_sleep(frame: u64) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    // SAFETY: a token Streamline gave.
    let result = unsafe { (api.reflex_sleep)(token) };
    said("slReflexSleep", result);
    result == 0
}

/// A latency marker (`PCLMarker`: 0 simulation start .. 5 present end) for
/// frame `frame`.
pub(crate) fn marker(kind: u32, frame: u64) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    // SAFETY: a marker of the enum and a token Streamline gave.
    let result = unsafe { (api.pcl_set_marker)(kind, token) };
    said("slPCLSetMarker", result);
    result == 0
}

/// The camera of frame `frame`.
pub(crate) fn set_constants(frame: u64, constants: &Constants) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    let viewport = viewport();
    // SAFETY: constants of the SDK's layout and a token Streamline gave.
    let result = unsafe { (api.set_constants)(constants, token, &viewport) };
    said("slSetConstants", result);
    result == 0
}

/// One of frame `frame`'s inputs: a texture of ours in legacy state
/// `state`, and the part of it the frame uses.
pub(crate) struct Tag<'a> {
    pub texture: &'a ID3D12Resource,
    pub state: u32,
    pub extent: Extent,
}

/// Tags frame `frame`'s depth, motion vectors and (if there is one) its
/// HUD-less picture on `list`, which runs before its present: Streamline
/// copies each there.
pub(crate) fn tag(
    frame: u64,
    list: &ID3D12GraphicsCommandList,
    depth: Tag,
    vectors: Tag,
    hudless: Option<Tag>,
) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    let resource = |t: &Tag| {
        // SAFETY: a live texture of ours.
        let desc = unsafe { t.texture.GetDesc() };
        Resource {
            base: Base::new(
                Guid(
                    0x3a9d70cf,
                    0x2418,
                    0x4b72,
                    [0x83, 0x91, 0x13, 0xf8, 0x72, 0x1c, 0x72, 0x61],
                ),
                1,
            ),
            kind: 0,
            native: t.texture.as_raw(),
            memory: std::ptr::null_mut(),
            view: std::ptr::null_mut(),
            state: t.state,
            width: desc.Width as u32,
            height: desc.Height,
            native_format: desc.Format.0 as u32,
            mip_levels: u32::from(desc.MipLevels),
            array_layers: u32::from(desc.DepthOrArraySize),
            gpu_virtual_address: 0,
            flags: desc.Flags.0 as u32,
            usage: 0,
            internal_flags: 0,
            reserved: 0,
        }
    };
    let mut inputs = [
        Some((resource(&depth), BUFFER_DEPTH, depth.extent)),
        Some((resource(&vectors), BUFFER_MOTION_VECTORS, vectors.extent)),
        hudless.as_ref().map(|h| (resource(h), BUFFER_HUDLESS, h.extent)),
    ];
    let mut tags = std::array::from_fn::<ResourceTag, 3, _>(|_| ResourceTag {
        base: Base::new(
            Guid(
                0x4c6a5aad,
                0xb445,
                0x496c,
                [0x87, 0xff, 0x1a, 0xf3, 0x84, 0x5b, 0xe6, 0x53],
            ),
            1,
        ),
        resource: std::ptr::null_mut(),
        kind: 0,
        lifecycle: ONLY_VALID_NOW,
        extent: Extent::default(),
    });
    let mut count = 0usize;
    for (r, kind, extent) in inputs.iter_mut().flatten() {
        tags[count] = ResourceTag {
            base: Base::new(
                Guid(
                    0x4c6a5aad,
                    0xb445,
                    0x496c,
                    [0x87, 0xff, 0x1a, 0xf3, 0x84, 0x5b, 0xe6, 0x53],
                ),
                1,
            ),
            resource: r,
            kind: *kind,
            lifecycle: ONLY_VALID_NOW,
            extent: *extent,
        };
        count += 1;
    }
    let viewport = viewport();
    // SAFETY: tags of the SDK's layout over stack resources alive for the call;
    // an open list of ours.
    let result = unsafe { (api.set_tag_for_frame)(token, &viewport, tags.as_ptr(), count as u32, list.as_raw()) };
    said("slSetTagForFrame", result);
    result == 0
}

/// The DLSS-G options last given: 0 for none yet, else 1 + mode * 8 +
/// frames generated.
static GIVEN: AtomicU32 = AtomicU32::new(0);
/// If Streamline rejected a higher requested `num_frames_to_generate` (e.g.
/// 3x/4x on a card whose driver caps DLSS-G at 2x), remember the stepped-down
/// maximum so we don't churn `slDLSSGSetOptions` on every present.
static STEPPED_DOWN_MAX: AtomicU32 = AtomicU32::new(0);

/// Hard ceiling recorded if `slDLSSGSetOptions` explicitly refused a higher
/// requested frame count on this card/driver.
pub(crate) fn stepped_down_max() -> Option<u32> {
    let cap = STEPPED_DOWN_MAX.load(Relaxed);
    (cap > 0).then_some(cap)
}

/// DLSS-G on (`count` frames generated to each of the title's) or off,
/// for the presents after this; given only where it changes. Its resources
/// are kept while it is off, so it comes back without a stall.
/// Returns `Some(active_count)` on success (possibly stepped down to what the
/// card supports), or `None` if Streamline refused even 1 generated frame.
pub(crate) fn dlssg(on: bool, count: u32) -> Option<u32> {
    let api = api()?;
    let requested = count.clamp(1, 3);
    let effective = if on {
        let cap = STEPPED_DOWN_MAX.load(Relaxed);
        if cap > 0 { requested.min(cap) } else { requested }
    } else {
        requested
    };
    let key = 1 + u32::from(on) * 8 + effective;
    if GIVEN.load(Relaxed) == key {
        return Some(effective);
    }
    let viewport = viewport();
    let mut try_count = effective;
    loop {
        let options = DlssgOptions {
            base: Base::new(
                Guid(
                    0xfac5f1cb,
                    0x2dfd,
                    0x4f36,
                    [0xa1, 0xe6, 0x3a, 0x9e, 0x86, 0x52, 0x56, 0xc5],
                ),
                5,
            ),
            mode: u32::from(on),
            num_frames_to_generate: try_count,
            flags: RETAIN_RESOURCES_WHEN_OFF,
            dynamic_res_width: 0,
            dynamic_res_height: 0,
            num_back_buffers: 0,
            mvec_depth_width: 0,
            mvec_depth_height: 0,
            color_width: 0,
            color_height: 0,
            color_buffer_format: 0,
            mvec_buffer_format: 0,
            depth_buffer_format: 0,
            hudless_buffer_format: 0,
            ui_buffer_format: 0,
            on_error_callback: std::ptr::null(),
            reserved15: 2,
            queue_parallelism_mode: 0,
            enable_user_interface_recomposition: 0,
            dynamic_target_frame_rate: 0.0,
        };
        // SAFETY: options of the SDK's layout, alive for the call.
        let result = unsafe { (api.dlssg_set_options)(&viewport, &options) };
        if dlssg_result_ok(result) {
            if on && try_count < requested {
                STEPPED_DOWN_MAX.store(try_count, Relaxed);
                tracing::info!(
                    requested,
                    active = try_count,
                    "Streamline: stepped DLSS-G generated frame count down to what this card supports"
                );
            }
            GIVEN.store(1 + u32::from(on) * 8 + try_count, Relaxed);
            tracing::debug!(on, count = try_count, result, "Streamline: DLSS-G options given");
            return Some(try_count);
        }
        if on && try_count > 1 {
            try_count -= 1;
            continue;
        }
        said("slDLSSGSetOptions", result);
        return None;
    }
}

/// Permanent disable or resize, never a short pause. Called exclusively
/// on the presenting thread, once Off was accepted and lists were drained.
pub(crate) fn release_resources() {
    if let Some(api) = api() {
        // SAFETY: a live viewport on the presenter, no queued tag list pending.
        let result = unsafe { (api.free)(FEATURE_DLSS_G, &viewport()) };
        said("slFreeResources", result);
    }
    GIVEN.store(0, Relaxed);
}

static MIN_SIDE: AtomicU32 = AtomicU32::new(0);
pub(crate) fn resolution_ok(size: [u32; 2]) -> bool {
    let min = MIN_SIDE.load(Relaxed);
    size[0] >= min && size[1] >= min
}

/// Reports the previous Present once, not an FPS multiplier estimate.
pub(crate) fn dlssg_state() -> Option<(u32, u32, u32)> {
    let api = api()?;
    let mut state = DlssgState {
        base: Base::new(
            Guid(
                0xcc8ac8e1,
                0xa179,
                0x44f5,
                [0x97, 0xfa, 0xe7, 0x41, 0x12, 0xf9, 0xbc, 0x61],
            ),
            4,
        ),
        estimated_vram_usage_in_bytes: 0,
        status: 0,
        min_width_or_height: 0,
        num_frames_actually_presented: 0,
        num_frames_to_generate_max: 0,
        reserved4: 0,
        is_vsync_support_available: 0,
        inputs_processing_completion_fence: std::ptr::null_mut(),
        last_present_inputs_processing_completion_fence_value: 0,
        is_dynamic_mfg_supported: 0,
    };
    let viewport = viewport();
    // SAFETY: a state of the SDK's layout for it to write; no options.
    let result = unsafe { (api.dlssg_get_state)(&viewport, &mut state, std::ptr::null()) };
    if dlssg_result_ok(result) {
        MIN_SIDE.store(state.min_width_or_height, Relaxed);
        if state.status != 0 {
            static SEEN: AtomicU32 = AtomicU32::new(0);
            if SEEN.fetch_or(state.status, Relaxed) & state.status != state.status {
                tracing::warn!(
                    status = format_args!("{:#x}", state.status),
                    min_side = state.min_width_or_height,
                    "Streamline DLSS-G status flags: 1 resolution, 2 Reflex, 4 HDR format, 8 camera, 16 back-buffer index"
                );
            }
        }
        if result == RESULT_WARN_OUT_OF_VRAM {
            static WARNED_VRAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED_VRAM.swap(true, Relaxed) {
                tracing::info!(
                    estimated_vram_mb = state.estimated_vram_usage_in_bytes >> 20,
                    status = format_args!("{:#x}", state.status),
                    presented = state.num_frames_actually_presented,
                    "Streamline: slDLSSGGetState returned eWarnOutOfVRAM (39); keeping DLSS-G active with reported state"
                );
            }
        }
        Some((
            state.status,
            state.num_frames_actually_presented,
            state.num_frames_to_generate_max,
        ))
    } else {
        said("slDLSSGGetState", result);
        None
    }
}

#[cfg(test)]
mod tests;
