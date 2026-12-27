//! Explicitly opt-in, test-only OpenXR 1.0 contract double. No installed
//! runtime, window, headset, keyboard events, config or registry changes.
//! xr::Entry resolves these *typed* API functions only for this test. The
//! application uses the real openxr crate, the real run loop, both D3D12
//! renderers and real texture resources on the presenter's direct queue.
#![allow(non_snake_case, unused_variables, unused_unsafe)]
use super::{Picture, held, native, pad, view};
use openxr as xr;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{CStr, c_char};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;
use xr::sys::*;

#[derive(Default)]
struct Model {
    device: Option<ID3D12Device>,
    queue: Option<ID3D12CommandQueue>,
    frame: u32,
    phase: u8,
    running: bool,
    stopped: bool,
    ended: u32,
    acquired: u32,
    waited: u32,
    released: u32,
    projection: u32,
    quad: u32,
    cylinder: u32,
    blank: u32,
    paired: u32,
    hud: u32,
    feedback: u32,
    synced: u32,
    profiles: u32,
    hands: u32,
    aimed: u32,
    pressed: u32,
    input: Option<InputFrame>,
    slow_frames: u32,
    flat: bool,
    fail_system: bool,
    missing_graphics: bool,
    lose_session: bool,
    lifecycle: u8,
    counter: u64,
    actions: BTreeMap<u64, String>,
    paths: BTreeMap<String, u64>,
    chains: BTreeMap<u64, (ID3D12Resource, u8, [u32; 2])>,
    picture: Option<Picture>,
    destroyed: u32,
    fault: Option<String>,
}

thread_local! {
    static MODEL:RefCell<Model>=RefCell::new(Model::default());
}

struct InputFrame {
    frame: u32,
    at: std::time::Instant,
    both: bool,
    aimed: bool,
    pressed: bool,
}

// This callback is compiled only in the opt-in offscreen tests. It reads
// the real controller API, not the model's expected buttons or pose data.
pub(super) fn observe_inputs(immersive: bool) {
    MODEL.with_borrow_mut(|m| {
        if m.running {
            m.record_inputs(immersive);
        }
    });
}

fn out_name<const N: usize>(name: &str) -> [c_char; N] {
    let mut dst = [0; N];
    assert!(name.len() < N);
    for (c, b) in dst.iter_mut().zip(name.bytes()) {
        *c = b as c_char;
    }
    dst
}

