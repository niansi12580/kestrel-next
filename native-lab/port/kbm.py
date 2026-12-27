"""Windows desktop input parity. Apply to the pinned backend only.

Reuse Classic's wheel, trigger, steering and optical math. Observe Darner's
existing control scan and published lens instead of creating another input
thread, keyboard hook, gamepad or executable-specific action table.
"""
from .migrate import INPUT, PC, HLE, HERE, ROOT, read, edit

OLD = HLE / "modules/gameinput"
MODULE = INPUT + "mnk/classic"


def shared(out):
    def emit(name, data):
        out[MODULE + "/" + name + ".rs"] = data.encode()

    mouse = read(OLD / "mouse.rs")
    vehicle = read(HLE / "vehicle.rs")
    d = read(OLD / "pressure.rs")
    prefix = """// KeyState/capture are handled by the Native sampler.
use super::{lock, PadState};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};
"""
    d = prefix + d[d.index("pub(super) const F5:"):d.index("fn pad_takeover(")]
    d = edit(d, "kn_gpu::overlay::set_trigger_pressure(", "super::publish_pressure(", 2)
    d += """
pub(super) fn update(now:Instant,down:bool,allowed:bool,scrolled:bool)->bool {
    if !down && FLAGS.load(Ordering::Acquire)==0{return false;}
    let mut state=lock(&STATE);
    state.dial.poll(now,down,allowed,scrolled);
    state.publish(now);
    state.dial.levels.is_some()
}

"""
    raw=read(OLD / "pressure.rs")
    d += raw[raw.index("pub(super) fn apply(mut pad:"):raw.index("#[cfg(test)]")]
    # The view and real-pad takeover tests use the Native adapter below.
    tests = read(OLD / "pressure/tests.rs")
    tests = tests.replace("use super::super::with_keys;\n","").replace("super::super::A,","crate::pad::A,")
    pure = tests.split("#[test]")
    keep = [v for v in pure if not any(k in v for k in ("cancel_key(", "pad_takeover(", "KeyState"))]
    emit("pressure", d + "\n#[cfg(test)] mod tests {\n" + "#[test]".join(keep) + "\n}\n")
    emit("scopezoom", read(OLD / "scopezoom.rs"))
    steering = "use super::{lock,Instant,Mutex};\n"
    steering += mouse[mouse.index("const STEER_RELEASE_SCALE:"):mouse.index("/// Capture handoff")]
    steering += mouse[mouse.index("struct SteerFilter"):mouse.index("/// Applies opt-in progressive keyboard steering")]
    emit("steering", steering + """
pub(super) fn reset(){lock(&STEER_FILTER).reset();}
pub(super) fn filter(raw:f32,active:bool,tau:Option<f32>,now:Instant)->f32{
    let Some(ms)=tau else{return raw;};
    let mut state=lock(&STEER_FILTER);
    if !active{state.reset();return raw;}
    state.poll(raw,ms,now)
}
""")
    source = read(OLD / "mnk/reel.rs")
    wind = """// The native action scan already has the live and enabled bits.
mod reading;
use super::{lock,PadState,Seat as VehicleSeat};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::{LazyLock,Mutex};
#[derive(Clone,Copy,PartialEq,Debug)]
pub(super) enum Target {Game,Reel,Text}
#[derive(Clone,Copy,PartialEq,Debug)]
enum WheelHint {Normal,Reel,Read}
"""
    wind += source[source.index("/// Fold a WM_MOUSEWHEEL"):source.index("static TABLES:")]
    wind += source[source.index("static ENABLED:"):source.index("pub(super) fn configure(")]
    wind += source[source.index("// One physical notch"):source.index("pub(super) fn active()")]
    wind = wind.replace("    detector: actions::Detector,\n","").replace("        self.detector.suspend();\n","")
    wind += """
impl Output {
    pub(super) fn driving(&self)->bool{self.stick.is_some() || self.vertical.is_some()}
}
fn publish(hint:WheelHint, moving:bool){
    let value=match hint{WheelHint::Normal=>0,WheelHint::Reel=>1,WheelHint::Read=>2};
    if MOVING.swap(moving,Ordering::Relaxed)!=moving || super::hint()!=value {
        crate::mouselook::clear_motion();
    }
    super::tell_wheel(value);
}

pub(super) fn suspend() {
    if super::hint()!=0 || moving() {
        lock(&STATE).suspend();
        publish(WheelHint::Normal,false);
    }
}

"""
    wind += source[source.index("pub(super) struct Context"):source.index("pub(super) fn poll(now:")]
    wind += """
pub(super) fn poll(now:u64,raw:i32,context:Context,target:Target)->Output{
    if !context.eligible() {suspend();return Output::default();}
    if super::hint()==0 && target==Target::Game && !context.read_held && !context.alt && raw==0 {
        return Output::default();
    }
    let mut state=lock(&STATE);
    let target=if context.menu {Target::Game}else{target};
    let (hint,out)=state.route(now,raw,target,&context);
    publish(hint,out.stick.is_some()||out.vertical.is_some());
    out
}
"""
    # Same pulse timing, detents, reversals and stick priority on both
    # backends. The two Classic keyboard fixtures have Native equivalents.
    cases = read(OLD / "mnk/reel/tests.rs").split("#[test]")
    wind += "\n#[cfg(test)] mod tests {\n"
    wind += "#[test]".join(case for case in cases if "stand_in_pad_with" not in case)
    emit("reel",wind+"\n}\n")
    emit("reel/reading",read(OLD / "mnk/reel/reading.rs"))
    main=read(HERE / "kn_classic.rs")
    main+="\n"+vehicle[vehicle.index("const SCOPED_RIFLES:"):vehicle.index("];",vehicle.index("const SCOPED_RIFLES:"))+2]
    main+="\n"+mouse[mouse.index("const SCOPE_VIEW:"):mouse.index("pub const DEFAULT_SMOOTH_STEER_MS")]
    main+=mouse[mouse.index("fn magnified_scale("):mouse.index("/// Scales the title's look-block")]
    out[MODULE+".rs"]=main.encode()
    emit("tests",read(HERE / "kn_classic_tests.rs"))
    defaults=read(ROOT/"scripts/native-bindings.default.ini")
    if '"#' in defaults:
        raise ValueError("invalid control template")
    return defaults


