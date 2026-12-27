"""Reuse Kestrel's offline, closed story catalog through its existing SDK client.
No game files or generated program are copied into the source overlay.
"""
from .migrate import PC, HLE, INPUT, HERE, read, function, edit


def adapt(out,change,add,menu_test):
    for path in sorted((HLE/"story").rglob("*")):
        if path.suffix not in (".rs",".txt"):
            continue
        key=path.relative_to(HLE).as_posix()
        data=read(path)
        for a,b in [
            ("kn_core::","darner_core::"),
            ("kn_pe::","darner_pe::"),
            ("kn_gpu::overlay::Tone","super::Tone"),
            ("crate::modules::xgamesave","crate::system::saves"),
            ("use crate::system::saves;", "use crate::system::saves as xgamesave;"),
            ("crate::vehicle::copy_out","crate::story::copy_out"),
            ("crate::runtime::main_image()", "crate::story::main_image()"),
            ('#[cfg(feature = "diagnostics")]', '#[cfg(test)]'),
            ('#[cfg(all(test, feature = "diagnostics"))]', '#[cfg(test)]'),
            ('crate::settings::is_open()', 'crate::panels::open()'),
            ('crate::mousehook::active()', 'darner_input::kn_look_ready()'),
            ('crate::mousehook::is_menu_or_paused()', 'darner_input::kn_blocked()'),
            ('crate::mousehook::is_map_active()', 'darner_input::kn_map()'),
            ('crate::mousehook::cached_radial_wheel_active()', 'darner_input::kn_wheel()'),
            ('crate::modules::gameinput::mnk::mouse_right_stick_override_active()', 'darner_input::kn_stick()'),
            ('crate::vr::enabled()', 'crate::kn_vr_requested()'),
        ]:
            data=data.replace(a,b)
        out[PC+key]=data.encode()
    change("lib.rs","mod scripthook;","mod scripthook;\nmod story;")
    add("lib.rs",'''pub(crate) fn kn_vr_requested()->bool {
        std::env::var("KN_VR").as_deref()==Ok("1")
    }''')
    # No re-opening or walking another process. Keep the old read guard,
    # title fingerprint and the same named/typed stat restrictions.
    add("story/mod.rs",function(read(HLE/"vehicle.rs"),"pub(crate) fn copy_out("))
    add("story/mod.rs",read(HERE/"story_host.rs"))
    # Native saves are serialized with Ticket/Turn (not the older HLE mutex).
    change("system/mod.rs","mod saves;","pub(crate) mod saves;")
    add("system/saves.rs",'''pub(crate) fn saves_lock()->impl Drop { turn() }
pub(crate) fn parse_manifest(data:&[u8])->Option<Vec<String>> {names_in(data)}''')
    # Only the old story page uses the verified external SDK. It has exclusive
    # ownership of the script route. Never also start the native trainer there.
    start="start.rs"
    change(start,"        render::kn_preflight::check(&places)?;",
           """        render::kn_preflight::check(&places)?;
        crate::story::preflight(&at.cache.data_dir)?;""")
    change(start,'    panels::load(at.data.join("settings.ini"));',
           '''    let story=crate::story::begin(&at.cache.data_dir,base);
    panels::load(at.data.join("settings.ini"));''')
    change(start,'    trainer::rows::load(&at.data.join("settings.ini"));',
           '''    if !crate::story::requested() && !crate::kn_vr_requested(){
        trainer::rows::load(&at.data.join("settings.ini"));
    }''')
    change(start,'''        scripthook::install(title::BUILD, base);
        trainer::install(base);
        impulse::install();''',
           '''        if !crate::story::requested() && !crate::kn_vr_requested() {
            scripthook::install(title::BUILD,base);
            trainer::install(base);
            impulse::install();
        }''')
    change(start,'    let libraries = system::libraries();',
           '''    if let Some(dir)=story {
        if let Err(why)=crate::story::start(&dir) {
            tracing::warn!("KN_NATIVE_STORY sdk=disabled reason={why}");
        }
    }
    let libraries = system::libraries();''')
    # Input is polled at the ordinary native input boundary; the shared
    # camera callback only consumes corrections already computed by the SDK.
    def inp(name,old,new):
        k=INPUT+name
        out[k]=edit(out[k].decode(),old,new).encode()
    out[INPUT+"kn_input.rs"]=read(HERE/"kn_input.rs").encode()
    inp("lib.rs","pub mod hotkeys;","pub mod hotkeys;\nmod kn_input;\npub use kn_input::*;")
    inp("frame.rs","    let mut pad = with_keys(pad, &typed);",
        """    crate::kn_input::sample(pad,passed.has(2),focused && !out);
    let mut pad = with_keys(pad, &typed);""")
    inp("mouselook.rs","    let [dx, dy] = take_delta(block as usize, now_ms);",
        """    let [dx, dy] = take_delta(block as usize, now_ms);
    if let Some((dh,dp))=crate::kn_input::assisted(block as usize,(dx,dy)) {
        // SAFETY: this is the same unlocked look block as the mouse below.
        unsafe {add_turn(block,now_ms,dh,dp)};
    }""")
    out[INPUT+"mouselook.rs"]+=b'''
pub(crate) fn kn_override()->bool {
    RIGHT_STICK_OVERRIDE.load(Ordering::Relaxed)||STICK_ROUTED.load(Ordering::Relaxed)
}
'''
    from . import story_menu
    story_menu.adapt(change,add,menu_test)