impl Model {
    fn time(&self) -> Time {
        Time::from_nanos((self.frame as i64 + 1) * 11_111_111)
    }
    fn id(&mut self) -> u64 {
        self.counter += 1;
        self.counter + 100
    }
    fn action(&self, a: Action) -> &str {
        self.actions.get(&a.into_raw()).unwrap().as_str()
    }
    fn images(&self, im: &SwapchainSubImage) {
        let (_, phase, size) = &self.chains[&im.swapchain.into_raw()];
        assert_eq!(*phase, 0, "submitted an acquired image");
        let rect = im.image_rect;
        assert!(rect.offset.x >= 0 && rect.offset.y >= 0 && rect.extent.width > 0 && rect.extent.height > 0);
        assert!((rect.offset.x + rect.extent.width) as u32 <= size[0]);
        assert!((rect.offset.y + rect.extent.height) as u32 <= size[1]);
    }
    fn next(&mut self) {
        assert!(self.running && self.phase == 0 && self.frame < 12);
        self.frame += 1;
        self.phase = 1;
        // Change HUD and mode like a player. Never synthesize real keys.
        match self.frame {
            2 => {
                super::recenter();
                pad::rumble(23000, 48000);
            }
            3 => super::set_live_hud_panel(false),
            4 => {
                assert!(!super::key_mode());
                pad::rumble(0, 0);
            }
            6 => {
                assert!(super::key_mode());
                super::set_live_hud_panel(true);
            }
            _ => {}
        }
        if !self.lose_session {
            let mut p = self.picture.as_ref().unwrap().clone();
            p.serial += u64::from(self.frame);
            if self.frame == 5 {
                p.frame = None;
                p.depth = None;
                p.bare = None;
                p.interface = None;
            }
            *held(&super::PUBLISHED) = Some(p);
        }
    }
    fn finished(&mut self, f: &FrameEndInfo) {
        assert_eq!(self.phase, 2);
        self.phase = 0;
        assert_eq!(f.display_time, self.time());
        assert_eq!(f.environment_blend_mode, EnvironmentBlendMode::OPAQUE);
        self.ended += 1;
        if f.layer_count == 0 {
            assert!(self.input.is_none(), "no inputs from another frame");
            self.blank += 1;
            return;
        }
        assert!(!f.layers.is_null() && f.layer_count <= 2);
        let mut projected = false;
        let mut stereo_screen = false;
        for i in 0..f.layer_count as usize {
            // SAFETY: only pointers built by this crate's FrameStream::end
            // for the duration of the callback. Inspect the tag before cast.
            unsafe {
                let layer = *f.layers.add(i);
                match (*layer).ty {
                    StructureType::COMPOSITION_LAYER_PROJECTION => {
                        let eye = &*layer.cast::<CompositionLayerProjection>();
                        assert_eq!(eye.view_count, 2);
                        let pair = std::slice::from_raw_parts(eye.views, 2);
                        for v in pair {
                            self.images(&v.sub_image);
                        }
                        let (l, r) = (&pair[0], &pair[1]);
                        assert!(l.pose.position.x < r.pose.position.x);
                        assert_eq!(l.sub_image.image_rect.offset.x, 0);
                        assert_eq!(
                            r.sub_image.image_rect.offset.x,
                            l.sub_image.image_rect.extent.width
                        );
                        self.projection += 1;
                        projected = true;
                    }
                    StructureType::COMPOSITION_LAYER_QUAD => {
                        let q = &*layer.cast::<CompositionLayerQuad>();
                        self.images(&q.sub_image);
                        self.quad += 1;
                        if projected {
                            assert!(
                                q.layer_flags
                                    .contains(CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA)
                            );
                            self.hud += 1;
                        } else {
                            stereo_screen = true;
                        }
                    }
                    StructureType::COMPOSITION_LAYER_CYLINDER_KHR => {
                        assert!(!self.flat);
                        let c = &*layer.cast::<CompositionLayerCylinderKHR>();
                        assert!(c.radius > 0. && c.central_angle > 0.);
                        self.images(&c.sub_image);
                        self.cylinder += 1;
                        stereo_screen = true;
                    }
                    ty => panic!("unexpected composition layer: {ty:?}"),
                }
            }
        }
        if stereo_screen && f.layer_count == 2 {
            self.paired += 1;
        }
        let read = self.input.take().expect("each submission has an input sample");
        assert_eq!(read.frame, self.frame);
        self.hands += u32::from(read.both);
        self.pressed += u32::from(read.pressed);
        self.aimed += u32::from(projected && read.aimed);
        if read.at.elapsed() >= std::time::Duration::from_millis(100) {
            // A delayed EndFrame must not keep a stale controller active.
            assert!(pad::aim().is_none() && pad::aim_left().is_none());
            self.slow_frames += 1;
        }
    }
    fn record_inputs(&mut self, immersive: bool) {
        assert_eq!(self.phase, 2);
        assert!(self.input.is_none());
        let at = std::time::Instant::now();
        let both = pad::aim().is_some() && pad::aim_left().is_some();
        let aimed = immersive && both;
        if aimed {
            let p = [0., 0., 0.];
            let (right, _) = super::aim::hand_at(0, p, Some(p), None, 0.).expect("right pose");
            let (left, _) = super::aim::hand_at(1, p, Some(p), None, 0.).expect("left pose");
            let distance = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
            assert!((distance(right, left) - 0.48).abs() < 1e-3);
            let (from, to) = super::aim::shot(p, [0., 4., 0.]).expect("controller direction");
            assert!((distance(from, to) - 4.).abs() < 1e-3);
            super::set_live_hands(false);
            assert!(super::aim::ray(p, [0., 4., 0.]).is_none());
            super::set_live_hands(true);
        }
        let mut pad0 = darner_input::pad::PadState::default();
        pad0.buttons = darner_input::pad::B;
        let (merged, used) = super::controllers::input(pad0);
        let pressed = used
            && merged.buttons & (pad::buttons::A | pad::buttons::B) == (pad::buttons::A | pad::buttons::B)
            && merged.left_trigger == 0.25
            && merged.right_trigger == 0.75
            && merged.left_x == -0.5
            && merged.right_y == 0.5;
        self.input = Some(InputFrame { frame: self.frame, at, both, aimed, pressed });
    }
}