def adapt(out,change,add):
    template=shared(out)
    def inp(name,old,new,n=1):
        key=INPUT+name
        out[key]=edit(out[key].decode(),old,new,n).encode()
    def mnk(old,new,n=1):
        inp("mnk.rs",old,new,n)

    # Start in the English keyboard layout on desktop, without locking the
    # setting. Saved choices, pad-only sessions and VR keep their own values.
    inp("ways.rs", "static ON: AtomicU32 = AtomicU32::new(0b0000_1110);",
        """static ON: std::sync::LazyLock<AtomicU32> = std::sync::LazyLock::new(|| {
    let mut bits = 0;
    for (i, &(row, default)) in SWITCHES.iter().enumerate() {
        if default || (row == "english_keyboard" && crate::kn_classic_keys()) {
            bits |= 1 << i;
        }
    }
    AtomicU32::new(bits)
});""")
    # No second renderer/SDK or title reader. These are the two booleans
    # and vertical field of view already available during the native frame.
    inp("lib.rs","mod kn_input;", """mod kn_input;
pub fn kn_classic_keys()->bool{mnk::classic::enabled()}
pub fn kn_key_check()->Result<(),String>{mnk::classic::preflight()}
pub fn kn_pressure()->Option<[u8;2]>{mnk::classic::levels()}
pub fn kn_wheel_hint()->u8{mnk::classic::hint()}
pub fn kn_mouse_options()->(f32,f32,bool){
    let o=mnk::classic::options(); (o.ads,o.scope,o.wheel_zoom)
}
pub fn kn_set_mouse_option(key:&str,value:f32)->bool{mnk::classic::keep(key,value)}
pub fn kn_wants_fov()->bool{mnk::classic::wants_view()}
pub fn kn_lens(value:f32){mnk::classic::lens(value)}""")
    change("start.rs","        crate::story::preflight(&at.cache.data_dir)?;",
        "        darner_input::kn_key_check()?;\n        crate::story::preflight(&at.cache.data_dir)?;")
    change("engine/view_angle.rs","    if Fov::ALL.iter().all(|&view| asked(view) <= 0.0) {",
        "    if !darner_input::kn_wants_fov() && Fov::ALL.iter().all(|&view| asked(view) <= 0.0) {")
    change("engine/view_angle.rs","    if let Some((native, mode)) = unsafe { gameplay_lens(base) } {",
        """    let lens=unsafe { gameplay_lens(base) };
    if darner_input::kn_wants_fov() {darner_input::kn_lens(lens.map_or(0.,|v|v.0));}
    if let Some((native, mode)) = lens {""")
    car=out[INPUT+'vehicle.rs'].decode()
    h=car.index("pub(crate) fn unarmed() -> bool {")
    whole=car[h:car.index("\n}",h)+2]
    read_weapon=whole.replace("fn unarmed() -> bool","fn kn_equipped() -> Option<u32>").replace(
        "    const NOTHING: u32 = 0xa271_9263;\n","").replace("return false;", "return None;")
    read_weapon=edit(read_weapon,
        ".is_some_and(|(at, size)| size >= HELD + 4 && ((at + HELD) as *const u32).read_unaligned() == NOTHING)",
        ".filter(|(_, size)| *size >= HELD + 4).map(|(at, _)| ((at + HELD) as *const u32).read_unaligned())")
    inp("vehicle.rs",whole,"pub(crate) fn unarmed() -> bool {kn_equipped()==Some(0xa271_9263)}\n"+read_weapon)
    inp("vehicle.rs","now.saturating_sub(last_move_us) < AUTO_CENTER_IDLE_DELAY_US",
        "now.saturating_sub(last_move_us) < if crate::kn_classic_keys(){crate::mnk::classic::options().auto_us}else{AUTO_CENTER_IDLE_DELAY_US}")
    inp("vehicle.rs","F5 on-foot toggle","Alt + mouse for right stick")
    inp("frame.rs","    let typed = mnk::sample(window.filter(|_| !out),",
        """    if crate::kn_classic_keys(){mnk::classic::physical(pad);}
    let typed = mnk::sample(window.filter(|_| !out),""")
    inp("actions.rs","pub fn is(line: &str) -> bool {",
        """pub(crate) fn kn_assigned(vk: u8) -> bool {
    let bound = BOUND.read().unwrap_or_else(PoisonError::into_inner);
    bound.actions.iter().chain(&bound.others).any(|keys| keys.contains(&vk))
}

pub fn is(line: &str) -> bool {""")
    inp("kn_input.rs","if !(i.enabled)() || !frame::is_the_games()",
        "if crate::mnk::classic::pressure_on() || crate::kn_wheel_hint()!=0 || !(i.enabled)() || !frame::is_the_games()")
    inp("kn_input.rs","        kn_stick(),","        kn_stick() || crate::mnk::classic::pressure_on() || crate::kn_wheel_hint()!=0,")
    # Exactly one pass over the already validated mappings. The two axes
    # must both be active in that pass. A reader loses to an actual reel.
    a="native_actions.rs"
    inp(a,"struct MinigameScan {\n","struct MinigameScan {\n    kn_wheel:u8,\n")
    inp(a,"const IDLE: Self = Self { stick:","const IDLE: Self = Self { kn_wheel:0, stick:")
    inp(a,"    let mut first_active_non_camera: Option<u16> = None;",
        "    let mut kn_wheel=0u8;\n    let mut first_active_non_camera: Option<u16> = None;")
    inp(a,"                    if minigame_ctls.contains(&ctl) {",
        """                    if crate::kn_classic_keys() && usize::from(ctl)<controls_count && controls_ptr!=0 {
                        // Same bounds, active mapping and enabled check as the native scan above.
                        let hash=unsafe {control_hash(controls_ptr,usize::from(ctl))};
                        kn_wheel|=mnk::classic::wheel_action(key==RIGHT_X,hash);
                    }
                    if minigame_ctls.contains(&ctl) {""")
    inp(a,"MinigameScan { stick, trigger_pair: script_lt && script_rt, drill }",
        "MinigameScan { kn_wheel, stick, trigger_pair: script_lt && script_rt, drill }")
    inp(a,"            let (context, matched_ctl) = scan.stick;",
        """            if crate::kn_classic_keys() {
                mnk::classic::observe_actions(if world && !paused && !crate::held_out(){scan.kn_wheel}else{0});
            }
            let (context, matched_ctl) = scan.stick;""")
    mnk("use crate::keys::{self, Keys};","use crate::keys::{self, Keys};\npub(crate) mod classic;")
    # Kestrel uses Shift for LS and Ctrl for RS. They are legitimate
    # pitch keys on an aircraft, just as they are arm controls on land.
    mnk("overlaps(vk, key) && !(bit == A && overlaps(vk, 0x10))",
        """overlaps(vk, key)
                        && !(classic::enabled() && ((bit == LEFT_STICK && overlaps(vk, 0x10))
                            || (bit == RIGHT_STICK && overlaps(vk, 0x11))))
                        && !(bit == A && overlaps(vk, 0x10))""")
    mnk("pub(crate) const DEFAULT_BINDINGS_INI:",'const KESTREL_KEYS:&str=r#"'+template+'"#;\npub(crate) const DEFAULT_BINDINGS_INI:')
    mnk("    change(|_, _, _| Ok(DEFAULT_BINDINGS_INI.to_owned()))",
        "    change(|_, _, _| Ok(if classic::enabled(){KESTREL_KEYS}else{DEFAULT_BINDINGS_INI}.to_owned()))")
    # Never rebind F5 behind a player's back. It remains an ordinary
    # assignable VK; the dedicated action only runs when no binding owns it.
    mnk("                    0x74 /* VK_F5 */ => {","                    0x74 /* VK_F5 */ if !classic::enabled() => {")
    mnk("    if message == wm::WM_KILLFOCUS {\n        crate::menumouse::cancel();", """    if classic::enabled(){
        match message {
            wm::WM_CANCELMODE|wm::WM_CAPTURECHANGED|wm::WM_KILLFOCUS=>classic::cancel(keys::held().buttons()),
            wm::WM_KEYDOWN|wm::WM_KEYUP if wparam==0x74=>classic::f5_key(message==wm::WM_KEYDOWN),
            wm::WM_RBUTTONDOWN|wm::WM_RBUTTONDBLCLK=>classic::button(true),
            wm::WM_RBUTTONUP=>classic::button(false),
            _=>{}
        }
    }
    if message == wm::WM_KILLFOCUS {
        crate::menumouse::cancel();""")
    mnk("    is_mouse_button(vk)\n        && crate::mouselook::ui_mode()", """    is_mouse_button(vk)
        && !(matches!(vk,1|2) && classic::pressure_on())
        && crate::mouselook::ui_mode()""")
    mnk("                crate::menumouse::window_message(ui, hwnd, message, wparam, lparam);",
        """                if message == wm::WM_MOUSEWHEEL && ui == UiMode::Menu && classic::enabled()
                    && !USER_UNLOCKED.load(Relaxed) && !crate::held_out() && crate::ways::on("mouse_capture")
                    && unsafe { wm::GetForegroundWindow() } == hwnd
                    && classic::menu_wheel(wparam) {
                    return Some(0);
                }
                crate::menumouse::window_message(ui, hwnd, message, wparam, lparam);""")
    mnk("            wheel_scroll(hwnd, i32::from((wparam >> 16) as u16 as i16));",
        """            if classic::enabled() {
                if !crate::held_out() && !USER_UNLOCKED.load(Relaxed) && crate::ways::on("mouse_capture")
                    && unsafe{wm::GetForegroundWindow()}==hwnd {classic::packet(wparam);}
            } else {
                wheel_scroll(hwnd, i32::from((wparam >> 16) as u16 as i16));
            }""")
    mnk("                        if unlocked {\n                            crate::mouselook::set_captured", """                        if unlocked {
                            classic::cancel(keys::held().buttons());
                            crate::mouselook::set_captured""")
    mnk("    let Some(hwnd) = window else {\n        crate::mouselook::set_captured", """    let Some(hwnd) = window else {
        classic::cancel(physical);
        crate::mouselook::set_captured""")
    mnk("    m.sync_window(hwnd as usize, lost);", """    if lost {classic::cancel(physical);}
    m.sync_window(hwnd as usize, lost);""")
    mnk("    let swallowed = ignored_buttons() & physical;","    let mut swallowed = ignored_buttons() & physical;")
    mnk("    let wheel_key = wheel().poll(ms);", """    let kn=classic::enabled();
    let control=!lost && !USER_UNLOCKED.load(Relaxed) && crate::ways::on("mouse_capture");
    let routed=classic::for_frame(b,keys,physical,now,control && ui != UiMode::Map,phone);
    if routed.selectors {
        swallowed|=6;
        keys=keys.without([1u8,2].into_iter().collect());
    }
    if routed.wheel!=0 && control && ui==UiMode::None {
        wheel().scroll(routed.wheel);
        if phone==Phone::Away && crate::native_actions::right_stick_context(crate::vehicle::seat)!=StickContext::Radio {
            crate::native_actions::note_wheel(routed.wheel);
        }
    }
    let wheel_key = wheel().poll(ms);""")
    # Keep the native automatic right stick (including on a reel). Only
    # yield it while a wheel pulse actually supplies the virtual stick.
    mnk("    let pos_mode = positional_mode(", "    let pos_mode = routed.stick_mode(")
    mnk("    let native = native_eligible && !positional_stick && !mouse_flies;",
        """    let native = native_eligible && !positional_stick && !mouse_flies;
    if kn {classic::look_mode(native && !phone_up && !radial_wheel && !routed.active,actual_seat);}""")
    mnk("    let paired = mode.paired();", """    let mode=if kn {TriggerMode::Off}else{mode};
    let paired = mode.paired();""")
    # Keep the seat-specific prompts but do not remap a literal Kestrel
    # steering, gas, brake or horn key through another controller layout.
    mnk("    let selected = if (on_foot && b.auto_pad_layout) || route_driving {",
        """    let selected = if kn && route_driving {
        m.routing=HeldLayout::default();
        PadLayout::default()
    } else if (on_foot && b.auto_pad_layout) || route_driving {""")
    mnk("    Some(m.triggers.finish(pad, on_foot && !unlocked))", """    if kn && in_world {
        if actual_seat==Seat::None||driving {
            classic::legacy(b,&held,driving,radial_wheel,quick_nav,unlocked||phone_up,&mut pad);
        }
        pad.left_x=classic::steer(pad.left_x,driving&&!radial_wheel&&!phone_up,now);
    }
    let mut result=m.triggers.finish(pad,on_foot&&!unlocked&&!routed.active);
    result.pad=routed.apply(result.pad);
    Some(result)""")
    mnk("    let in_world = ui == UiMode::None;\n    // Flight", """    let kn=classic::enabled();
    let in_world = ui == UiMode::None;
    // Flight""")
    mnk("    let mut buttons = b\n        .buttons\n        .iter()\n        .filter(|&&(vk, bit)| {\n            !(driving_buttons && lean_key(vk))",
        """    let mut buttons = b
        .buttons
        .iter()
        .filter(|&&(vk, bit)| {
            !(driving_buttons && lean_key(vk))
                && (!kn || !in_world || seat!=Seat::None || classic::foot_shift(b,vk,bit,&held))
                && !(kn && driving && gameplay_controls.phone && lean_key(vk))""")
    mnk("        left_y = if cinematic && lean == 0.0 {", """        left_y = if kn && cinematic {0.0} else if cinematic && lean == 0.0 {""")
    mnk("    if in_world && b.focus.iter().copied().any(other_held) {", """    if kn && driving && gameplay_controls.phone && classic::phone_ctrl(b,keys) {buttons|=B;}
    if in_world && (!kn || (seat==Seat::None&&!radial_wheel&&!gameplay_controls.phone&&!quick_nav_held))
        && b.focus.iter().copied().any(other_held) {""")
    mnk("    let horn_active = driving_shortcuts && b.horn != 0;",
        "    let horn_active = (driving_shortcuts || (kn && driving_buttons && !quick_nav_held)) && b.horn != 0;")
    mnk("    let (mut left_x, mut left_y) = normalize_unit_circle(move_right - move_left, left_y);", """    let (mut left_x, mut left_y) = if kn&&driving{(move_right-move_left,left_y)}
    else{normalize_unit_circle(move_right - move_left, left_y)};""")
    aim(inp)
    display(change,add)
    menu(out,change)
    if PC+"render/vr/xr_mock.rs" in out:
        add("panels/f1/look.rs",read(HERE/"kn_mouse_menu_test.rs"))


