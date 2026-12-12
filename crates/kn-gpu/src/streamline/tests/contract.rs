//! Isolated ABI contract probe. Real D3D12 objects; the function table
//! below records inputs and returns scripted results. No SDK, no rendering,
//! and no claims about hardware interpolation from this probe.
use super::*;
use crate::reflex;
use windows::Win32::Graphics::{Direct3D::D3D_FEATURE_LEVEL_12_0, Direct3D12::*, Dxgi::Common::*};

static MARKS: AtomicU32 = AtomicU32::new(0);
static OPTIONS: AtomicU32 = AtomicU32::new(0);
static MODE: AtomicU32 = AtomicU32::new(99);
static ERROR: AtomicU32 = AtomicU32::new(0);
static EVENTS: AtomicU32 = AtomicU32::new(0);
static ACTUAL: AtomicU32 = AtomicU32::new(1);

unsafe extern "C" fn support(_feature: u32, adapter: *const AdapterInfo) -> i32 {
    // SAFETY: all callbacks here are called only by the typed wrappers under test.
    let info = unsafe { &*adapter };
    if info.device_luid_size_in_bytes != 8 || info.device_luid.is_null() {
        return 25;
    }
    ERROR.load(Relaxed) as i32
}
unsafe extern "C" fn upgrade(_p: *mut *mut c_void) -> i32 {
    ERROR.load(Relaxed) as i32 // either rejected or pass-through
}
unsafe extern "C" fn no_native(_: *mut c_void, _: *mut *mut c_void) -> i32 {
    17
}
unsafe extern "C" fn new_token(out: *mut Token, index: *const u32) -> i32 {
    // SAFETY: valid out and index; use the index as an opaque, never dereferenced token.
    unsafe { *out = std::ptr::without_provenance(*index as usize) };
    0
}
unsafe extern "C" fn constants(c: *const Constants, t: Token, v: *const Viewport) -> i32 {
    // SAFETY: valid pointers for the callback.
    if t.addr() == 1 && unsafe { (*c).base.version == 2 && (*v).value == 0 } {
        EVENTS.fetch_or(1, Relaxed);
        return 0;
    }
    26
}
unsafe extern "C" fn tags(t: Token, _: *const Viewport, tags: *const ResourceTag, n: u32, list: *mut c_void) -> i32 {
    if t.addr() != 1 || n != 3 || list.is_null() {
        return 25;
    }
    // SAFETY: the wrapper owns n tags and their resources for this call.
    let tags = unsafe { std::slice::from_raw_parts(tags, n as usize) };
    for (i, tag) in tags.iter().enumerate() {
        if tag.kind != i as u32
            || tag.lifecycle != ONLY_VALID_NOW
            || tag.extent.width != 64
            || tag.extent.height != 32
            || tag.resource.is_null()
        {
            return 25;
        }
        // SAFETY: non-null pointers to Resource objects created by tag().
        let r = unsafe { &*tag.resource };
        if r.native.is_null() || r.width != 64 || r.height != 32 || r.state != D3D12_RESOURCE_STATE_COPY_SOURCE.0 as u32
        {
            return 18;
        }
    }
    EVENTS.fetch_or(2, Relaxed);
    ERROR.load(Relaxed) as i32
}
unsafe extern "C" fn options(_: *const Viewport, p: *const DlssgOptions) -> i32 {
    // SAFETY: valid for this call.
    let o = unsafe { &*p };
    OPTIONS.fetch_add(1, Relaxed);
    if o.base.version != 5 || o.flags != RETAIN_RESOURCES_WHEN_OFF || o.num_frames_to_generate > 1 {
        return 25;
    }
    if o.mode == 0 { ERROR.load(Relaxed) as i32 } else { 39 }
}
unsafe extern "C" fn state(_: *const Viewport, p: *mut DlssgState, o: *const DlssgOptions) -> i32 {
    // SAFETY: valid state out-parameter.
    let s = unsafe { &mut *p };
    if !o.is_null() || s.base.version != 4 {
        return 25;
    }
    s.min_width_or_height = 540;
    s.num_frames_actually_presented = ACTUAL.load(Relaxed);
    s.num_frames_to_generate_max = 1;
    39
}
unsafe extern "C" fn mode(o: *const ReflexOptions) -> i32 {
    // SAFETY: valid reference for this call.
    MODE.store(unsafe { (*o).mode }, Relaxed);
    0
}
unsafe extern "C" fn sleep(t: Token) -> i32 {
    if t.addr() == 1 {
        EVENTS.fetch_or(4, Relaxed);
    }
    0
}
unsafe extern "C" fn mark(kind: u32, t: Token) -> i32 {
    if t.addr() == 1 && kind <= 5 {
        MARKS.fetch_or(1 << kind, Relaxed);
    }
    if kind == 4 { ERROR.load(Relaxed) as i32 } else { 0 }
}
unsafe extern "C" fn free(feature: u32, _: *const Viewport) -> i32 {
    if feature == FEATURE_DLSS_G {
        EVENTS.fetch_or(8, Relaxed);
    }
    0
}