// Each ABI is checked by assignment to openxr-sys::pfn before erasure.
// A test assertion becomes a Rust test failure, never an unwind through C.
macro_rules! calls{
    ($($name:ident($($arg:ident : $ty:ty),*) |$model:ident| $body:block)*)=>{
        $(
        unsafe extern "system" fn $name($($arg:$ty),*)->Result {
            with_model(stringify!($name),|$model|{
                // SAFETY: the caller is the typed, pinned OpenXR client
                // below; output arrays are written only after a size query.
                unsafe { $body }
            })
        }
        )*
        unsafe extern "system" fn get(_:Instance,name:*const c_char,out:*mut Option<pfn::VoidFunction>)->Result{
            // SAFETY: GetInstanceProcAddr receives a C symbol and one result slot.
            let key=unsafe{CStr::from_ptr(name)}.to_bytes();
            if key==b"xrGetInstanceProcAddr" {
                let fp:pfn::GetInstanceProcAddr=get;
                // SAFETY: the typed OpenXR core table requests itself.
                unsafe{*out=Some(std::mem::transmute::<pfn::GetInstanceProcAddr,pfn::VoidFunction>(fp));}
                return Result::SUCCESS;
            }
            $(
                if key==concat!("xr",stringify!($name)).as_bytes(){
                    let fp:pfn::$name=$name;
                    // SAFETY: one-to-one match with the exact API name and signature.
                    unsafe{*out=Some(std::mem::transmute::<pfn::$name,pfn::VoidFunction>(fp));}
                    return Result::SUCCESS;
                }
            )*
            // SAFETY: this is the output of this call, not another dispatch table.
            eprintln!("KN_VR_XR unrequested symbol {}",String::from_utf8_lossy(key));
            unsafe{*out=None;}
            Result::ERROR_FUNCTION_UNSUPPORTED
        }
    }
}

fn with_model(name: &str, f: impl FnOnce(&mut Model) -> Result) -> Result {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| MODEL.with_borrow_mut(f)));
    result.unwrap_or_else(|_| {
        MODEL.with_borrow_mut(|m| {
            m.fault.get_or_insert_with(|| name.to_owned());
        });
        Result::ERROR_RUNTIME_FAILURE
    })
}