def aim(inp):
    def patch(old,new):
        inp("mouselook.rs",old,new)
    patch("static RAW_DELTA: LookMotion = LookMotion::new();",
        """static RAW_DELTA: LookMotion = LookMotion::new();
static KN_RMB_DELTA: LookMotion = LookMotion::new();""")
    patch("    RAW_DELTA.clear();","    RAW_DELTA.clear();\n    KN_RMB_DELTA.clear();")
    patch("    // Relative motion only (a tablet's absolute positions are left out).",
        """    if crate::kn_classic_keys(){
        // SAFETY: RAWINPUT type RIM_TYPEMOUSE was verified above. Account
        // for button-only packets before motion, including a release.
        crate::mnk::classic::raw_button(unsafe{mouse.Anonymous.Anonymous.usButtonFlags});
        if crate::mnk::classic::mute_motion(){return;}
    }
    // Relative motion only (a tablet's absolute positions are left out).""")
    patch("            RAW_DELTA.add(mouse.lLastX, mouse.lLastY, now_us());",
        """            let bucket=if crate::mnk::classic::held_packet(){&KN_RMB_DELTA}else{&RAW_DELTA};
            bucket.add(mouse.lLastX,mouse.lLastY,now_us());""")
    patch("    let Some((dx, dy)) = RAW_DELTA.take(last, now) else {", """    if crate::kn_classic_keys() {
        let (free,held)=(RAW_DELTA.take(last,now),KN_RMB_DELTA.take(last,now));
        if free.is_none()&&held.is_none() {
            *latch=NOTHING;
            return [0.;2];
        }
        let turn=crate::mnk::classic::counts(free.unwrap_or_default(),held.unwrap_or_default());
        *latch=(block,now,engine_ms,turn);
        return turn;
    }
    let Some((dx, dy)) = RAW_DELTA.take(last, now) else {""")
    patch(" * if AIMING.load(Ordering::Relaxed) { *AIMED } else { 1.0 };",
          " * if !crate::kn_classic_keys() && AIMING.load(Ordering::Relaxed) { *AIMED } else { 1.0 };")
    patch("    let (sx, sy) = unsafe { (zoom(block, 0x30), zoom(block, 0x34)) };",
        """    let (sx, sy) = unsafe { (zoom(block, 0x30), zoom(block, 0x34)) };
    let (sx,sy)=if crate::kn_classic_keys(){
        (crate::mnk::classic::optical(sx),crate::mnk::classic::optical(sy))
    }else{(sx,sy)};""")
    patch("    AIMING.store(on && *AIMED != 1.0 && weapon(), Ordering::Relaxed);",
        "    AIMING.store(!crate::kn_classic_keys() && on && *AIMED != 1.0 && weapon(), Ordering::Relaxed);")