#[test]
#[ignore = "uses process-wide test callbacks; run alone on a Windows D3D12 device"]
fn presentation_contract() {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: process-private hardware fixture.
    unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.unwrap();
    let device = device.unwrap();
    for (error, why) in [(2, "driver"), (3, "Windows"), (4, "HAGS"), (7, "GPU")] {
        ERROR.store(error, Relaxed);
        assert!(check_support(support, &device).unwrap_err().contains(why));
        assert!(dxgi::upgrade(&device, upgrade).is_err());
    }
    ERROR.store(0, Relaxed);
    assert!(dxgi::upgrade(&device, upgrade).is_err()); // success returning no proxy
    assert!(check_support(support, &device).is_ok());
    let probe = Api {
        queue_device: device.clone(),
        graphics_proxy: OnceLock::new(),
        native: no_native,
        free,
        upgrade_interface: upgrade,
        new_frame_token: new_token,
        set_constants: constants,
        set_tag_for_frame: tags,
        dlssg_set_options: options,
        dlssg_get_state: state,
        reflex_set_options: mode,
        reflex_sleep: sleep,
        pcl_set_marker: mark,
    };
    assert!(API.set(Ok(probe)).is_ok());
    assert!(api().is_none());
    PHASE.store(PREPARED, Release);
    assert!(ready() && !active());
    PHASE.store(PRESENTING, Release);
    reflex::set(reflex::Mode::Off);
    reflex::tick_begin();
    reflex::frame_built();
    reflex::tick_end();
    reflex::frame_posted(0);
    reflex::submit_begin();
    let frame = reflex::present_begin();
    assert_eq!((frame, MODE.load(Relaxed)), (1, 0));
    assert!(set_constants(frame, &Constants::default()));
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 64,
        Height: 32,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    let mut resource: Option<ID3D12Resource> = None;
    // SAFETY: only a scratch texture and an unsubmitted list.
    let (alloc, list) = unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                None,
                &mut resource,
            )
            .unwrap();
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = device
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
            .unwrap();
        (alloc, list)
    };
    let input = || Tag {
        texture: resource.as_ref().unwrap(),
        state: D3D12_RESOURCE_STATE_COPY_SOURCE.0 as u32,
        extent: Extent {
            width: 64,
            height: 32,
            ..Default::default()
        },
    };
    assert!(tag(frame, &list, input(), input(), Some(input())));
    ERROR.store(18, Relaxed);
    assert!(!tag(frame, &list, input(), input(), Some(input())));
    ERROR.store(0, Relaxed);
    // SAFETY: close the otherwise unused list before dropping its allocator.
    unsafe { list.Close() }.unwrap();
    drop((list, alloc));
    reflex::present_end(frame);
    assert_eq!(MARKS.load(Relaxed), 0b11_1111);
    assert_eq!(EVENTS.load(Relaxed), 7);
    ERROR.store(14, Relaxed);
    assert_eq!(reflex::present_begin(), 0);
    ERROR.store(0, Relaxed);
    assert_eq!(dlssg(true, 3), Some(1));
    assert_eq!(stepped_down_max(), Some(1));
    assert_eq!(dlssg(true, 3), Some(1));
    assert_eq!(OPTIONS.load(Relaxed), 3);
    assert_eq!(dlssg_state(), Some((0, 1, 1)));
    assert!(!resolution_ok([960, 539]));
    assert!(resolution_ok([960, 540]));
    ACTUAL.store(2, Relaxed);
    assert_eq!(dlssg_state(), Some((0, 2, 1)));
    ERROR.store(24, Relaxed);
    assert_eq!(dlssg(false, 1), None);
    ERROR.store(0, Relaxed);
    assert_eq!(dlssg(false, 1), Some(1));
    release_resources();
    assert_eq!(EVENTS.load(Relaxed), 15);
    // A failed proxy queue must hand back a usable native queue.
    PHASE.store(PREPARED, Release);
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
        ..Default::default()
    };
    let _native = create_queue(&device, true, &desc).unwrap();
    assert!(!ready() && !active() && api().is_none());
    assert!(!marker(0, 2));
    eprintln!(
        "D3D12 ABI: LUID/driver/HAGS, 6 PCL markers + Sleep + constants + 3 tags on one frame, tag rejection, 39, 4x->2x, Off retry, resource release and native fallback verified"
    );
}
