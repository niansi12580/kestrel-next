"""Reuse the KN OpenXR runtime and shaders; replace the old list/present ABI."""
import re
from .migrate import PC, GPU, HERE, ROOT, read, between, function, edit


def runtime(out):
    key=PC+"render/vr"
    src=read(GPU/"vr.rs")
    host=read(GPU/"host.rs")
    s=src[:src.index("/// A copy of a frame's depth")]
    s=edit(s, "use crate::object::This;\n","")
    s=edit(s, between(s,"/// Loads \x60openxr_loader.dll\x60","fn prepare()"),read(HERE/"vr_loader.rs")+"\n")
    s=edit(s,"    if !enabled() {\n        return None;\n    }\n    let (prepared, luid)",
           """    if !enabled() || std::env::var("KN_NATIVE_LAB").as_deref()!=Ok("play")
        || crate::story::requested() || super::only_compiles().is_some() {
        return None;
    }
    let (prepared, luid)""")
    s=edit(s,"            SHOWING.store(false, Ordering::Release);\n        });",
           "            stopped();\n        });")
    s=edit(s,'        tracing::warn!(error = %e, "VR: no thread for the headset");',
           '        stopped();\n        tracing::warn!(error = %e, "VR: no thread for the headset");')
    s=s.replace("kn_core::env_var","std::env::var")
    s=s.replace("or on the search path","in the isolated Native folder")
    s=s.replace("[\x60dispatched\x60]","[\x60stamp\x60]").replace("[\x60submitted\x60]","\x60generate::ran\x60")
    s=s.replace("\x60crate::hudless\x60","the Native clean plane")
    s+=between(src,"/// The depth formats the layer","/// A copy for the title")
    s+=function(src,"fn axes(")+"\n"
    s+=edit(between(src,"#[derive(Clone)]\npub(crate) struct Picture","/// The present thread's copies:"),
            "    serial: u64,","    serial: u64,\n    _native: Arc<()>,")
    s+=between(src,"static PUBLISHED:", "/// Where the colour without")
    s+="\n"+function(host,"pub(crate) fn compile(")+"\n"+function(host,"pub(crate) fn swap_format(")+"\n"
    s=s.replace("crate::host::swap_format","swap_format")
    s+=read(HERE/"vr_source.rs")
    # Keep the timestamp of the original render, not that of its present.
    s+="""
pub(super) fn stamp(d: native::Said, view: Option<native::View>) -> Option<Frame> {
    if !receives() || !stereo() || d.render.contains(&0) { return None; }
    let camera=view.map(|v| Camera {
        matrix:native::single(&v.to_world), near:v.near, fov_degrees:v.fov.to_degrees(),
    });
"""
    s=edit(s,"struct Camera {","#[derive(Clone, Copy)]\nstruct Camera {")
    s+=between(src,"    if let Some(camera) = &camera {\n        head::title_camera","    let key = title_list").replace("d.depth_inverted","d.inverted")
    s+="    Some(frame)\n}\n"
    tail=src[src.index("/// After a present's list was submitted:"):]
    tail=edit(tail,'''pub(crate) fn published() {
    let staged = held(&COPIES).as_mut().and_then(|c| c.staged.take());''','''pub(super) fn published(staged: Option<Picture>) {
    if !receives() { return; }
    if staged.as_ref().is_some_and(|p|p.frame.and_then(|f|f.eye).is_none()) {
        clear_pairs();
    }''')
    tail=tail.replace("crate::hdr::paper_white()", "crate::render::hdr::white()")
    tail=tail.replace("crate::hdr::hdr_active()", "crate::render::hdr::on()")
    # A screen swapchain can be written by either renderer. In the classic
    # code the projection & panel chains could drop before the View fence
    # on session loss. Wait only on teardown / recreation, not per present.
    flat=between(tail,"    let mut gpu = gpu::Gpu::new(device, queue, format)",
                 "    // The view's shaders take")
    deep="    let mut immersive_view: Option<Option<view::View>> = None;\n"
    tail=edit(edit(tail,flat,""),deep,"")
    at="    let mut hud_chain: Option<Chain> = None;\n"
    tail=edit(tail,at,at+"    // Drop readers (and wait their fences) before the three chains.\n"+flat+deep)
    tail=edit(tail,"                gpu.idle();\n                shown = None;",
              """                gpu.idle();
                if let Some(Some(v))=immersive_view.as_mut(){v.idle();}
                shown = None;""")
    tail=edit(tail,"                            session.end().map_err(",
              """                            gpu.idle();
                            if let Some(Some(v))=immersive_view.as_mut(){v.idle();}
                            session.end().map_err(""")
    # The Native copy path uses enhanced barriers, the eye renderer uses
    # legacy transitions, meeting at COMMON on the very same direct queue.
    tail=edit(tail, function(tail,"fn texture("),"")
    s+=tail
    out[key+".rs"]=s.encode()
    for f in sorted((GPU/"vr").glob("*.rs")):
        s=read(f).replace("kn_core::env_var","std::env::var")
        s=s.replace("crate::host::compile","crate::render::vr::compile")
        if f.name=="gpu.rs":
            s=edit(s,"        self.reading = read;","        read.push(image.clone());\n        self.reading = read;")
        if f.name=="view.rs":
            s=edit(s,"        self.reading = sources;","""        // Keep the images as well as the sampled resources. An OpenXR
        // release is a queue hand-off, not proof that the draw retired.
        sources.push(image.clone());
        if let Some((panel,_))=hud {sources.push(panel.clone());}
        self.reading = sources;""")
        if f.name=="view_hardware_test.rs":
            s=edit(s,"Picture {\n","Picture {\n        _native: std::sync::Arc::new(()),\n",9)
            # An ignored hardware test is invoked only by the explicit GPU
            # suite. An absent or unusable adapter is not a successful test.
            s=edit(s,"fn gpu() -> Option<Gpu> {",'''fn gpu() -> Option<Gpu> {
    let g = try_gpu().expect("the explicit GPU suite requires D3D12 12.0");
    Some(g)
}
fn try_gpu() -> Option<Gpu> {''')
        out[key+"/"+f.name]=s.encode()