def display(change,add):
    # Wake the panel only on changes. A dial does not turn on F9 or fill
    # the notification queue with expired percentages.
    change("panels/notice.rs","pub(crate) fn brief(text: &str) {", """pub(crate) fn brief(text: &str) {
    if text=="KN_CLASSIC_DIAL"{tell(Event::Changed);return;}""")
    change("panels/notice.rs","pub(super) struct Notices {", """pub(super) struct Notices {
    kn_dial:Option<[u8;2]>,
    kn_wheel:u8,""")
    change("panels/notice.rs","        let at_once = lock(&AT_ONCE).take();", """        let levels=darner_input::kn_pressure();
        let wheel=darner_input::kn_wheel_hint();
        let changed=self.kn_dial!=levels || self.kn_wheel!=wheel;
        self.kn_dial=levels;
        self.kn_wheel=wheel;
        let at_once = lock(&AT_ONCE).take();""")
    change("panels/notice.rs","        self.turn_with(&mut waiting, now)",
        "        self.turn_with(&mut waiting, now) || changed")
    change("panels/notice.rs","        let (original, _) = self.now.as_ref()?;",
        """        if let Some(levels)=self.kn_dial {
            return Some(kn_dial_page(levels));
        }
        if self.now.is_none()&&self.kn_wheel!=0{
            return Some(kn_wheel_page(self.kn_wheel==1));
        }
        let (original, _) = self.now.as_ref()?;""")
    add("panels/notice.rs",read(HERE/"kn_key_hud.rs"))


