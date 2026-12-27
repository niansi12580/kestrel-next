"""The four persistent OpenXR settings, live F10 rows and one-shot recenter."""
from .migrate import PC,GAME,HERE,read,between,edit


def settings(out,change,add):
    path="native/crates/darner-game/src/settings.rs"
    s=out[path].decode()
    source=read(GAME/"settings.rs")
    s=edit(s,"    AntiLag2,","    AntiLag2,\n    VrMode, VrHud, VrHeadLook, VrHands,")
    s=edit(s,"            Target::Reflex | Target::AntiLag2 => Some(\"on\"),",'''            Target::VrMode => Some("immersive"),
            Target::VrHud => Some("panel"),
            Target::Reflex | Target::AntiLag2 | Target::VrHeadLook | Target::VrHands => Some("on"),''')
    s=edit(s,"            | Target::AntiLag2\n","            | Target::AntiLag2\n            | Target::VrMode | Target::VrHud | Target::VrHeadLook | Target::VrHands\n")
    rows=""
    for key in ("vr_mode","vr_hud","vr_head_look","vr_hands"):
        block=between(source,'    Setting {\n        key: "'+key+'",','\n    },')+'\n    },\n'
        block=block.replace("Page::Controls","Page::Picture")
        block=edit(block,"        group: None,\n        series_x: None,\n","")
        # The native two-position widget indexes from 0 (false) to 1.
        block=block.replace('c("immersive", 1.0), c("screen", 0.0)','c("screen", 0.0), c("immersive", 1.0)')
        block=block.replace('c("panel", 1.0), c("world", 0.0)','c("world", 0.0), c("panel", 1.0)')
        rows+=block
    mark='    Setting {\n        key: "reflex",'
    out[path]=edit(s,mark,rows+mark).encode()
    key="settings/mod.rs"
    change(key,"        Target::Reflex => crate::render::reflex::set(value),",
           """        Target::VrMode => if crate::kn_vr_requested(){crate::render::vr::set_live_mode_immersive(value!=Some(0.0))},
        Target::VrHud => if crate::kn_vr_requested(){crate::render::vr::set_live_hud_panel(value!=Some(0.0))},
        Target::VrHeadLook => if crate::kn_vr_requested(){crate::render::vr::set_live_head_look(value!=Some(0.0))},
        Target::VrHands => if crate::kn_vr_requested(){crate::render::vr::set_live_hands(value!=Some(0.0))},
        Target::Reflex => crate::render::reflex::set(value),""")
    change(key,"        Target::ScreenEffect(effect) => engine::effects::keep(effect, value != Some(0.0)),",
           """        Target::ScreenEffect(effect) => engine::effects::keep(effect, value != Some(0.0)
            && !(matches!(effect,darner_game::settings::ScreenEffect::DepthOfField) && crate::render::vr::depth_of_field_off())),""")
    # F11 is a live adjustment, not a write to the player's INI. The
    # headset thread must never wait for the settings mutex or file I/O.
    change(key,"pub(crate) fn shown() -> Vec<Shown> {\n    let guard = state();",
           """pub(crate) fn shown() -> Vec<Shown> {
    let mut guard = state();
    if let Some(on)=crate::render::vr::take_mode_key()
        && let Some(o)=guard.as_mut().and_then(|s|s.opts.iter_mut().find(|o|o.def.target==Target::VrMode)) {
        o.pick=Some(usize::from(on));
    }""")
    key="render/vr.rs"
    change(key,"    let prev_override = LIVE_MODE_IMMERSIVE.swap(next, Ordering::AcqRel);",
           """    MODE_KEY.store(false,Ordering::Release);
    let prev_override = LIVE_MODE_IMMERSIVE.swap(next, Ordering::AcqRel);""")
    change(key,"""                let now = !IMMERSIVE.fetch_xor(true, Ordering::AcqRel);
                LIVE_MODE_IMMERSIVE.store(if now { 2 } else { 1 }, Ordering::Release);
                MODE_SWITCHED.store(true, Ordering::Release);""","""                let now = key_mode();""")
    add(key,"""static MODE_KEY:AtomicBool=AtomicBool::new(false);
pub(crate) fn key_mode()->bool {
    let now=!IMMERSIVE.fetch_xor(true,Ordering::AcqRel);
    LIVE_MODE_IMMERSIVE.store(if now {2}else{1},Ordering::Release);
    MODE_SWITCHED.store(true,Ordering::Release);
    MODE_KEY.store(true,Ordering::Release);
    crate::panels::changed();
    now
}
pub(crate) fn take_mode_key()->Option<bool>{
    MODE_KEY.swap(false,Ordering::AcqRel).then(|| IMMERSIVE.load(Ordering::Acquire))
}
#[cfg(test)]
pub(crate) fn controls_for_test()->[bool;5] {
    [IMMERSIVE.load(Ordering::Acquire),hud_shown()==hud::Shown::Panel,head_look_enabled(),hands_enabled(),RECENTER.load(Ordering::Acquire)]
}""")


