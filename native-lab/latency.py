"""Kestrel Native Lab: use the renderer's device, tick and two actual Present routes.
No other process, engine offsets, SDK DLL changes, or global driver options.
"""
from pathlib import Path

HERE = Path(__file__).resolve().parent


def adapt(result, lib, change, add):
    for folder, key in [
        ("render", "kn_amd.rs"), ("render", "kn_latency.rs"),
        ("panels", "kn_latency_ui.rs"),
    ]:
        result[lib + folder + "/" + key] = (HERE / key).read_bytes()

    change("render/mod.rs", "pub(crate) mod kn_preflight;",
           "pub(crate) mod kn_preflight;\npub(crate) mod kn_latency;")
    change("render/mod.rs", '    card::make().map_err(|e| format!("PC renderer: {e}"))',
           '''    card::make().map_err(|e| format!("PC renderer: {e}"))?;
    kn_latency::attach();
    Ok(())''')
    change("render/kn_preflight.rs", '    let ok = ready(places);',
           '    let ok = ready(places);\n    super::kn_latency::preflight();')
    change("start.rs", '            render::compile_everything(&places, threads)?;\n        }\n        return Ok(None);',
           '''            render::compile_everything(&places, threads)?;
        }
        render::kn_latency::shutdown();
        return Ok(None);''')
    change("system/ending.rs", '    if let Some(stop) = STOPS.get() {',
           '    crate::render::kn_latency::shutdown();\n    if let Some(stop) = STOPS.get() {')
    # Use the existing tick boundary. No wait in the render or present thread.
    change("render/reflex.rs", "fn tick_begins() {",
           "fn tick_begins() {\n    super::kn_latency::before_input();")
    add("render/reflex.rs", """pub(crate) fn kn_xell()->bool { RESTS.load(Acquire) }""")
    change("render/reflex.rs", "pub(super) fn a_tick(drawn: bool) {",
           "pub(crate) fn a_tick(drawn: bool) {")
    change("render/reflex.rs", "    let wanted = if RESTS.load(Relaxed) { OFF } else { waited(",
           """    let other = matches!(super::kn_latency::vendor(), super::kn_latency::AMD | super::kn_latency::INTEL);
    let wanted = if other || RESTS.load(Relaxed) { OFF } else { waited(""")
    # Setting a swap-chain private pointer does not work here: this frontend
    # uses the FSR NO_SWAP_CHAIN API and owns the presentation thread itself.
    g = "render/screen_generated.rs"
    p = "render/screen.rs"
    change(g, '        self.air.fly(n, &self.queue)?;\n        let g = &mut self.generated;',
           '''        self.air.fly(n, &self.queue)?;
        super::super::kn_latency::submitted();
        let g = &mut self.generated;''')
    change(g, '?.present(true)?;', '?.present(true, Some(one != One::Real))?;')
    change(p, '        let (air, queue) = match &mut self.front {',
           '''        let kn_fg = self.front.is_some() && !intels && !through;
        let (air, queue) = match &mut self.front {''')
    change(p, '        air.fly(n, queue)?;\n        self.sheets.iter_mut()',
           '''        air.fly(n, queue)?;
        // The FSR path may show a plain picture during a menu, reset or
        // capture. Its real Present still needs a valid end/type pair.
        if kn_fg { super::kn_latency::submitted(); }
        self.sheets.iter_mut()''')
    change(p, 'let done = chain.present(if through { streamline::on() } else { intels || self.generated.on() });',
           'let done = chain.present(if through { streamline::on() } else { intels || self.generated.on() }, kn_fg.then_some(false));')
    change(p, '    fn present(&self, paced: bool) -> Result<(), String> {',
           '    fn present(&self, paced: bool, kn_kind: Option<bool>) -> Result<(), String> {')
    change(p, '        let answer = unsafe { self.swap.Present(interval, how) };',
           '''        if let Some(generated)=kn_kind { super::kn_latency::presenting(generated); }
        let answer = unsafe { self.swap.Present(interval, how) };''')

    # Use a real option in the native settings registry. It never aliases
    # the NVIDIA key (which the A/B launcher locks to off).
    gs = "native/crates/darner-game/src/settings.rs"
    data = result[gs].decode()
    def setting(old, new):
        nonlocal data
        if data.count(old) != 1:
            raise RuntimeError("Native settings anchor changed: " + old[:55])
        data = data.replace(old, new)
    setting("    Reflex,", """    Reflex,
    /// Pacing before input through the AMD D3D12 extension.
    AntiLag2,""")
    setting('            Target::Reflex => Some("on"),', '            Target::Reflex | Target::AntiLag2 => Some("on"),')
    setting("            | Target::Reflex\n","            | Target::Reflex\n            | Target::AntiLag2\n")
    anchor = '    Setting {\n        key: "reflex",'
    setting(anchor, '''    Setting {
        key: "antilag2",
        page: Page::Picture,
        label: "AMD Anti-Lag 2",
        about: "Aligns CPU and GPU work before the game reads input on supported Radeon cards.",
        target: Target::AntiLag2,
        choices: &[c("off",0.0), c("on",1.0)],
        when: When::Now,
        env: None,
    },
''' + anchor)
    result[gs] = data.encode()
    change("settings/mod.rs", "        Target::Reflex => crate::render::reflex::set(value),",
           """        Target::Reflex => crate::render::reflex::set(value),
        Target::AntiLag2 => crate::render::kn_latency::request(value != Some(0.0)),""")
    change("settings/mod.rs", "matches!(o.def.target, Target::NvapiCvv)).for_each(tell);",
           "matches!(o.def.target, Target::NvapiCvv | Target::AntiLag2)).for_each(tell);")
    menu(change)
    add("render/screen_tests.rs", (HERE / "kn_latency_test.rs").read_text("utf8"))
    add("panels/overlay/tests.rs", (HERE / "kn_latency_panel_test.rs").read_text("utf8"))