calls! {
    EnumerateApiLayerProperties(property_capacity_input: u32, property_count_output: *mut u32, properties: *mut ApiLayerProperties) |m| {
        *property_count_output=0;
        Result::SUCCESS
    }
    EnumerateInstanceExtensionProperties(layer_name: *const c_char, property_capacity_input: u32, property_count_output: *mut u32, properties: *mut ExtensionProperties) |m| {
        let mut names=vec!["XR_VALVE_frame_controller_interaction"];
        if !m.missing_graphics{names.push("XR_KHR_D3D12_enable");}
        if !m.flat{names.push("XR_KHR_composition_layer_cylinder");}
        *property_count_output=names.len() as u32;
        if property_capacity_input!=0{
            assert!(property_capacity_input>=*property_count_output);
            for (i,n) in names.into_iter().enumerate(){
                let p=properties.add(i);
                (*p).extension_name=out_name(n);
                (*p).extension_version=1;
            }
        }
        Result::SUCCESS
    }
    CreateInstance(create_info: *const InstanceCreateInfo, instance: *mut Instance) |m| {
        assert_eq!((*create_info).application_info.application_name,out_name("Kestrel-Next"));
        *instance=Instance::from_raw(1);
        Result::SUCCESS
    }
    DestroyInstance(instance: Instance) |m| {
        m.destroyed+=1;
        Result::SUCCESS
    }
    ResultToString(instance: Instance, value: Result, buffer: *mut c_char) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    StructureTypeToString(instance: Instance, value: StructureType, buffer: *mut c_char) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    GetInstanceProperties(instance: Instance, instance_properties: *mut InstanceProperties) |m| {
        (*instance_properties).runtime_name=out_name("KN synthetic offscreen runtime");
        (*instance_properties).runtime_version=Version::new(1,0,0);
        Result::SUCCESS
    }
    GetSystem(instance: Instance, get_info: *const SystemGetInfo, system_id: *mut SystemId) |m| {
        if m.fail_system{return Result::ERROR_FORM_FACTOR_UNAVAILABLE;}
        *system_id=SystemId::from_raw(2);
        Result::SUCCESS
    }
    GetSystemProperties(instance: Instance, system_id: SystemId, properties: *mut SystemProperties) |m| {
        (*properties).system_id=system_id;
        (*properties).vendor_id=0;
        (*properties).system_name=out_name("OFFSCREEN - NOT A HEADSET");
        (*properties).graphics_properties=SystemGraphicsProperties {max_layer_count:4,max_swapchain_image_width:2048,max_swapchain_image_height:1024};
        (*properties).tracking_properties=SystemTrackingProperties{orientation_tracking:TRUE,position_tracking:TRUE};
        Result::SUCCESS
    }
    CreateSession(instance: Instance, create_info: *const SessionCreateInfo, session: *mut Session) |m| {
        let info=&*(*create_info).next.cast::<GraphicsBindingD3D12KHR>();
        assert_eq!(info.ty,GraphicsBindingD3D12KHR::TYPE);
        assert_eq!(info.device,m.device.as_ref().unwrap().as_raw());
        assert_eq!(info.queue,m.queue.as_ref().unwrap().as_raw());
        *session=Session::from_raw(3);
        Result::SUCCESS
    }
    DestroySession(session: Session) |m| {
        m.destroyed+=1;
        Result::SUCCESS
    }
    DestroySpace(space: Space) |m| { Result::SUCCESS }
    EnumerateSwapchainFormats(session: Session, format_capacity_input: u32, format_count_output: *mut u32, formats: *mut i64) |m| {
        *format_count_output=1;
        if format_capacity_input>0{*formats=28;}
        Result::SUCCESS
    }
    CreateSwapchain(session: Session, create_info: *const SwapchainCreateInfo, swapchain: *mut Swapchain) |m| {
        let info=&*create_info;
        assert_eq!((info.sample_count,info.array_size,info.format),(1,1,28));
        assert!(info.width<=2048 && info.height<=1024);
        let size=[info.width,info.height];
        let desc=native::plain(size,DXGI_FORMAT_R8G8B8A8_UNORM,D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
        let image=native::texture(m.device.as_ref().unwrap(),&desc).unwrap();
        let key=m.id();
        m.chains.insert(key,(image,0,size));
        *swapchain=Swapchain::from_raw(key);
        Result::SUCCESS
    }
    DestroySwapchain(swapchain: Swapchain) |m| {
        let (_,phase,_)=m.chains.remove(&swapchain.into_raw()).unwrap();
        assert_eq!(phase,0);
        Result::SUCCESS
    }
    EnumerateSwapchainImages(swapchain: Swapchain, image_capacity_input: u32, image_count_output: *mut u32, images: *mut SwapchainImageBaseHeader) |m| {
        *image_count_output=1;
        if image_capacity_input>0{
            let p=images.cast::<SwapchainImageD3D12KHR>();
            assert_eq!((*p).ty,SwapchainImageD3D12KHR::TYPE);
            (*p).texture=m.chains[&swapchain.into_raw()].0.as_raw();
        }
        Result::SUCCESS
    }
    AcquireSwapchainImage(swapchain: Swapchain, acquire_info: *const SwapchainImageAcquireInfo, index: *mut u32) |m| {
        let s=m.chains.get_mut(&swapchain.into_raw()).unwrap();
        assert_eq!(s.1,0); s.1=1; m.acquired+=1; *index=0;
        Result::SUCCESS
    }
    WaitSwapchainImage(swapchain: Swapchain, wait_info: *const SwapchainImageWaitInfo) |m| {
        let s=m.chains.get_mut(&swapchain.into_raw()).unwrap();
        assert_eq!(s.1,1); s.1=2; m.waited+=1;
        Result::SUCCESS
    }
    ReleaseSwapchainImage(swapchain: Swapchain, release_info: *const SwapchainImageReleaseInfo) |m| {
        let s=m.chains.get_mut(&swapchain.into_raw()).unwrap();
        assert_eq!(s.1,2); s.1=0; m.released+=1;
        Result::SUCCESS
    }
    BeginSession(session: Session, begin_info: *const SessionBeginInfo) |m| {
        assert!(!m.running); m.running=true;
        Result::SUCCESS
    }
    EndSession(session: Session) |m| {
        assert!(m.running); m.running=false; m.stopped=true;
        Result::SUCCESS
    }
    RequestExitSession(session: Session) |m| {
        m.stopped=true;
        Result::SUCCESS
    }
    EnumerateReferenceSpaces(session: Session, space_capacity_input: u32, space_count_output: *mut u32, spaces: *mut ReferenceSpaceType) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    CreateReferenceSpace(session: Session, create_info: *const ReferenceSpaceCreateInfo, space: *mut Space) |m| {
        let id=if (*create_info).reference_space_type==ReferenceSpaceType::VIEW{5}else{4};*space=Space::from_raw(id);
        Result::SUCCESS
    }
    CreateActionSpace(session: Session, create_info: *const ActionSpaceCreateInfo, space: *mut Space) |m| {
        let side=if m.action((*create_info).action)=="aim"{6}else{7};*space=Space::from_raw(side);
        Result::SUCCESS
    }
    LocateSpace(space: Space, base_space: Space, time: Time, location: *mut SpaceLocation) |m| {
        let mut pose=Posef::IDENTITY;
        pose.position=Vector3f{x:0.,y:1.6,z:0.};
        if space.into_raw()>=6{
            pose.position.x=if space.into_raw()==6{0.24}else{-0.24};
            pose.position.z=-0.45;
        }
        (*location).pose=pose;
        (*location).location_flags=SpaceLocationFlags::ORIENTATION_VALID|SpaceLocationFlags::POSITION_VALID
            |SpaceLocationFlags::POSITION_TRACKED|SpaceLocationFlags::ORIENTATION_TRACKED;
        Result::SUCCESS
    }
    EnumerateViewConfigurations(instance: Instance, system_id: SystemId, view_configuration_type_capacity_input: u32, view_configuration_type_count_output: *mut u32, view_configuration_types: *mut ViewConfigurationType) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    EnumerateEnvironmentBlendModes(instance: Instance, system_id: SystemId, view_configuration_type: ViewConfigurationType, environment_blend_mode_capacity_input: u32, environment_blend_mode_count_output: *mut u32, environment_blend_modes: *mut EnvironmentBlendMode) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    GetViewConfigurationProperties(instance: Instance, system_id: SystemId, view_configuration_type: ViewConfigurationType, configuration_properties: *mut ViewConfigurationProperties) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    EnumerateViewConfigurationViews(instance: Instance, system_id: SystemId, view_configuration_type: ViewConfigurationType, view_capacity_input: u32, view_count_output: *mut u32, views: *mut ViewConfigurationView) |m| {
        *view_count_output=2;
        if view_capacity_input>0{
            assert!(view_capacity_input>=2);
            for i in 0..2{
                let v=views.add(i);
                (*v).recommended_image_rect_width=320;(*v).recommended_image_rect_height=256;
                (*v).max_image_rect_width=640;(*v).max_image_rect_height=512;
                (*v).recommended_swapchain_sample_count=1;(*v).max_swapchain_sample_count=1;
            }
        }
        Result::SUCCESS
    }
    BeginFrame(session: Session, frame_begin_info: *const FrameBeginInfo) |m| {
        assert_eq!(m.phase,1); m.phase=2;
        Result::SUCCESS
    }
    LocateViews(session: Session, view_locate_info: *const ViewLocateInfo, view_state: *mut ViewState, view_capacity_input: u32, view_count_output: *mut u32, views: *mut View) |m| {
        *view_count_output=2;
        (*view_state).view_state_flags=ViewStateFlags::ORIENTATION_VALID|ViewStateFlags::POSITION_VALID;
        if view_capacity_input>0{
            assert!(view_capacity_input>=2);
            for i in 0..2{
                let v=views.add(i);
                (*v).pose=Posef{position:Vector3f{x:if i==0{-0.032}else{0.032},y:1.6,z:0.},..Posef::IDENTITY};
                (*v).fov=Fovf{angle_left:-0.75,angle_right:0.75,angle_down:-0.65,angle_up:0.65};
            }
        }
        Result::SUCCESS
    }
    EndFrame(session: Session, frame_end_info: *const FrameEndInfo) |m| {
        m.finished(&*frame_end_info);
        Result::SUCCESS
    }
    WaitFrame(session: Session, frame_wait_info: *const FrameWaitInfo, frame_state: *mut FrameState) |m| {
        m.next();
        (*frame_state).predicted_display_time=m.time();
        (*frame_state).predicted_display_period=Duration::from_nanos(11_111_111);
        (*frame_state).should_render=(m.frame!=1 && m.frame!=8).into();
        Result::SUCCESS
    }
    ApplyHapticFeedback(session: Session, haptic_action_info: *const HapticActionInfo, haptic_feedback: *const HapticBaseHeader) |m| {
        let v=&*haptic_feedback.cast::<HapticVibration>();
        assert!(v.amplitude>0. && v.amplitude<=1.);m.feedback+=1;
        Result::SUCCESS
    }
    StopHapticFeedback(session: Session, haptic_action_info: *const HapticActionInfo) |m| { Result::SUCCESS }
    PollEvent(instance: Instance, event_data: *mut EventDataBuffer) |m| {
        let state=match m.lifecycle {
            0=>{m.lifecycle=1;SessionState::READY},
            1 if m.lose_session && m.frame>=1=>{m.lifecycle=3;SessionState::LOSS_PENDING},
            1 if m.frame>=8=>{m.lifecycle=2;SessionState::STOPPING},
            2 if m.stopped=>{m.lifecycle=3;SessionState::EXITING},
            _=>return Result::EVENT_UNAVAILABLE,
        };
        event_data.cast::<EventDataSessionStateChanged>().write(EventDataSessionStateChanged{
            ty:EventDataSessionStateChanged::TYPE,next:std::ptr::null(),session:Session::from_raw(3),state,time:m.time(),
        });
        Result::SUCCESS
    }
    StringToPath(instance: Instance, path_string: *const c_char, path: *mut Path) |m| {
        let key=CStr::from_ptr(path_string).to_str().unwrap().to_owned();
        let next=m.id(); *path=Path::from_raw(*m.paths.entry(key).or_insert(next));
        Result::SUCCESS
    }
    PathToString(instance: Instance, path: Path, buffer_capacity_input: u32, buffer_count_output: *mut u32, buffer: *mut c_char) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    GetReferenceSpaceBoundsRect(session: Session, reference_space_type: ReferenceSpaceType, bounds: *mut Extent2Df) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    GetActionStateBoolean(session: Session, get_info: *const ActionStateGetInfo, state: *mut ActionStateBoolean) |m| {
        (*state).is_active=TRUE;(*state).changed_since_last_sync=TRUE;
        (*state).current_state=(m.action((*get_info).action)=="a").into();
        (*state).last_change_time=m.time();
        Result::SUCCESS
    }
    GetActionStateFloat(session: Session, get_info: *const ActionStateGetInfo, state: *mut ActionStateFloat) |m| {
        (*state).is_active=TRUE;(*state).changed_since_last_sync=TRUE;
        (*state).current_state=if m.action((*get_info).action)=="left_trigger"{0.25}else{0.75};
        (*state).last_change_time=m.time();
        Result::SUCCESS
    }
    GetActionStateVector2f(session: Session, get_info: *const ActionStateGetInfo, state: *mut ActionStateVector2f) |m| {
        (*state).is_active=TRUE;(*state).changed_since_last_sync=TRUE;
        (*state).current_state=if m.action((*get_info).action)=="left_stick"{Vector2f{x:-0.5,y:0.}}else{Vector2f{x:0.,y:0.5}};
        (*state).last_change_time=m.time();
        Result::SUCCESS
    }
    GetActionStatePose(session: Session, get_info: *const ActionStateGetInfo, state: *mut ActionStatePose) |m| {
        (*state).is_active=TRUE;
        Result::SUCCESS
    }
    CreateActionSet(instance: Instance, create_info: *const ActionSetCreateInfo, action_set: *mut ActionSet) |m| {
        *action_set=ActionSet::from_raw(m.id());
        Result::SUCCESS
    }
    DestroyActionSet(action_set: ActionSet) |m| { Result::SUCCESS }
    CreateAction(action_set: ActionSet, create_info: *const ActionCreateInfo, action: *mut Action) |m| {
        let name=CStr::from_ptr((*create_info).action_name.as_ptr()).to_str().unwrap().to_owned();
        let id=m.id(); m.actions.insert(id,name);*action=Action::from_raw(id);
        Result::SUCCESS
    }
    DestroyAction(action: Action) |m| { Result::SUCCESS }
    SuggestInteractionProfileBindings(instance: Instance, suggested_bindings: *const InteractionProfileSuggestedBinding) |m| {
        assert!((*suggested_bindings).count_suggested_bindings>8);m.profiles+=1;
        Result::SUCCESS
    }
    AttachSessionActionSets(session: Session, attach_info: *const SessionActionSetsAttachInfo) |m| {
        assert_eq!((*attach_info).count_action_sets,1);
        Result::SUCCESS
    }
    GetCurrentInteractionProfile(session: Session, top_level_user_path: Path, interaction_profile: *mut InteractionProfileState) |m| {
        (*interaction_profile).interaction_profile=Path::NULL;
        Result::SUCCESS
    }
    SyncActions(session: Session, sync_info: *const ActionsSyncInfo) |m| {
        m.synced+=1;
        Result::SUCCESS
    }
    EnumerateBoundSourcesForAction(session: Session, enumerate_info: *const BoundSourcesForActionEnumerateInfo, source_capacity_input: u32, source_count_output: *mut u32, sources: *mut Path) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    GetInputSourceLocalizedName(session: Session, get_info: *const InputSourceLocalizedNameGetInfo, buffer_capacity_input: u32, buffer_count_output: *mut u32, buffer: *mut c_char) |m| { Result::ERROR_FUNCTION_UNSUPPORTED }
    GetD3D12GraphicsRequirementsKHR(instance: Instance, system_id: SystemId, graphics_requirements: *mut GraphicsRequirementsD3D12KHR) |m| {
        let luid=m.device.as_ref().unwrap().GetAdapterLuid();
        (*graphics_requirements).adapter_luid.LowPart=luid.LowPart;
        (*graphics_requirements).adapter_luid.HighPart=luid.HighPart;
        (*graphics_requirements).min_feature_level=0xc000;
        Result::SUCCESS
    }

}
fn negotiated() -> std::result::Result<(super::Prepared, windows::Win32::Foundation::LUID), String> {
    // SAFETY: no OS loader. The API table above is typed against the exact
    // openxr-sys declarations; calls are confined to this thread.
    let e = unsafe { xr::Entry::from_get_instance_proc_addr(get, &()) }.expect("in-process XR test table");
    super::prepare_with(e)
}

pub(in crate::render) fn exercise(g: &crate::render::testgpu::Gpu, p: &Picture, flat: bool) {
    assert!(super::enabled() && super::active());
    if flat {
        assert!(
            !super::receives(),
            "the preceding session did not release visibility"
        );
    }
    assert_eq!(std::env::var("KN_NATIVE_LAB").as_deref(), Ok("check"));
    let reset = |missing_graphics, fail_system, lose_session| {
        MODEL.with_borrow_mut(|m| {
            *m = Model {
                device: Some(g.device.clone()),
                queue: Some(g.queue.clone()),
                flat,
                missing_graphics,
                fail_system,
                lose_session,
                picture: Some(p.clone()),
                ..Model::default()
            };
        })
    };
    reset(true, false, false);
    assert!(negotiated().err().unwrap().contains("no Direct3D 12 support"));
    reset(false, true, false);
    let absent = negotiated().err().unwrap();
    assert!(absent.contains("no headset found"), "{absent}");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    view::warm();
    while !view::ready() {
        assert!(std::time::Instant::now() < until, "shader warmup timeout");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for loss in [true, false] {
        reset(false, false, loss);
        // Start with no frame in flight. WaitFrame resupplies visibility,
        // as it would after the previous SessionState::STOPPING.
        super::SHOWING.store(false, std::sync::atomic::Ordering::Release);
        super::set_live_mode_immersive(true);
        super::set_live_hud_panel(true);
        let (session, luid) = negotiated().unwrap();
        // SAFETY: asking a live device for its LUID.
        let actual = unsafe { g.device.GetAdapterLuid() };
        assert_eq!((luid.LowPart, luid.HighPart), (actual.LowPart, actual.HighPart));
        let status = super::run(session, &g.device, &g.queue);
        MODEL.with_borrow(|m|{
            assert!(m.fault.is_none(),"XR fault: {:?}",m.fault);
            status.expect("the production OpenXR frame loop");
            assert_eq!(m.lifecycle,3);
            assert_eq!(m.destroyed,2);
            assert!(m.chains.is_empty());
            if loss {assert_eq!(m.ended,1);return;}
            println!("KN_VR_XR synthetic=true cylinder_supported={} frames={} empty={} projection={} hud={} quads={} cylinders={} stereo_screen={} bindings={} hands={} pad={} haptics={} acquire/wait/release={}/{}/{} exit={} lost_session=ok no_hmd=ok no_d3d=ok",
                !flat,m.ended,m.blank,m.projection,m.hud,m.quad,m.cylinder,m.paired,m.profiles,m.hands,m.pressed,m.feedback,
                m.acquired,m.waited,m.released,m.stopped);
            assert!(m.stopped && !m.running && m.profiles>=2 && m.feedback>=2);
            assert_eq!(m.acquired,m.waited);
            assert_eq!(m.acquired,m.released);
            assert_eq!([m.frame,m.ended,m.synced,m.blank],[8,8,8,2]);
            println!("KN_VR_INPUT sampled_before_draw=true expired_at_submit={}", m.slow_frames);
            assert!(m.input.is_none());
            assert!(m.projection>=3 && m.hud>=1 && m.paired>=1 && m.hands>=4 && m.pressed>=4);
            assert!(m.aimed>=2);
            println!("KN_VR_HANDS projected_aim={} left_right_distance=0.48m trigger_off=true",m.aimed);
            if flat {assert!(m.cylinder==0 && m.quad>m.hud);}else{assert!(m.cylinder>=2);}
        });
    }
    MODEL.with_borrow_mut(|m| *m = Model::default());
}