def menu(out, change):
    import json
    def levels(stop):
        values=[(f"{n/100:.2f}", f"{n}%") for n in range(10,stop+1,5)]
        return "&["+", ".join(f'("{v}", "{label}")' for v,label in values)+"]"
    def row(key,values):
        return f'    Start {{ key: "{key}", store: Store::Controls, values: {values}, first: None }},\n'
    key="panels/f1/extra.rs"
    change(key,'values: &[("truekeys", "TrueKeys"), ("darner", "Darner")],',
           'values: &[("truekeys", "TrueKeys"), ("darner", "Kestrel-Next")],')
    change(key,'fn default_of(o: &Start) -> usize {',
           '''pub(super) fn default_of(o: &Start) -> usize {
    if o.key == "english_keyboard" && darner_input::kn_classic_keys() {return 1;}''')
    anchor='    Start { key: "invert_y", store: Store::Controls, values: OFF_ON, first: Some("DARNER_MOUSE_INVERT_Y") },'
    change(key,anchor,row("aim_sensitivity",levels(100))+row("scope_sensitivity",levels(200))+
           row("scroll_scope_zoom","ON_OFF")+anchor)
    change(key,'            "invert_y" => return usize::from(mouse::look_invert_y()),',
        '''            "aim_sensitivity" => return nearest(o, darner_input::kn_mouse_options().0),
            "scope_sensitivity" => return nearest(o, darner_input::kn_mouse_options().1),
            "scroll_scope_zoom" => return usize::from(!darner_input::kn_mouse_options().2),
            "invert_y" => return usize::from(mouse::look_invert_y()),''')
    change(key,'    if o.key == "panel_scale" { o.values.iter().position',
        '''    if o.key=="aim_sensitivity"{return nearest(o,0.60);}
    if o.key=="scope_sensitivity"{return nearest(o,1.00);}
    if o.key == "panel_scale" { o.values.iter().position''')
    change(key,'                "invert_y" => mouse::set_invert_y(value == "1"),',
        '''                "aim_sensitivity" | "scope_sensitivity" | "scroll_scope_zoom" => {
                    if !darner_input::kn_set_mouse_option(o.key,value.parse().unwrap_or(1.0)){
                        s.menu.note=Some("Check controls.ini".to_owned());
                    }
                    return;
                }
                "invert_y" => mouse::set_invert_y(value == "1"),''')
    look="panels/f1/look.rs"
    change(look,'&["+sensitivity", "+native_mouse",','&["+sensitivity", "+aim_sensitivity", "+scope_sensitivity", "+scroll_scope_zoom", "+native_mouse",')
    change(look,"                            if let Some(key) = k.strip_prefix('+') {",
        """                            if let Some(key) = k.strip_prefix('+') {
                                if !darner_input::kn_classic_keys() &&
                                   matches!(key,"aim_sensitivity"|"scope_sensitivity"|"scroll_scope_zoom"){return None;}""")
    change(look,'                let default = if super::extra::STARTS[i].key == "vehicle_auto_center"',
        '''                let default = if matches!(super::extra::STARTS[i].key,
                    "aim_sensitivity" | "scope_sensitivity" | "english_keyboard") {
                    super::extra::default_of(&super::extra::STARTS[i])
                }
                else if super::extra::STARTS[i].key == "vehicle_auto_center" && !darner_input::kn_classic_keys()''')
    change(look,'| "sensitivity" | "invert_y" | "vehicle_auto_center" | "wheel_invert" | "lmb_melee"',
        '| "sensitivity" | "aim_sensitivity" | "scope_sensitivity" | "scroll_scope_zoom" | "invert_y" | "vehicle_auto_center" | "wheel_invert" | "lmb_melee"')
    change(look,'value: if o.key == "sensitivity" { format!("{:.2}", mouse::look_sensitivity()) } else { values[at].clone() },',
        '''value: match o.key {
                            "sensitivity"=>format!("{:.2}",mouse::look_sensitivity()),
                            "aim_sensitivity"=>format!("{:.0}%",100.*darner_input::kn_mouse_options().0),
                            "scope_sensitivity"=>format!("{:.0}%",100.*darner_input::kn_mouse_options().1),
                            _=>values[at].clone(),
                        },''')
    change("panels/f1/base/ready.rs",'"sensitivity", "invert_y", "vehicle_auto_center"',
           '"sensitivity", "aim_sensitivity", "scope_sensitivity", "scroll_scope_zoom", "invert_y", "vehicle_auto_center"')
    labels={
        'pc_controls':[
            ("Keyboard and mouse","Kestrel-Next: move the mouse to control the right stick automatically in lockpicking and hotwiring. Hold Alt for manual control. Tap F5 for trigger pressure."),
            ("键盘和鼠标操作","Kestrel-Next：开锁、接线时直接移动鼠标就能控制右摇杆，无需按 Alt。也可按住 Alt 手动接管。短按 F5 调节双扳机力度。"),
            ("鍵盤和滑鼠操作","Kestrel-Next：開鎖、接線時直接移動滑鼠就能控制右搖桿，無需按 Alt。也可按住 Alt 手動接管。短按 F5 調節雙扳機力度。")],
        'aim_sensitivity':[
            ("Right-click aim sensitivity","On foot only. 60% matches Classic. Does not slow free look or a magnified rifle scope."),
            ("右键瞄准灵敏度","仅影响步行时按住右键的鼠标移动。旧版默认 60%，不影响自由视角与高倍镜。"),
            ("右鍵瞄準靈敏度","僅影響步行時按住右鍵的滑鼠移動。經典版預設 60%，不影響自由視角與高倍鏡。")],
        'scope_sensitivity':[
            ("Rifle scope sensitivity","Separate multiplier for magnified sniper and marksman scopes. 100% follows optical zoom."),
            ("开镜灵敏度","狙击枪、精确射手步枪高倍镜的独立倍率。100% 跟随实际放大倍率，不叠加右键减速。"),
            ("開鏡靈敏度","狙擊槍、精確射手步槍高倍鏡的獨立倍率。100% 跟隨實際放大倍率，不疊加右鍵減速。")],
        'scroll_scope_zoom':[
            ("Wheel scope zoom","In a rifle scope: wheel to zoom. In a document: wheel to scroll. While fishing: down to reel, up to stop. F5 toggles trigger pressure. Right stick minigames still follow the mouse automatically."),
            ("滚轮开镜变焦","开镜用滚轮变焦；看文档时滚动文字；钓鱼时向下收线、向上急停。短按 F5 调节扳机。开锁等小游戏自动接管鼠标，无需按 Alt。"),
            ("滾輪開鏡變焦","開鏡用滾輪變焦；看文件時捲動文字；釣魚時向下收線、向上急停。短按 F5 調節扳機。開鎖等小遊戲自動接管滑鼠，無需按 Alt。")],
    }
    for lang,slot in (("en",0),("zh-CN",1),("zh-TW",2)):
        path=f"locales/{lang}.json"
        data=json.loads(out[path])
        for key in ("look.profile.darner", "look.reset_controls.about", "look.default.layer_name",
                    "look.start.menu_mouse.about", "look.start.game_keyboard.about",
                    "look.start.bindings_only.about", "look.start.wheel_hold.about",
                    "look.start.wheel_sensitivity.about"):
            if key in data["messages"]:
                data["messages"][key]=data["messages"][key].replace("Darner", "Kestrel-Next")
        if lang=="en":
            data["messages"]["look.start.game_keyboard.about"]=data["messages"]["look.start.game_keyboard.about"].replace("F1 ", "F10 ")
        for option,strings in labels.items():
            for k,v in zip(("label","about"),strings[slot]):
                data["messages"][f"look.start.{option}.{k}"]=v
        out[path]=(json.dumps(data,ensure_ascii=False,indent=4)+"\n").encode()