def menu(change):
    change("panels/mod.rs","pub(crate) mod kn_words;","pub(crate) mod kn_words;\npub(crate) mod kn_latency_ui;")
    # XeLL is owned by the existing XeSS presentation proxy. Status only:
    # never write a fictional XeLL option or change Reflex on Intel.
    anchor = '    Setting {\n        key: "reflex",'
    change("panels/f1/base/settings.rs", anchor, '''    Setting {
        key: "xell_status", page: Page::Picture,
        label: "Intel Xe Low Latency (XeLL)",
        about: "Managed by XeSS frame generation.",
        target: Target::Other("auto"),
        choices: &[c("auto",0.0)], when: When::Now, env: None,
    },
''' + anchor)
    look = "panels/f1/look.rs"
    change(look,'    let mut placed = vec![false; s.opts.len()];',
           '''    // Hide inactive providers even in Expert, search and the Other group.
    let mut placed:Vec<bool> = s.opts.iter().map(|o|matches!(o.def.key,"reflex"|"antilag2"|"xell_status")).collect();''')
    change(look,'                            let o = find(k).filter(|&o| matches!(s.opts[o].def.page, Page::Picture | Page::Untested))?;',
           '''                            let k=if k=="reflex" {crate::render::kn_latency::menu_key()?} else {k};
                            let o = find(k).filter(|&o| matches!(s.opts[o].def.page, Page::Picture | Page::Untested))?;''')
    # Keep both rows adjacent in Expert. The extra row is informational,
    # never a second graphics API: no toggling, reset or save on Radeon.
    after='    let after_picture = tabs.iter().position(|t| t.name == "look.tab.picture").map_or(1, |i| i+1);'
    change(look,after,'''    if s.menu.look.expert && crate::render::kn_latency::vendor()==crate::render::kn_latency::AMD
        && let (Some(amd),Some(nv))=(find("antilag2"),find("reflex")) {
        for section in tabs.iter_mut().flat_map(|tab|&mut tab.sections) {
            if let Some(n)=section.items.iter().position(|i|*i==Item::Opt(amd)) {
                section.items.insert(n+1,Item::Opt(nv));
            }
        }
    }
''' + after)
    change("panels/f1/mod.rs","    if opt.wanted == to || !opt.ready {",
           "    if opt.wanted == to || !opt.ready || !crate::panels::kn_latency_ui::editable(opt.def.key) {")
    change(look,'"resolution" | "frame_rate" | "frame_generation" | "frame_generator" | "reflex"',
           '"resolution" | "frame_rate" | "frame_generation" | "frame_generator" | "reflex" | "antilag2" | "xell_status"')
    change(look,'        let pinned:Vec<_>=studio::pins(s).iter().copied().filter(|i|!cards.contains(i)).collect();',
           '''        let compatible=|i:&Item|!matches!(*i,Item::Opt(n) if !crate::panels::kn_latency_ui::editable(s.opts[n].def.key));
        let pinned:Vec<_>=studio::pins(s).iter().copied().filter(|i|compatible(i)&&!cards.contains(i)).collect();''')
    change(look,'filter(|i| !cards.contains(i) && !pinned.contains(i)).collect();',
           'filter(|i| compatible(i) && !cards.contains(i) && !pinned.contains(i)).collect();')
    change("panels/f1/base/ready.rs","        Item::Opt(o) if !s.opts[o].ready =>",
           '''        Item::Opt(o) if crate::panels::kn_latency_ui::locked(s.opts[o].def.key).is_some() =>
            return crate::panels::kn_latency_ui::locked(s.opts[o].def.key),
        Item::Opt(o) if !s.opts[o].ready =>''')
    # The right pane already explains a read-only latency row in the current
    # language. Never cache a second, stale copy of that note in the footer.
    change(look,'''                s.menu.note = Some(why.to_owned());
                return;
            }
            note_recent(item);''',
           '''                s.menu.note = if matches!(item,Item::Opt(o) if crate::panels::kn_latency_ui::locked(s.opts[o].def.key).is_some()){
                    None
                }else{Some(why.to_owned())};
                return;
            }
            note_recent(item);''')
    # Default is On; the switch always has two positions, Reset clears the
    # explicit choice, and menu::change writes only the independent AMD key.
    change(look,"        Item::Opt(o) if s.opts[o].env.is_none() => Some((s.opts[o].def.choices.len() + 1, menu::index(s.opts[o].wanted))),",
           '''        Item::Opt(o) if s.opts[o].def.key=="antilag2" => Some((2,usize::from(s.opts[o].wanted!=Some(0)))),
        Item::Opt(o) if s.opts[o].env.is_none() => Some((s.opts[o].def.choices.len() + 1, menu::index(s.opts[o].wanted))),''')
    # The drop-down is never used for this two-position switch. Leave
    # set_to's 0=default / 1=off / 2=on representation intact for profiles.
    change(look,'                None if act & RESET != 0 => menu::change(s, o, None),',
           '''                None if act & RESET != 0 => menu::change(s, o, None),
                None if s.opts[o].def.key=="antilag2" => {
                    let next=usize::from(s.opts[o].wanted==Some(0));
                    menu::change(s,o,Some(next));
                }''')
    anchor = '                Item::Opt(o) => {\n                    let opt = &s.opts[o];\n                    let label = if !s.menu.look.expert'
    change(look,anchor,'''                Item::Opt(o) if s.opts[o].def.key=="antilag2" || crate::panels::kn_latency_ui::locked(s.opts[o].def.key).is_some() => {
                    let opt=&s.opts[o];
                    let label=menu::setting_label(opt.def).to_owned();
                    if not_ready(s,*item).is_some() {
                        Line::Row {label, value:crate::panels::kn_latency_ui::read_only_value(opt.def.key).into(),
                            values:Vec::new(),control:Control::Choice, dim:true,pending:false}
                    } else {
                        let on=opt.wanted!=Some(0);
                        let values=vec![opt.display_text(Some(0)),opt.display_text(Some(1))];
                        let value=values[usize::from(on)].clone();
                        Line::Row { label,value,values,control:Control::Switch(on),dim:false,pending:false }
                    }
                }
''' + anchor)
    anchor = "        Some(&Item::Opt(o)) => {\n            let opt = &s.opts[o];\n            // The default named"
    change(look,anchor,'''        Some(&Item::Opt(o)) if s.opts[o].def.key=="antilag2" || crate::panels::kn_latency_ui::locked(s.opts[o].def.key).is_some() => {
            let opt=&s.opts[o];
            let mut options=Vec::new();
            let mut notes=Vec::new();
            if not_ready(s,Item::Opt(o)).is_none() {
                let on=opt.wanted!=Some(0);
                options.push((opt.display_text(Some(0)),!on));
                options.push((opt.display_text(Some(1)),on));
                notes.push(crate::panels::kn_latency_ui::state().to_owned());
            }
            (menu::setting_label(opt.def).to_owned(),menu::setting_about(opt.def).to_owned(),options,notes)
        }
''' + anchor)
    change("panels/f1/menu.rs", '    let of = |end: &str| crate::panels::f1::base::core::i18n::lookup(&format!("setting.{}.about{end}", def.key));',
           '''    if let Some(text)=crate::panels::kn_latency_ui::about(def.key){return text;}
    let of = |end: &str| crate::panels::f1::base::core::i18n::lookup(&format!("setting.{}.about{end}", def.key));''')
    # Use muted text instead of arrows that would suggest a disabled driver
    # setting can still be changed. Do not restyle other, editable settings.
    paint="panels/f1/overlay/dmenu.rs"
    change(paint,'    KnLevel { option:usize, index:usize, count:usize },',
           '    KnStatus,\n    KnLevel { option:usize, index:usize, count:usize },')
    change(look,'    let mut kinds = vec![dmenu::RowKind::Plain; lines.len()];',
           '''    let mut kinds = vec![dmenu::RowKind::Plain; lines.len()];
    for &(line,item) in &line_items {
        if let Item::Opt(o)=item && crate::panels::kn_latency_ui::locked(s.opts[o].def.key).is_some(){
            kinds[line]=dmenu::RowKind::KnStatus;
        }
    }''')
    change(paint,'            None if !dim && matches!(kind,RowKind::KnLevel { .. }) => {',
           '''            None if kind == RowKind::KnStatus => {
                px(right)-c.text_mid(px(right),mid,value,font(15.0,true),theme::MUTED,true)
            }
            None if !dim && matches!(kind,RowKind::KnLevel { .. }) => {''')
    ov="panels/overlay/mod.rs"
    change(ov,'            rows.push(metric("REFLEX", ["OFF", "ON", "ON + BOOST"][usize::from(self.made.reflex.min(2))].into(), on(self.made.reflex > 0)));',
           '''            if let Some((who,mode,active))=crate::panels::kn_latency_ui::metric(self.made.reflex){
                rows.push(metric(who,mode.into(),on(active)));
            }''')
    # The low-latency advisor must follow the same key as the front page.
    studio="panels/f1/studio.rs"
    change(studio,'if matches!(o.def.page, Page::Picture | Page::Untested) && o.env.is_none() {',
           'if matches!(o.def.page, Page::Picture | Page::Untested) && o.env.is_none() && crate::panels::kn_latency_ui::editable(o.def.key) {')
    change("panels/f1/share.rs", "    for o in &s.opts {", """    for o in &s.opts {
        if !crate::panels::kn_latency_ui::editable(o.def.key) {continue;}""")
    change("panels/f1/share.rs", "        let key = SETTINGS[i].key;", """        let key = SETTINGS[i].key;
        if !crate::panels::kn_latency_ui::editable(key) {
            let why=if crate::panels::kn_words::chinese() {"不适用于当前显卡"}else{"Not supported by the current adapter"};
            plan.skipped.push((format!("{SETTINGS_SECTION}.{key}"), why.to_owned()));
            continue;
        }""")
    change(studio,'            ("reflex", "on"),\n        ],\n    };\n    if (goal < 4',
           '''        ],
    };
    if goal==5 {pairs.extend(crate::panels::kn_latency_ui::quick_pair());}
    if (goal < 4''')
    change(studio,'pairs.push(("reflex", "on"));','pairs.extend(crate::panels::kn_latency_ui::quick_pair());')
    change(studio,'        5 => vec![("frame_generation", "off"), ("frame_rate", "unlimited"), ("reflex", "on")],',
           '''        5 => vec![("frame_generation", "off"), ("frame_rate", "unlimited")].into_iter()
            .chain(crate::panels::kn_latency_ui::quick_pair()).collect(),''')
    change(studio,'"Remove the cap and disable generated frames. Reflex requires compatible hardware."',
           'crate::panels::kn_latency_ui::goal()')
