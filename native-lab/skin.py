"""Native UI revision 2: Kestrel art and geometry, one mini counter, localized display strings."""
from pathlib import Path

HERE = Path(__file__).resolve().parent


def adapt(result, lib, change, add, art):
    def part(file, start, end, value):
        contents = result[lib + file].decode()
        a = contents.index(start)
        b = contents.index(end, a + len(start))
        change(file, contents[a:b], value)

    def repeated(file, old, new, times=2):
        data = result[lib + file].decode()
        if data.count(old) != times:
            raise ValueError(f"Unexpected occurrence count in {file} for {old}")
        result[lib + file] = data.replace(old, new).encode()

    # The class name is still the one registered by the window's owner.
    window="system/window.rs"
    change(window, "const BARE: u32 = WS_POPUP;", '''const BARE: u32 = WS_POPUP;
pub(super) const KN_TITLE: &std::ffi::CStr = c"Kestrel-Next";''')
    change(window, "    name: *const u8,\n    _style:", "    _name: *const u8,\n    _style:")
    change(window, "CreateWindowExA(more, class, name, style,", "CreateWindowExA(more, class, KN_TITLE.as_ptr().cast(), style,")
    change(window, "the engine's class and name;", "the engine's class and Kestrel's static caption;")
    change(window, "        super::iconed(window);", """        super::iconed(window);
        tracing::info!("KN_NATIVE_WINDOW caption=Kestrel-Next brand=deck-v2");""")
    # The splash and engine can request other text after creation. Only the real game HWND
    # is affected. No process enumeration, no cross-window changes.
    change(window,"    match wish(message, wparam, lparam) {","""    if message == WM_SETTEXT {
        // SAFETY: the application's own ANSI window, static NUL-terminated caption.
        return Some(unsafe { DefWindowProcA(window, message, wparam, KN_TITLE.as_ptr() as isize) });
    }
    match wish(message, wparam, lparam) {""")
    icon = "system/icon.rs"
    # Use the same embedded artwork for both windows, before either is shown.
    # The waiting window can be created before the engine sets GAME.
    change("system/mod.rs", "    if let Some(game) = GAME.get() {\n        icon::dress(window, &game.folder);",
           """    if std::env::var_os("KN_NATIVE_LAB").is_some() {
        if let Err(why) = icon::kn_dress(window) {
            tracing::warn!("KN_NATIVE_WINDOW eagle failed: {why}");
        }
    } else if let Some(game) = GAME.get() {
        icon::dress(window, &game.folder);""")
    change(icon, "pub(crate) use imp::dress;", "pub(crate) use imp::{dress, kn_dress};")
    change(icon,"    /// A 32-bit colour DIB section and an empty mask, as one icon.",
           (HERE/"kn_icon.rs").read_text("utf8")+"\n    /// A 32-bit colour DIB section and an empty mask, as one icon.")
    for place in ("start.rs", "panels/waiting.rs"):
        change(place,'wide("Grand Theft Auto VI")','wide("Kestrel-Next")')
    add(window, (HERE/"kn_caption_test.rs").read_text("utf8"))
    # The two previous small UIs belonged to different hotkeys and could replace one
    # another when F9 was supposed to hide everything. Route F4 through the same state.
    panel="panels/mod.rs"
    hud="panels/overlay/mod.rs"
    look="panels/f1/look.rs"
    menu="panels/f1/overlay/dmenu.rs"
    stats="panels/overlay/stats.rs"
    draw="panels/overlay/draw.rs"
    font="panels/f1/overlay/dfont.rs"
    result[lib+"panels/kn_words.rs"]=(HERE/"kn_words.rs").read_bytes()
    for name in ("kn_runtime.rs", "kn_phrases.rs"):
        result[lib+"panels/"+name]=(HERE/name).read_bytes()
    add("render/mod.rs","""/// Cached identity of this renderer's chosen adapter, not the first one in Windows.
pub(crate) fn kn_using_radeon() -> bool { card::radeon().is_some() }""")
    for en,zh in (("Import F10 settings (.ini)","导入 F10 设置 (.ini)"),("Settings (*.ini)","设置文件 (*.ini)"),("All files","所有文件")):
        change("panels/f1/share.rs",'w!("'+en+'")',
               'if crate::panels::kn_words::chinese() { w!("'+zh+'") } else { w!("'+en+'") }')
    change("panels/f1/studio.rs",'    v.tabs = TITLES.iter().map(|t| t.to_string()).collect();',
           '    v.tabs = TITLES.iter().map(|t| crate::panels::kn_words::word(t).to_string()).collect();')
    # Preserve existing user-defined names. Only translate defaults when they are made for display.
    change("panels/f1/studio.rs",'                    .unwrap_or_else(|| format!("Profile {}", i + 1))',
           '                    .unwrap_or_else(|| if crate::panels::kn_words::chinese() {format!("方案 {}",i+1)}else{format!("Profile {}", i+1)})')
    change("panels/notice.rs","        let (notice, _) = self.now.as_ref()?;", """        let (original, _) = self.now.as_ref()?;
        let notice=Notice {
            head:crate::panels::kn_words::localized(&original.head),
            text:crate::panels::kn_words::localized(&original.text),
            stays:original.stays,
        };""")
    for token in ('"What limits the frames"', '"Not known yet"','what','helps'):
        ref='1.7' if 'limits' in token else '1.45'
        expr='&'+token if token=='what' else token
        change("panels/limits.rs",ref+'], '+token+', How::of(',
               ref+'], crate::panels::kn_words::localized('+expr+'), How::of(')
    result[lib+"panels/f1/overlay/kn-wordmark.rgba"]=art[144*120*4:]
    change(panel, "mod overlay;", "mod overlay;\npub(crate) mod kn_words;\npub(crate) mod kn_runtime;")
    change(panel, "    if figures > 0 || rows::limits() || rows::fps_line() || notice::waits() {",
           "    if figures > 0 || rows::limits() || notice::waits() {")
    change(panel,"    FIGURES.store((FIGURES.load(Relaxed) + 1) % 3, Relaxed);","    FIGURES.store(kn_panel(FIGURES.load(Relaxed), false), Relaxed);")
    change(panel,"                rows::turn_fps_line();","""                FIGURES.store(kn_panel(FIGURES.load(Relaxed),true),Relaxed);
                tell(Event::Changed);""")
    part(panel,"    /// The frame rate is, while there are no figures.", "    /// The size of the picture they were painted for.",
         "    /// Menu, performance (either compact or full), notice, limits, achievements.\n    painted: [Option<Arc<Pane>>; 5],\n")
    part(panel,"        let rate = figures == 0 && rows::fps_line();","        if awards_page::is_open()",
         """        let another_kind = figures != self.figures || limits != self.limits;
        let figures_due = (figures > 0 || limits) && (another || another_kind || self.next.is_none_or(|next| now >= next));
""")
    part(panel, "        if rate != self.rate.is_some() {","        if picture[0] == 0 {","")
    part(panel, "            if let Some(line) = &mut self.rate {","            let [place, other]", "")
    change(panel,"if figures == 0 && !limits && !rate {","if figures == 0 && !limits {")
    change(panel, "self.painted[1] = own.or_else(|| self.paint(&numbers.page(all), settings::panel_scale(), place));",
           "self.painted[1] = if all { own.or_else(|| self.paint(&numbers.page(true), settings::panel_scale(), place)) } else { own };")
    change(hud,"pub(super) mod line;","// The mini view is painted only by small::Said::kestrel.")
    change(look,'"+what_limits_fps", "+fps_line", "+panel_corner"','"+what_limits_fps", "+panel_corner"')
    change(look,'            ("look.section.panel_small", &["+panel_small_detail"]),\n',"")
    add(panel, """fn kn_panel(now:u8, mini:bool)->u8 {
    if mini { u8::from(now != 1) } else { (now+1)%3 }
}
#[cfg(test)]
#[test]
fn kn_lab_one_compact_view() {
    assert_eq!([0,1,2].map(|n|kn_panel(n,false)),[1,2,0]);
    assert_eq!([0,1,2].map(|n|kn_panel(n,true)),[1,0,1]);
}""")
    # Palette and brand geometry from Kestrel's stable overlay::deck, including
    # its wing-cut cyan/orange ribbon. Make both dashboards use this palette.
    palette=[
        ((7,15,24),(17,13,28),(10,18,30)),
        ((39,69,85),(58,43,82),(47,73,92)),
        ((24,45,58),(42,32,61),(34,56,75)),
        ((8,22,32),(24,18,40),(8,16,29)),
        ((255,157,81),(255,79,163),(255,117,42)),
        ((85,229,212),(92,235,255),(42,218,247)),
        ((235,246,252),(232,226,244),(241,245,249)),
        ((188,211,224),(198,190,218),(207,223,237)),
        ((135,164,181),(146,136,172),(151,177,199)),
        ((92,255,184),(92,255,184),(110,231,183)),
    ]
    for first,other,want in palette:
        change(font,str(first),str(want))
        change(draw,str(list(other)),str(list(want)))
    change(font,"(15, 32, 45)","(16, 31, 47)")
    change(font,"(13, 32, 45)","(17, 35, 54)")
    change(menu,"(16, 77, 82)","(14, 67, 88)")
    change(menu,"(21, 49, 66)","(16, 40, 59)")
    part(menu, "    c.shade((0.0, 0.0, p(w), p(4.0))", "    let (sx0, sx1, sy0, sy1)", """    kn_ribbon(&mut c,k,w,h,g.dock);
    let title_end = px(280.0);
""")
    change(menu, "    kn_emblem(&mut px, c.width,c.height,layout(scale).0);", """    kn_emblem(&mut px, c.width,c.height,layout(scale).0);
    kn_wordmark(&mut px,c.width,c.height,layout(scale).0);""")
    change(menu, "    let mut hits = Hits::default();","    let mut hits = Hits::default();")
    change(menu,'        let name = cut(&mut c, name, face, px(x1 - x0 - 8.0 - icon));',"""        if i == v.tab || v.hover_tab==Some(i) {
            let (a,b) = if i==v.tab {((14,67,88),(16,40,59))}else{((21,43,61),(16,32,50))};
            c.round_rect((p(x0+3.),p(tab_top-2.),p(x1-3.),p(tab_bottom+3.)),p(5.),a,b,1.,None);
        }
        let name = cut(&mut c, name, face, px(x1 - x0 - 8.0 - icon));""")
    change(menu,"let ink=if i==v.tab {theme::PINK}else{theme::LABEL};","let ink=if i==v.tab {theme::CYAN}else{theme::LABEL};")
    change(menu,"                theme::PINK, theme::PINK, 1.0, 1.0);\n            c.text_mid(centre,","                theme::CYAN, theme::CYAN, 1.0, 1.0);\n            c.text_mid(centre,")
    change(menu,"let fill = if active { theme::PINK } else { theme::MENU_BG };","let fill = if active { theme::CYAN } else { theme::MENU_BG };")
    change(menu, "let label_x = px(LIST_LEFT + 16.0);", """if picked {
            for i in 0..5 {
                let offset=4.0-i as f32;
                let x=p(LIST_LEFT+10.+i as f32);
                for dy in [offset,-offset] {
                    let y=p(top+ROW_H/2.+dy);
                    c.shade((x,y,x+p(2.0),y+p(1.8)),theme::CYAN,theme::CYAN,1.,1.);
                }
            }
        }
        let label_x = px(LIST_LEFT + 23.0);""")
    change(menu,"        let ink = if dim {\n            theme::MUTED\n        } else if picked {","        let ink = if dim && !picked {\n            theme::MUTED\n        } else if picked {")
    change(menu,'let colour = if dim { theme::MUTED } else if picked && toggle.is_none()','let colour = if dim { (255, 176, 95) } else if picked && toggle.is_none()')
    change(menu,'c.round_rect((x0 as f32, ty0 as f32, x1 as f32, ty1 as f32), p(3.0), mark_colour(*mark), mark_colour(*mark), 0.9, Some(hair));',
           'c.round_rect((x0 as f32, ty0 as f32, x1 as f32, ty1 as f32), p(4.0), mark_colour(*mark), mark_colour(*mark), 0.12, None);')
    change(menu,"            c.round_rect((p(x0),p(top),p(x1),p(top+BAR_H)),p(7.),ink,ink,1.,if primary{None}else{Some(hair)});",
           """            if !primary {c.round_rect((p(x0),p(top),p(x1),p(top+BAR_H)),p(5.),(17,35,54),(16,31,47),1.,None);}
            c.round_rect((p(x0),p(top),p(x1),p(top+BAR_H)),p(5.),ink,ink,1.,if primary{None}else{Some(hair)});""")
    change(menu,"let r=(c.width/100).min(c.height/2);","let r=(c.width/170).min(c.height/2);")
    change(menu,"    let note = if v.note.trim().is_empty() {\"NATIVE LAB   /   0.40.0-native.1     ·     Darner  2026.12.26.01\"} else {&v.note};",
           """    let note = if v.note.trim().is_empty() {
        if crate::panels::kn_words::chinese() {"原生渲染   /   0.40.0-native.1      ·      Darner + Hustler"}
        else {"NATIVE   /   0.40.0-native.1      ·      Darner + Hustler"}
    } else {&v.note};""")
    repeated(menu,"&note, foot, theme::AMBER, false);","&note, foot, if v.note.trim().is_empty(){theme::MUTED}else{theme::AMBER}, false);")
    # Translate display labels without changing any functional tokens or INI strings.
    # Four native mouse actions are absent from the upstream language catalogs.
    # Use a single label for drawing, hints, conflict messages and search.
    for index,count in (("i",3),("j",1)):
        repeated(look, 't(&format!("look.bind.{}", mouse::CONTROLS['+index+'].key)).to_owned()',
                 'kn_binding_label('+index+').to_owned()', count)
    add(look, '''fn kn_binding_label(index: usize) -> &'static str {
        let control = &mouse::CONTROLS[index];
        darner_core::i18n::lookup(&format!("look.bind.{}", control.key))
            .unwrap_or_else(||crate::panels::kn_words::word(control.label))
    }''')
    add(menu,(HERE/"kn_menu_brand.rs").read_text('utf8'))
    change(look,"    dmenu::MenuView {\n        tools_key:", "    dmenu::kn_strings(dmenu::MenuView {\n        tools_key:")
    change(look,"        text_box: v.text_box.clone(),\n    }","        text_box: v.text_box.clone(),\n    })")
    change(look,'    let hint=if v.pad && v.tab==0 && v.presets.is_some() {format!("{} Tools   {} Select   {} Back",keys[0],keys[3],keys[4])} else {hint};',
           '''    let hint=if v.pad && v.tab==0 && v.presets.is_some() {
        if v.chinese {format!("{} 工具   {} 选择   {} 返回",keys[0],keys[3],keys[4])}
        else {format!("{} Tools   {} Select   {} Back",keys[0],keys[3],keys[4])}
    } else {hint};''')
    change(look,'{"Upscaling quality".into()}', '{crate::panels::kn_words::word("Upscaling quality").into()}')
    change(look,'    if matches!(key, "DLSS 5" | "Neural rendering") { return key; }',
           '    if matches!(key, "DLSS 5" | "Neural rendering") { return crate::panels::kn_words::word(key); }')
    change("panels/f1/neural.rs","    ROWS[idx(k)].1.into()", "    crate::panels::kn_words::word(ROWS[idx(k)].1).into()")
    change("panels/f1/neural.rs","        help: ROWS[idx(key)].2.into(),","        help: crate::panels::kn_words::neural(key,ROWS[idx(key)].2),")
    for label in ("More actions","Close","Save changes"):
        change(menu,'"'+label+'".to_owned()', 'crate::panels::kn_words::word("'+label+'").to_owned()')
    repeated(menu,'format!("{}   {}", v.tools_key, v.tools_label)','format!("{}   {}", v.tools_key, crate::panels::kn_words::word(v.tools_label))')
    change(menu,'format!("High VRAM • {}",live.memory_line)','format!("{} • {}",crate::panels::kn_words::word("High VRAM"),live.memory_line)')
    change(menu,'[("Frame ms",theme::CYAN),("GPU %",theme::PINK),("VRAM %",theme::MINT)]',
           '[(crate::panels::kn_words::word("Frame ms"),theme::CYAN),("GPU %",theme::PINK),(crate::panels::kn_words::word("VRAM %"),theme::MINT)]')
    change(menu,'format!("Live scene    •    {hold}")','format!("{}    •    {}",crate::panels::kn_words::word("Live scene"),crate::panels::kn_words::word(hold))')
    # Localize labels at draw time so counters, filtering and exported values keep
    # their protocol names. A fitted CJK font avoids the monospaced glyph fallback.
    change(draw,'let name: Vec<u16> = wide("Consolas\\0");',
           'let name: Vec<u16> = wide(if crate::panels::kn_words::chinese() {"Microsoft YaHei UI\\0"} else {"Consolas\\0"});')
    change(draw,'let family = u32::from(FIXED_PITCH | FF_MODERN);',
           'let family = if crate::panels::kn_words::chinese(){0}else{u32::from(FIXED_PITCH | FF_MODERN)};')
    part(draw,'        let across: Vec<u32> = (0..w).map(', '    }\n\n    /// Runs ','''        let step = line.max(1);
        for y in 0..bar {
            let x = (w*3/4).saturating_sub(y);
            self.fill([1,y],[x,y+1],theme::CYAN);
            self.fill([x+step*2,y],[x+step*11,y+1],theme::PINK);
            self.fill([x+step*13,y],[w,y+1],[39,75,96]);
        }
''')
    change(stats,"top: of(3) + of(7),","top: of(32),")
    change(stats,"    let mut y = m.top;",'''    let brand_y=s(7,layout_scale(pct)) as i32;
    c.fill([line, s(3,layout_scale(pct))],[w-line,m.top.saturating_sub(line*3)],[13,40,58]);
    c.text([m.pad as i32,brand_y],"KESTREL-NEXT",Face(text_px(14,pct),true),theme::TEXT,0,false);
    c.text([(w-m.pad)as i32,brand_y],if crate::panels::kn_words::chinese(){"性能监测"}else{"TELEMETRY"},Face(text_px(12,pct),true),theme::CYAN,0,true);
    let mut y = m.top;''')
    change(stats,'            let label = c.fitted(label, plain, (right - left) * 2 / 3);',
           '''            let label = c.fitted(crate::panels::kn_words::word(label), plain, (right - left) * 2 / 3);
            let text=crate::panels::kn_words::localized(value);
            let value=&text;''')
    change(stats,"            let text = c.fitted(text, face, right - left);",
           "            let translated=crate::panels::kn_words::localized(text);\n            let text = c.fitted(&translated, face, right - left);")
    change(stats,"            let low = y + m.graph;","            let name=crate::panels::kn_words::word(name);\n            let low = y + m.graph;")
    change(hud,"self.build.to_uppercase().chars().take(28).collect()", 'self.build.split(" | ").next().unwrap_or(self.build).trim_start_matches("Kestrel-Next ").to_uppercase()')
    change("render/kn_preflight.rs","    let ok = ready(places);",
           """    let ok = ready(places);
    tracing::info!("KN_NATIVE_UI build=deck-v2 caption=Kestrel-Next mini=eagle title_started=false");
    tracing::info!("KN_NATIVE_I18N build=runtime-zh-v1 scope=renderer+tools+notices title_started=false");""")
    # Keep the branded header and buttons at uniform opacity across their gradient.
    change(menu,'            if ground(p[0], p[1], p[2]) {','            if ground(p[0], p[1], p[2]) || (p[0] <= 19 && p[1] <= 42 && p[2] <= 60) {')
    # The single-line emergency fallback keeps the last metric even if
    # there's no room for the full header. Keep the upstream 45px layout test.
    change(stats,'    let m = Measures::of(pct);','    let m = kn_measures(of,pct);')
    change(stats,'(Measures::of(pct), size[0], border(pct))','(kn_measures(of,pct), size[0], border(pct))')
    change(stats,'    let brand_y=s(7,layout_scale(pct)) as i32;','    if m.top > s(20,layout_scale(pct)) {\n    let brand_y=s(7,layout_scale(pct)) as i32;')
    change(stats,'    let mut y = m.top;', '    }\n    let mut y = m.top;')
    add(stats,"""fn kn_measures(stats:&Stats,pct:u32)->Measures{
        let mut m=Measures::of(pct);
        if stats.rows.len() <= 1 && stats.graphs.is_none() && stats.below.is_empty() {
            m.top=s(10,layout_scale(pct));
        }
        m
    }""")
    change(stats,"assert_eq!((part(texels[0]), part(texels[at[0] as usize - 1])), ([255, 79, 163], [92, 235, 255]));",
           """assert_eq!((part(texels[1]),part(texels[at[0] as usize - 1])),([42,218,247],[39,75,96]));
        assert_eq!(part(texels[(at[0]*3/4+5) as usize]),[255,117,42]);""")
    change(stats,"0xff11_0d1c","0xff0a_121e")
    change(stats,"0x8009_070e","0x8005_090f")
    change("panels/overlay/tests.rs","    let n = facts().numbers;","""    darner_core::i18n::initialize(None);
    let mut n = facts().numbers;
    n.shown=Some(118);""")
    change("panels/overlay/tests.rs","let little = Says::Little(Said::of(n.frame, n.slow.map(|s| s[0]), None, true));",
           "let little = Says::Little(Said::kestrel(n.frame,n.shown));")
    change("panels/overlay/tests.rs",'    for (name, says) in [("small", little), ("full", Says::All(facts().stats(&Look::default())))] {',
           '''    let mut sample=facts();
    sample.numbers=n;
    sample.build="Kestrel-Next 0.40.0-native.1";
    for (name, says) in [("small", little), ("full", Says::All(sample.stats(&Look::default())))] {''')
    # Modify individual keys, keeping the checked-in English and other catalogs.
    import json
    path="locales/zh-CN.json"
    data=json.loads(result[path])
    labels={
        "look.perf.small":"鹰标帧率","look.perf.medium":"详细信息","look.section.quick":"常用设置",
        "look.tab.stats":"性能","look.tab.frames":"帧率","look.tab.trainer":"单机辅助",
        "look.start.panel_shown.label":"性能显示（F9）",
        "look.start.panel_shown.about":"按 F9 在鹰标帧率、详细信息和关闭之间切换。精简时优先显示帧生成后的输出帧率。",
        "look.start.perf_overlay.about":"启动时的性能显示。按 F9 循环切换，F4 切换鹰标帧率，F3 切换详细信息。",
        "look.start.panel_opacity.about":"调整鹰标帧率背景的不透明度。",
        "look.start.panel_scale.about":"调整性能面板与文字大小。空间不足时优先保留关键指标。",
        "look.start.menu_graphs.about":"专家模式下显示帧时间、显卡负载和显存占用曲线。关闭后腾出空间显示说明与选项。",
        "look.start.stats_game.about":"显示当前主机配置（Series X 或 S）和 Kestrel-Next 版本。",
        "look.start.game_keyboard.about":"关闭后，按键不会传给游戏，适合仅用手柄游玩。F10 等菜单快捷键仍可使用。",
        "look.default.layer_name":"默认","look.start.panel_corner.label":"性能显示位置",
        "menu.effect.env":"本次对照测试已锁定此项，不会覆盖日用设置。",
    }
    d=next(v for v in data.values() if isinstance(v,dict) and 'look.section.quick' in v)
    if labels.keys()-d.keys():raise ValueError('translation key drift')
    d.update(labels)
    from kn_locale import localize
    localize(d)
    result[path]=(json.dumps(data,ensure_ascii=False,indent=4)+"\n").encode("utf8")