def adapt(out,change,add,menu_test):
    settings(out,change,add)
    out[PC+"panels/f1/vr_words.rs"]=read(HERE/"vr_words.rs").encode()
    look="panels/f1/look.rs"
    menu="panels/f1/menu.rs"
    state="panels/f1/mod.rs"
    change(state,"mod menu;","mod menu;\nmod vr_words;")
    change(state,"fn display_choice(target: Target, text: &str) -> String {",
           """fn display_choice(target: Target, text: &str) -> String {
    if matches!(text,"screen"|"immersive"|"panel"|"world") {return vr_words::text(text).to_owned();}""")
    change(menu,'    let key = format!("setting.{}.label", def.key);',
           '''    if super::vr_words::KEYS.contains(&def.key){return super::vr_words::text(def.key)}
    let key = format!("setting.{}.label", def.key);''')
    change(menu,"    if let Some(text)=crate::panels::kn_latency_ui::about(def.key){return text;}",
           """    if super::vr_words::KEYS.contains(&def.key){return super::vr_words::about(def.key)}
    if let Some(text)=crate::panels::kn_latency_ui::about(def.key){return text;}""")
    change(look,"    KnStory(crate::story::Tool),","    KnStory(crate::story::Tool),\n    KnCenter,")
    change(look,"fn tabs(s: &State) -> Vec<Tab> {",
           """fn tabs(s: &State) -> Vec<Tab> {
    use super::vr_words::{KEYS,hides};""")
    change(look,'matches!(o.def.key,"reflex"|"antilag2"|"xell_status")',
           'KEYS.contains(&o.def.key)||matches!(o.def.key,"reflex"|"antilag2"|"xell_status")')
    change(look,"    // Don't tempt me: no Trainer tab.",
           """    if crate::kn_vr_requested(){
        let option=|k:&&str|find(k).map(Item::Opt);
        let mut visual:Vec<_>=KEYS[..2].iter().filter_map(option).collect();
        visual.push(Item::KnCenter);
        tabs.insert(after_controls,Tab{name:"kn.vr",sections:vec![
            Section{title:"kn.headset",items:visual},
            Section{title:"kn.motion",items:KEYS[2..].iter().filter_map(option).collect()},
        ]});
    }
    // Don't tempt me: no Trainer tab.""")
    change(look,'"look.tab.advanced", KN_STORY, TRAINER, ONLINE];','"kn.vr","look.tab.advanced", KN_STORY, TRAINER, ONLINE];')
    anchor="    // The search's results: every row whose name has all the words typed, once, in the"
    change(look,anchor,"""    // Filter after favourites and recents, before search. Hidden rows
    // cannot leak in through saved quick pins or the expert catalogue.
    for tab in &mut tabs{
        for section in &mut tab.sections{
            section.items.retain(|item|match *item{
                Item::Opt(o)=>!hides(s.opts[o].def.key),
                Item::Start(i)=>!hides(super::extra::STARTS[i].key),
                _=>true,
            });
        }
        tab.sections.retain(|sec|!sec.items.is_empty());
    }
    tabs.retain(|tab|!tab.sections.is_empty());
"""+anchor)
    change(look,"    if key==KN_STORY{return crate::story::Deck::page_name()}",
           """    if matches!(key,"kn.vr"|"kn.headset"|"kn.motion"){return super::vr_words::text(key)}
    if key==KN_STORY{return crate::story::Deck::page_name()}""")
    # A desktop cutout isn't a preview of the HMD and cuts a hole through
    # the headset panel. Keep the OpenXR help/status area opaque instead.
    change(look,"        preview: !s.menu.look.expert && !studio::active(s) && !super::tools::list_open()",
           """        preview: !crate::kn_vr_requested() && !s.menu.look.expert && !studio::active(s) && !super::tools::list_open()""")
    # Identify custom pages by their label, not a positional icon which
    # changes when the other backend pages are hidden.
    change("panels/f1/overlay/dmenu.rs","            match i {\n                0=>for (dx,dy)",
           """            match i {
                _ if name=="VR"=>{
                    box_at(0.,-5.,10.,1.6,false);
                    box_at(0.,0.,17.,9.,true);
                    for dx in [-4.,4.]{box_at(dx,0.,3.4,3.4,false);}
                },
                _ if name=="作弊" || name=="Cheats"=>{
                    for dx in [-4.5,4.5]{box_at(dx,-1.,5.,12.,true);}
                    box_at(0.,1.,4.,2.,false);
                    box_at(-4.5,6.,3.,2.,false);box_at(4.5,6.,3.,2.,false);
                },
                0=>for (dx,dy)""")
    change("panels/f1/base/ready.rs","| Item::KnStory(_) => true,","| Item::KnStory(_) | Item::KnCenter => true,")
    change(look,"        Item::KnStory(t)=>t.label().to_owned(),",
           """        Item::KnCenter=>super::vr_words::text("kn.centre").to_owned(),
        Item::KnStory(t)=>t.label().to_owned(),""")
    change(look,'        Item::Opt(o) if s.opts[o].def.key=="antilag2" => Some((2,usize::from(s.opts[o].wanted!=Some(0)))),',
           '''        Item::Opt(o) if (s.opts[o].def.key=="antilag2" || super::vr_words::KEYS.contains(&s.opts[o].def.key))
            && s.opts[o].env.is_none()=>Some((2,usize::from(s.opts[o].wanted!=Some(0)))) ,''')
    # Profiles and undo use 0=default, 1=first, 2=second. The binary
    # switch indexes shown in the option panel are not profile values.
    change(look,"        Item::KnStory(t) => kn_story_apply(s,t,to),",
           """        Item::KnCenter=>{},
        Item::KnStory(t) => kn_story_apply(s,t,to),""")
    change(look,'                None if s.opts[o].def.key=="antilag2" => {',
           '''                None if s.opts[o].def.key=="antilag2" || super::vr_words::KEYS.contains(&s.opts[o].def.key) => {''')
    change(look,"            Some(&Item::KnStory(tool)) => {",
           """            Some(&Item::KnCenter)=>{
                if act&CONFIRM!=0 {
                    if crate::render::vr::receives(){crate::render::vr::request_recenter();}
                    else{s.menu.note=Some(super::vr_words::status());}
                }
            }
            Some(&Item::KnStory(tool)) => {""")
    change(look,"                Item::KnStory(t)=>{",
           """                Item::KnCenter=>Line::Row {
                    label:super::vr_words::text("kn.centre").into(),value:"F11".into(),
                    values:Vec::new(),control:Control::Choice,dim:false,pending:false
                },
                Item::Opt(o) if super::vr_words::KEYS.contains(&s.opts[o].def.key)=>{
                    let opt=&s.opts[o];
                    let values:Vec<_>=(0..2).map(|i|opt.display_text(Some(i))).collect();
                    let on=opt.env.as_ref().map_or(opt.wanted!=Some(0),|p|p.1!=0.0);
                    let control=if matches!(opt.def.key,"vr_hands"|"vr_head_look"){Control::Switch(on)}else{Control::Choice};
                    Line::Row{label:menu::setting_label(opt.def).to_owned(),value:values[usize::from(on)].clone(),
                        values,control,dim:opt.env.is_some(),pending:false}
                }
                Item::KnStory(t)=>{""")
    change(look,"        Some(&Item::KnStory(t))=>{",
           """        Some(&Item::KnCenter)=>(
            super::vr_words::text("kn.centre").into(),super::vr_words::about("kn.centre").into(),
            vec![],vec![super::vr_words::status()]),
        Some(&Item::Opt(o)) if super::vr_words::KEYS.contains(&s.opts[o].def.key)=>{
            let opt=&s.opts[o];
            let on=opt.env.as_ref().map_or(opt.wanted!=Some(0),|p|p.1!=0.0);
            let values=(0..2).map(|i|(opt.display_text(Some(i)),usize::from(on)==i)).collect();
            (menu::setting_label(opt.def).to_owned(),menu::setting_about(opt.def).to_owned(),values,
                vec![super::vr_words::status(),super::vr_words::text("kn.policy").to_owned()])
        }
        Some(&Item::KnStory(t))=>{""")
    change(look,"        if let Item::KnStory(t)=item && t.action() {kinds[line]=dmenu::RowKind::Action;}",
           """        if item==Item::KnCenter || matches!(item,Item::KnStory(t) if t.action()){kinds[line]=dmenu::RowKind::Action;}""")
    if menu_test:
        add(look,read(HERE/"vr_menu_test.rs"))
