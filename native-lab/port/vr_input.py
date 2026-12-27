"""Wire the classic controller and head sample into Native's existing input APIs."""
from .migrate import PC,HLE,HERE,INPUT,edit,function,read


def adapt(out,change,add):
    def update(name,before,after):
        key=INPUT+name
        out[key]=edit(out[key].decode(),before,after).encode()
    out[INPUT+"kn_vr_input.rs"]=read(HERE/"vr_input.rs").encode()
    update("lib.rs","mod kn_input;","""mod kn_input;
mod kn_vr_input;
pub use kn_vr_input::{KnVr,kn_vr_register};
pub use vehicle::{camera_on_player,local_player,player_components_in_play};""")
    v=read(HLE/"vehicle.rs")
    for fn in ("pub fn camera_on_player(", "pub fn local_player(", "pub(crate) fn player_components_in_play("):
        out[INPUT+"vehicle.rs"]+=("\n"+function(v,fn).replace("pub(crate) fn","pub fn")+"\n").encode()
    update("frame.rs","    rumble::route(&reader.motors);",
           """    let (all,xr)=crate::kn_vr_input::reading(all,!pads::left_out());
    let used=if xr {Some(LastInput::Pad)} else {used};
    rumble::route(&reader.motors);""")
    update("rumble.rs","        wanted.motors = motors;","""        wanted.motors = motors;
        crate::kn_vr_input::motors(motors.speeds());""")
    update("rumble.rs","    wanted().feedback = feedback;","""    let mut w=wanted();
    w.feedback=feedback;
    crate::kn_vr_input::motors(w.motors.speeds());""")
    update("rumble.rs","        wanted.over = true;","""        wanted.over = true;
        crate::kn_vr_input::motors((0,0));""")
    # This callback is shared with native mouse, pad-only and TrueKeys;
    # not the mouse-only tail. The headset angle is already in radians.
    update("mouselook.rs","    if crate::sdl::gyro::is_there() {\n        if !block_locked",
           """    if let Some((dh,dp))=crate::kn_vr_input::head(block as usize,!block_locked)
        && dh.abs()+dp.abs()>1e-5 {
        // SAFETY: looked() validated the live, unlocked camera above.
        unsafe {add_turn(block,now_ms,dh,dp)};
    }
    if crate::sdl::gyro::is_there() {
        if !block_locked""")
    pad=read(HLE/"modules/gameinput/vrpad.rs")
    pad=pad[pad.index("fn at_slot_0("):].replace("super::super::","darner_input::pad::")
    out[PC+"render/vr/controllers.rs"]=("""use super::pad;
use darner_input::pad::PadState;
pub(super) fn input(host:PadState)->(PadState,bool) {
    if !super::receives(){return (host,false)}
    let xr=pad::pad();
    let used=xr.as_ref().is_some_and(|v|v.buttons!=0 || v.left_trigger>0.25 || v.right_trigger>0.25
        || v.left_stick.iter().chain(&v.right_stick).any(|a|a.abs()>0.25));
    (at_slot_0(Some(host),xr.as_ref()),used)
}
"""+pad).encode()
    add("render/vr.rs","""mod controllers;
pub(crate) fn connect_input() -> Result<(),String> {
    if !enabled() || !active() { return Ok(()); }
    predict_riding_from(darner_input::player_in_vehicle);
    camera_on_player_from(darner_input::camera_on_player);
    whole_interface_from(||crate::panels::open() || darner_input::kn_wheel()
        || darner_input::kn_map() || darner_input::kn_blocked());
    if !darner_input::kn_vr_register(darner_input::KnVr {
        controllers:pad::wanted(), pad:controllers::input, head:take_head_look, rumble:pad::rumble,
    }){return Err("OpenXR input was already connected".to_owned())}
    tracing::info!("KN_NATIVE_VR head=connected controllers={} feedback=paired",pad::wanted());
    Ok(())
}""")
    change("start.rs","        darner_input::install(base, host)?;",
           """        darner_input::install(base, host)?;
        render::vr::connect_input()?;""")
    # Record the camera the engine really used, not only the last F7
    # setting. A suppressed first person prompt is not a live hand rig.
    change("engine/first_person.rs","        let suppressed = blocked_for_entry || suspended_fp != 0 || director_override != 0 || ext_suppress;",
           """        let suppressed = blocked_for_entry || suspended_fp != 0 || director_override != 0 || ext_suppress;
        KN_FIRST.store(mode==FIRST_PERSON && gameplay_dominant && !suppressed,Ordering::Release);""")
    add("engine/first_person.rs","""static KN_FIRST:AtomicBool=AtomicBool::new(false);
pub(crate) fn on_player()->bool {
    on() && KN_FIRST.load(Ordering::Acquire) && darner_input::camera_on_player()
        && crate::render::vr::immersive_shown() && !crate::panels::open()
}""")