def adapt(out,change,add,menu_test):
    runtime(out)
    change("render/mod.rs","mod card;","mod card;\npub(crate) mod vr;")
    change("lib.rs",'std::env::var("KN_VR").as_deref()==Ok("1")','render::vr::enabled()')
    change("start.rs",'at.cache.data_dir != root.join("data") ||',
           'at.cache.data_dir != root.join(if crate::kn_vr_requested(){"vr-data"}else{"data"}) ||')
    change("start.rs","    let mut at = Folders::find()?;",
           '''    if crate::kn_vr_requested() && crate::story::requested(){
        return Err("Choose either OpenXR or offline story tools for this run".into());
    }
    let mut at = Folders::find()?;''')
    change("start.rs","        crate::story::preflight(&at.cache.data_dir)?;",
           """        crate::story::preflight(&at.cache.data_dir)?;
        render::vr::check(&own.info)?;""")
    change("render/card.rs","    for (card, said) in in_turn()? {",
           """    let cards=if let Some(card)=super::vr::adapter() {
        // SAFETY: the OpenXR graphics requirements selected this live adapter.
        let info=unsafe {card.GetDesc1()}.map_err(err("the OpenXR graphics adapter"))?;
        vec![(card,info)]
    }else{in_turn()?};
    for (card, said) in cards {""")
    change("render/card.rs","        let _ = CARD.set(Card { device, graphics,",
           """        super::vr::device_made(&device,&graphics);
        let _ = CARD.set(Card { device, graphics,""")
    # This profile runs at the title's real frame cadence. Lock this in the
    # renderer too: neither a preset nor a config reload can change it.
    g="render/generate.rs"
    change(g,"    ASKED.store(count.min(MOST), Relaxed);",
           "    ASKED.store(if crate::kn_vr_requested(){0}else{count.min(MOST)}, Relaxed);")
    change("render/streamline.rs","pub(super) fn before_device(card: &DXGI_ADAPTER_DESC1, name: &str) {",
           """pub(super) fn before_device(card: &DXGI_ADAPTER_DESC1, name: &str) {
    if crate::kn_vr_requested(){return}""")
    change("render/warp.rs","    ASKED.load(Relaxed) && !GAVE_UP.load(Relaxed) && offered() && library().is_ok()",
           "    !crate::kn_vr_requested() && ASKED.load(Relaxed) && !GAVE_UP.load(Relaxed) && offered() && library().is_ok()")
    change("render/kn_latency.rs","    REQUEST.store(on, Release);",
           "    REQUEST.store(on && !crate::kn_vr_requested(), Release);")
    change("render/kn_latency.rs","    PCI.store(id, Release);\n    if id != AMD",
           "    PCI.store(id, Release);\n    if crate::kn_vr_requested() { REQUEST.store(false,Release);return }\n    if id != AMD")
    change("render/reflex.rs","    WANTED.store(mode(value), Relaxed);",
           "    WANTED.store(if crate::kn_vr_requested(){OFF}else{mode(value)}, Relaxed);")
    change("render/reflex.rs","    let wanted = if other || RESTS.load(Relaxed)",
           "    let wanted = if crate::kn_vr_requested() || other || RESTS.load(Relaxed)")
    change("engine/budget.rs","        kn_hud_requested(",
           '        crate::kn_vr_requested() || kn_hud_requested(')
    change(g,"    pub(super) consumed: super::warp::ConsumedInput,",
           "    pub(super) consumed: super::warp::ConsumedInput,\n    pub(super) kn_frame: Option<super::vr::Frame>,")
    change(g,"    if !matches!(wanted(), Ok(1..)) && super::streamline::wants() == 0 && !super::warp::wanted() {",
           "    if !(super::vr::receives() && super::vr::stereo()) && !matches!(wanted(), Ok(1..)) && super::streamline::wants() == 0 && !super::warp::wanted() {")
    change(g,"    Some(Inputs { copies, said, view, consumed })",
           "    let kn_frame=super::vr::stamp(said,view);\n    Some(Inputs { copies, said, view, consumed, kn_frame })")
    for name in ("fsr_generated_tests.rs","generate_tests.rs","screen_tests.rs","warp_tests.rs"):
        path=PC+"render/"+name
        if path in out:
            data=out[path].decode()
            data=re.sub(r'\bInputs \{(?=\s*copies\b)',"Inputs { kn_frame:None,",data)
            out[path]=data.encode()
    screen="render/screen.rs"
    change(screen,"        let inputs = if gathers || each > 0 { generate::take() } else { None };",
           """        let kn_send=super::vr::receives();
        if crate::kn_vr_requested(){generate::sweep();}
        let inputs = if gathers || each > 0 || crate::kn_vr_requested() { generate::take() } else { None };
        let mut kn_picture=None;""")
    change(screen,"if intels { generate::give_up(generate::Generator::Xess, why) } else { streamline::retire(why) }",
           'if kn_send { tracing::warn!("VR: no clean colour: {why}"); } else if intels { generate::give_up(generate::Generator::Xess, why) } else { streamline::retire(why) }')
    change(screen,"            barrier(&list, buffer, now, Use::Shown);",
           """            if kn_send {
                if !matches!(now,Use::CopiedFrom) {
                    barrier(&list, buffer, now, Use::CopiedFrom);
                    now=Use::CopiedFrom;
                }
                let interface=over.as_ref().filter(|_|panes.is_empty()).map(|(t,f,_)|(&t.resource,*f));
                kn_picture=super::vr::record(&self.device,&list,buffer,plain.as_ref().map(|p|&p.0),
                    interface,inputs.as_ref(),&mut flight.keeps);
            }
            barrier(&list, buffer, now, Use::Shown);""")
    change(screen,"        air.fly(n, queue)?;",
           """        air.fly(n, queue)?;
        if kn_picture.is_some() { super::vr::published(kn_picture); }""")
    # Do not change the non-parity build's version or its screenshots.
    path=PC+"panels/f1/overlay/dmenu.rs"
    out[path]=out[path].replace(b'0.40.0-native.1',b'0.40.0-native.2')
    change("render/vr.rs","enum F11 {","#[derive(PartialEq,Eq,Debug)]\nenum F11 {")
    change("render/vr.rs","    let entry = load_openxr_entry()?;",
           """    prepare_with(load_openxr_entry()?)
}
fn prepare_with(entry:xr::Entry)->Result<(Prepared,LUID),String>{""")
    change("render/vr.rs","    (down && !was && ours).then_some(if ctrl {",
           """    f11_action(down,was,ctrl,shift,ours)
}
fn f11_action(down:bool,was:bool,ctrl:bool,shift:bool,ours:bool)->Option<F11>{
    (down && !was && ours).then_some(if ctrl {""")
    if menu_test:
        # The test EXE, unlike the running program, normally lacks the
        # Agility SDK exports. Allow the local GPU suite to use the exact
        # same pinned D3D12Core and its matching diagnostics layer.
        test_build="native/crates/darner-pc/build.rs"
        out[test_build]=edit(out[test_build].decode(),"fn main() {",'''fn main() {
    println!("cargo:rerun-if-env-changed=KNT_TEST_AGILITY");
    if std::env::var("KNT_TEST_AGILITY").as_deref()==Ok("1"){
        println!("cargo:rustc-link-arg=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo:rustc-link-arg=/EXPORT:D3D12SDKPath,DATA");
    }''').encode()
        out[PC+"kn_test_agility.rs"]=read(ROOT/"apps/kestrel-next/src/agility.rs").encode()
        add("lib.rs","#[cfg(test)]\nmod kn_test_agility;")
        change("render/testgpu.rs","                let mut debug: Option<ID3D12Debug1> = None;",
               """                let mut debug: Option<ID3D12Debug> = None;""")
        change("render/testgpu.rs","                if D3D12GetDebugInterface(&mut debug).is_ok()",
               """                let result=D3D12GetDebugInterface(&mut debug);
                eprintln!("KN_D3D_DEBUG request={result:?}");
                if result.is_ok()""")
        change("render/testgpu.rs","            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_1, &mut device).ok()?;",
               """            if std::env::var("KNT_WARP_TEST").as_deref()==Ok("1") {
                use windows::Win32::Graphics::Dxgi::*;
                let factory:IDXGIFactory4=CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
                let warp:IDXGIAdapter1=factory.EnumWarpAdapter().ok()?;
                D3D12CreateDevice(&warp,D3D_FEATURE_LEVEL_12_1,&mut device).ok()?;
                eprintln!("KN_D3D_TEST WARP");
            }else{
                D3D12CreateDevice(None,D3D_FEATURE_LEVEL_12_1,&mut device).ok()?;
            }""")
        add("render/vr.rs","#[cfg(test)]\npub(super) mod offscreen;")
        add("render/vr.rs","#[cfg(test)]\npub(super) mod xr_mock;")
        out[PC+"render/vr/xr_mock.rs"]=read(HERE/"xr_mock.rs").encode()
        # The production pose lifetime is 100 ms. A software rasterizer can
        # spend longer than that on the first eye pair. Observe inputs at
        # acquisition and correlate them with the actual submitted layers.
        change("render/vr.rs", "        let immersive = IMMERSIVE.load(Ordering::Acquire);",
               """        let immersive = IMMERSIVE.load(Ordering::Acquire);
        #[cfg(test)]
        xr_mock::observe_inputs(immersive);""")
        change("render/vr.rs","fn f11_pressed() -> Option<F11> {",
               """fn f11_pressed() -> Option<F11> {
    #[cfg(test)]
    if std::env::var("KN_NATIVE_LAB").as_deref()==Ok("check"){return None}""")
        out[PC+"render/vr/offscreen.rs"]=read(HERE/"vr_offscreen.rs").encode()
        add("render/screen_tests.rs",read(HERE/"vr_present_test.rs"))
