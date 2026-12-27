"""Transplant only the existing, build-specific KN camera & first-person
bindings. Keep the classic table, runtime predicates and loader checks.
Nothing here generates a title image or distributes one.
"""
from .migrate import PC,ROOT,HLE,GAME,read,between,function,edit


def table():
    data=read(GAME/"hooks.rs")
    defs=between(data,"    /// \x60viewport_perspective(viewport,","    /// From SASKOMANDO")
    values=between(data,"    perspective: Some(Function {","    // ja +326h")
    title=data.split("const HOOKS: &[Hooks] = &[Hooks {\n")[1].splitlines()[0]
    if title.strip()!='blake3: "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",':
        raise ValueError("check the classic camera build before porting")
    return """//! Only the VR part of Kestrel's own supported-build table.
#[derive(Clone,Copy,Debug)]
"""+function(data,"pub struct Function {")+"\n#[derive(Clone,Copy,Debug)]\n"+function(data,"pub struct GameTimer {")+"""
pub(super) struct Hooks {
    blake3:&'static str,
"""+defs+"}\nconst HOOKS: &[Hooks] = &[Hooks {\n"+title+"\n"+values+"}];\n"+function(data,"pub fn hooks(")+"\n"


def adapt(out,change,add):
    prefix=PC+"render/vr/"
    out[prefix+"classic.rs"]=table().encode()
    def names(s):
        for was,now in [
            ("kn_hle::vehicle::local_player","darner_input::local_player"),
            ("crate::vehicle::copy_out","crate::story::copy_out"),
            ("crate::vehicle::local_player","darner_input::local_player"),
            ("crate::vehicle::player_components_in_play","darner_input::player_components_in_play"),
            ("crate::vehicle::seat() != crate::vehicle::Seat::None","darner_input::player_in_vehicle()"),
            ("kn_hle::firstperson","crate::engine::first_person"),
            ("crate::firstperson","crate::engine::first_person"),
            ("crate::arms","super::arms"),("crate::aimtarget","super::aimtarget"),
            ("kn_hle::arms","super::arms"),("kn_hle::aimtarget","super::aimtarget"),
            ("kn_gpu::vr","crate::render::vr"),("kn_hle::vr","crate::render::vr"),
            ("kn_loader::","darner_loader::"),("kn_game::hooks::hooks","super::classic::hooks"),
        ]:
            s=s.replace(was,now)
        return s
    for module in ["arms.rs","aimtarget.rs"]:
        data=names(read(HLE/module))
        if module=="aimtarget.rs":
            data=edit(data,"        std::thread::sleep(Duration::from_millis(250));",
                      """        std::thread::sleep(Duration::from_millis(250));
        if !super::active(){PLAYERS.store(0,Ordering::Release);return;}""")
        out[prefix+module]=data.encode()
    src=read(ROOT/"apps/kestrel-next/src/hooks.rs")
    regs=between(src,"    // The game camera's owner is learnt","    true\n}")
    # Install the bindings only when an HMD was selected. Install at
    # startup even if 'hands' happens to be off in the initial settings:
    # a live F10 toggle must work without another launch. The runtime
    # checks hands_enabled and tracking validity on every sample.
    regs=edit(regs,"if kn_hle::vr::aim::wanted() {","if kn_hle::vr::pad::wanted() {")
    bindings=between(src,"/// The title's \x60shot_vector\x60 as it was.","/// The FidelityFX object's render size as it was.")
    out[prefix+"camera.rs"]=names("""//! The original KN camera integration, in the supported offline build only.
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32,AtomicUsize,Ordering};

pub(crate) fn begin(blake3_hex:&str,base:usize) {
    if !super::active() || crate::story::requested() || base==0
        || super::classic::hooks(blake3_hex).is_none()
        || std::env::var("KN_NATIVE_LAB").as_deref()!=Ok("play") { return; }
"""+regs+"""
    if super::pad::wanted() {super::aimtarget::start(base);}
    let has=|flag:&AtomicUsize|flag.load(Ordering::Acquire)!=0;
    tracing::info!("KN_NATIVE_VR camera={} fov={} pairs={} hands={}/{}/{}/{} controller_aim={}",
        has(&CAMERA_APPLY),has(&PERSPECTIVE),has(&TIMER_UPDATE),
        has(&PALETTE_BUILD),has(&PALETTE_BUILD_TOO),has(&BONE_MATRIX),has(&GUN_ATTACH),has(&SHOT_VECTOR));
}
"""+bindings).encode()
    add("render/vr.rs","""mod classic;
mod arms;
mod aimtarget;
pub(crate) mod camera;""")
    change("start.rs","        render::vr::connect_input()?;",
           """        render::vr::connect_input()?;
        render::vr::camera::begin(title::BUILD,base);""")
    change("start.rs",'    online::install(at.data.join("settings.ini"));',
           '''    if !crate::story::requested() && !crate::kn_vr_requested(){
        online::install(at.data.join("settings.ini"));
    }''')
