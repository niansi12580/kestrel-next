// Opt-in, process-isolated only. Never use the player's config, window, cursor,
// keyboard or game. The renderer and the option setter are the actual F10 ones.
#[cfg(test)]
#[test]
#[ignore = "run alone: uses the menu's once-per-process settings and font state"]
fn kn_painted_drag_roundtrip() {
    use std::fs;
    let profile = std::env::temp_dir().join(format!("kn-menu-sandbox-{}", std::process::id()));
    fs::create_dir(&profile).unwrap();
    let path = profile.join("settings.ini");
    fs::write(
        &path,
        "[picture]\nresolution = 3840x2160\nframe_generation = off\nupscaler_mode = balanced\n",
    )
    .unwrap();
    fs::write(profile.join("menu_style.ini"), "language = zh-CN\n").unwrap();
    crate::settings::load(path.clone());
    super::load(path.clone());
    let mut state = super::state();
    let s = state.as_mut().unwrap();
    menu::open_now(s);
    assert_eq!(super::i18n::language(), "zh-CN");
    assert!(super::menu_open());
    let dynamic = [
        (
            "DLSS 5: not used, the picture stays as it is: the driver's part of DLSS is not there or was not asked for",
            "不支持 NVIDIA DLSS 5",
        ),
        (
            "DLSS 5: not used, the picture stays as it is: it needs NVIDIA's driver 592.02 or a newer one (0xbad00004)",
            "592.02",
        ),
        (
            "DLSS 5: not used, the picture stays as it is: NGX refuses it (0xbad00004)",
            "0xbad00004",
        ),
        (
            "DLSS 5: not used, the picture stays as it is: it does not take a picture of format 28",
            "格式（28）",
        ),
        (
            "DLSS 5: waits for a frame with depth and movements (they come with DLSS or FSR as the upscaler)",
            "运动矢量",
        ),
        (
            "DLSS 5: it works on the picture as shown, 2 passes of the 5 asked for (no more could be made)",
            "请求 5 次，实际执行 2 次",
        ),
        (
            "DLSS 5: it works on the picture as shown, 3 passes",
            "每帧处理 3 次",
        ),
        ("DLSS 5: it works on the picture as shown", "已生效"),
        (
            "Frame generation: 2x by FSR, the most it makes here",
            "FSR 2×（已达到当前上限）",
        ),
        (
            "Frame generation: 2x by DLSS. For more, turn on the MFG unlocker and restart",
            "重启",
        ),
        (
            "Frame generation: 4x asked for, 2x shown by Streamline",
            "请求 4×，实际输出 2×",
        ),
        ("Frame generation: 3x, by Streamline", "Streamline 3×"),
        (
            "Frame generation (Streamline) rests while another window is in front",
            "不在前台",
        ),
        (
            "No frame generation: FSR refuses pictures of this size (the log says how)",
            "画面尺寸",
        ),
        (
            "No frame generation: it needs DLSS or FSR as the upscaler: the game's own does not say what is needed of a frame",
            "需要 DLSS 或 FSR",
        ),
        (
            "No frame generation: DLSS: DLSS is not to be had here; FSR: AMD's library is not there",
            "FSR：AMD FSR 组件不可用",
        ),
        (
            "No frame generation: DLSS: DLSS is not to be had here. Streamline is not used in this start: Streamline's frame generation is for NVIDIA's cards",
            "仅支持 NVIDIA 显卡",
        ),
        (
            "Darner's own, because: Streamline's frame generation is for NVIDIA's cards. Auto takes Streamline on an RTX 40 or 50 if its files are complete and signed and frame generation and the upscaler are on at the start; else Darner's own.",
            "当前使用内置帧调度",
        ),
        (
            "\tNo Ray Reconstruction: DLSS is not the upscaler. The game's own filters come back in some seconds",
            "\t光线重建未生效：当前超分辨率模式不是 DLSS。游戏原有滤镜将在几秒后恢复",
        ),
        (
            "Ray Reconstruction: on, waits for the next picture",
            "等待下一帧",
        ),
        (
            "Raw reflections: on, but Ray Reconstruction does not make the pictures",
            "尚未生效",
        ),
        (
            "立即生效。\tThis screen shows 275 a second: at most 136 real frames, 272 with frame generation",
            "立即生效。\t屏幕刷新率 275 Hz，原生上限 136 FPS，插帧后 272 FPS",
        ),
        ("This screen shows 60 a second: at most 57 frames", "57 FPS"),
        (
            "On: the last picture was turned by 1.20°, for 8.4 ms.",
            "1.20°，补偿 8.4 毫秒",
        ),
        (
            "GPU unknown\nRemove the cap and disable generated frames. Reflex requires compatible hardware.",
            "未识别显卡\n解除帧率上限",
        ),
        (
            "The graphics card, busy 92%: Reflex holds each frame back 8 ms for it",
            "92%，Reflex 每帧等待 8 毫秒",
        ),
        (
            "The card's memory is nearly full (9.4 of 10.0 GB)",
            "9.4 / 10.0 GB",
        ),
        ("Settings saved", "设置已保存"),
        ("Quick Settings favorites updated", "已更新常用设置"),
        ("First person", "第一人称"),
    ];
    for (msg, required) in dynamic {
        let translated = crate::panels::kn_words::localized_for(msg, true);
        assert!(translated.contains(required), "{msg} -> {translated}");
    }
    let without = crate::panels::kn_words::localized_for(dynamic[0].0, false);
    assert!(without.contains("DLSS 驱动组件") && !without.contains("AMD"));
    for text in [
        r"E:\Game MS\Save\settings.ini",
        "Vendor 0x00deadde",
        "My Personal Profile",
    ] {
        assert_eq!(crate::panels::kn_words::localized_for(text, true), text);
    }
    let folder = std::env::var_os("KN_LAB_PREVIEW_DIR").map(std::path::PathBuf::from);
    let mut details = std::collections::BTreeSet::new();
    for expert in [false, true] {
        s.menu.look.expert = expert;
        let pages = tabs(s);
        s.menu.look.row.resize(pages.len(), 0);
        for (n, t) in pages.iter().enumerate() {
            s.menu.look.tab = n;
            let items = rows(t);
            for r in 0..items.len() {
                s.menu.look.row[n] = r;
                let v = darner_view(&view(s));
                if r == 0 {
                    for row in &v.rows {
                        if let dmenu::MenuRow::Setting {
                            label, value, tags, ..
                        } = row
                        {
                            details.insert(format!("label: {label}"));
                            details.insert(format!("value: {value}"));
                            for (v, _) in tags {
                                details.insert(format!("tag: {v}"));
                            }
                        } else if let dmenu::MenuRow::Heading(h) = row {
                            details.insert(format!("group: {h}"));
                        }
                    }
                    for tab in &v.tabs {
                        details.insert(format!("tab: {tab}"));
                    }
                }
                details.insert(format!("title: {}", v.about_title));
                details.insert(format!("about: {}", v.about));
                for note in &v.notes {
                    details.insert(format!("info: {note}"));
                }
                if !expert && n == 0 && r == 1 {
                    let words = format!("{:?}", v.rows);
                    for wrong in [
                        "High cost",
                        "Medium cost",
                        "Upscaling quality",
                        "Enable DLSS 5",
                        "unlimited",
                        "balanced",
                    ] {
                        assert!(!words.contains(wrong), "{wrong} still visible");
                    }
                    assert!(!v.notes.iter().any(|v| v.contains("DARNER_")));
                    if let Some(dir) = &folder {
                        let (w, h, p) = paint(&view(s), 2560, 1440).unwrap();
                        fs::write(
                            dir.join(format!("f10-quick-{w}x{h}.rgba")),
                            p.as_flattened(),
                        )
                        .unwrap();
                    }
                }
                if !expert && t.name == "DLSS 5" && r == 0 {
                    let mut menu = v;
                    const NOTICE: &str = "DLSS 5: not used, the picture stays as it is: the driver's part of DLSS is not there or was not asked for";
                    // Inject the exact user-reported status into the display model,
                    // not into the renderer or any settings block.
                    menu.notes = vec![NOTICE.into()];
                    let mut found = false;
                    for row in &mut menu.rows {
                        if let dmenu::MenuRow::Setting {
                            label,
                            toggle,
                            value,
                            tags,
                            ..
                        } = row
                            && label == "启用 DLSS 5"
                        {
                            *toggle = Some(true);
                            *value = "开启".into();
                            tags.push(("已更改".into(), dmenu::Mark::Info));
                            found = true;
                        }
                    }
                    assert!(found);
                    for (val, current) in &mut menu.values {
                        *current = val == "开启";
                    }
                    let ui = dmenu::kn_view_for(menu, true);
                    assert!(ui.notes[0].contains("AMD 显卡") && ui.notes[0].contains("未生效"));
                    assert!(ui.rows.iter().any(|r|matches!(r,dmenu::MenuRow::Setting{toggle:Some(true), tags,..} if tags.iter().any(|(a,_)|a=="未生效"))));
                    if let Some(dir) = &folder {
                        for (w, h) in [(1280, 720), (3840, 2160)] {
                            let (a, b, p) = dmenu::paint(&ui, w, h).unwrap();
                            fs::write(
                                dir.join(format!("dlss5-{h}-{a}x{b}.rgba")),
                                p.as_flattened(),
                            )
                            .unwrap();
                        }
                    }
                    details.insert(format!("status: {}", ui.notes[0]));
                }
            }
            s.menu.look.row[n] = 0;
        }
    }
    assert!(
        details
            .iter()
            .any(|s| s.starts_with("status: DLSS 5 未生效"))
    );
    s.menu.look.expert = false;
    s.menu.look.tab = 0;
    for n in 0..5 {
        studio::kn_tools_preview(s, n);
        let ui = darner_view(&view(s));
        assert_eq!(
            ui.tabs,
            ["快捷工具", "设置建议", "配置方案", "更改记录", "关于"]
        );
        for row in &ui.rows {
            if let dmenu::MenuRow::Setting { label, value, .. } = row {
                details.insert(format!("tool: {label} | {value}"));
            }
        }
        details.insert(format!("tool_help: {}", ui.about));
        if let Some(dir) = &folder
            && n < 3
        {
            let (w, h, p) = dmenu::paint(&ui, 1920, 1080).unwrap();
            fs::write(
                dir.join(format!("tools-{n}-{w}x{h}.rgba")),
                p.as_flattened(),
            )
            .unwrap();
        }
    }
    studio::kn_tools_preview(s, 5);
    for line in &details {
        assert!(!line.contains("look.bind."), "untranslated key: {line}");
    }
    let binding = |key: &str| {
        let index = mouse::CONTROLS.iter().position(|c| c.key == key).unwrap();
        kn_binding_label(index)
    };
    assert_eq!(binding("dive"), "飞扑");
    assert_eq!(binding("vehicle_aim"), "车内瞄准");
    if let Some(dir) = &folder {
        let body = details.into_iter().collect::<Vec<_>>().join("\n");
        fs::write(dir.join("f10-menu-strings.txt"), body).unwrap();
    }
    s.menu.look.tab = 0;
    super::i18n::set_language(Some("en"));
    for (msg, _) in dynamic {
        assert_eq!(crate::panels::kn_words::localized_for(msg, true), msg);
    }
    println!(
        "KN_I18N_TEST localized={} english_unchanged={} adapter_guard=true",
        dynamic.len(),
        dynamic.len()
    );
    assert_eq!(binding("dive"), "Dive");
    assert_eq!(binding("vehicle_aim"), "Aim from a vehicle");
    assert_eq!(
        crate::panels::kn_words::word("Save changes"),
        "Save changes"
    );
    assert!(!view(s).chinese);
    super::i18n::set_language(Some("zh-CN"));
    let option = |key| s.opts.iter().position(|o| o.def.key == key).unwrap();
    let i = option("crowd_density");
    let scale = option("upscaler_mode");
    let fg = option("frame_generation");
    if std::env::var("DARNER_FRAME_GENERATION").as_deref() == Ok("2x") {
        assert_eq!(s.opts[fg].env.as_ref().unwrap().0, "2x");
        assert!(!kn_can_slide(&s.opts[fg]));
        assert_eq!(s.opts[scale].env.as_ref().unwrap().0, "balanced");
        assert!(!kn_can_slide(&s.opts[scale]));
    }
    s.menu.look.expert = true;
    let all = tabs(s);
    let (tab, row) = all
        .iter()
        .enumerate()
        .find_map(|(tab, page)| {
            rows(page)
                .iter()
                .position(|item| matches!(*item,Item::Opt(o) if o==i))
                .map(|row| (tab, row))
        })
        .expect("crowd row");
    s.menu.look.tab = tab;
    s.menu.look.row.resize(all.len(), 0);
    s.menu.look.row[tab] = row;
    let view_at = |s: &State, w: u32, h: u32| {
        let v = view(s);
        assert!(v.chinese);
        assert!(
            v.kinds
                .iter()
                .any(|k| matches!(*k,dmenu::RowKind::KnLevel{option,..} if option==i))
        );
        assert!(
            !v.kinds
                .iter()
                .any(|k| matches!(*k,dmenu::RowKind::KnLevel{option,..} if option==fg))
        );
        let (width, height, pixels) = paint(&v, w, h).expect("a rendered settings page");
        let hit = (0..h)
            .step_by(6)
            .find_map(|y| {
                (0..w)
                    .step_by(32)
                    .find_map(|x| dmenu::kn_at((x, y)).filter(|t| t.option == i))
            })
            .expect("a hit inside the rendered slider");
        assert!(kn_valid(s, hit));
        if let Some(dir) = std::env::var_os("KN_LAB_PREVIEW_DIR") {
            let path =
                std::path::PathBuf::from(dir).join(format!("f10-zh-{h}-{width}x{height}.rgba"));
            fs::write(path, pixels.as_flattened()).unwrap();
        }
        hit
    };
    let before = fs::read(&path).unwrap();
    let small = view_at(s, 1280, 720);
    assert!(kn_hold(s, small, small.right, true));
    assert!(s.menu.look.kn_slide.is_some());
    let large = view_at(s, 3840, 2160);
    // A resized output invalidates a stale drag rather than choosing a new value.
    assert!(!dmenu::kn_same(small));
    assert!(kn_hold(s, small, small.right, false));
    assert_eq!(s.menu.look.kn_slide, None);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(kn_hold(s, large, large.left, true));
    let middle = (large.left + large.right) / 2;
    assert!(kn_hold(s, large, middle, true));
    assert_eq!(fs::read(&path).unwrap(), before);
    let track = s.menu.look.kn_slide.unwrap();
    let wanted = track.index;
    let preview = view_at(s, 3840, 2160);
    assert_eq!(
        (preview.tab, preview.row, preview.option),
        (track.tab, track.row, i)
    );
    assert!(kn_hold(s, track, middle, false));
    assert_eq!(s.menu.look.kn_slide, None);
    assert_eq!(s.opts[i].wanted, menu::pick(wanted));
    let expect = format!("crowd_density = {}", s.opts[i].def.choices[wanted - 1].text);
    assert!(
        fs::read_to_string(&path).unwrap().contains(&expect),
        "{expect}"
    );
    assert!(kn_hold(s, preview, preview.right, true));
    menu::close(s);
    assert_eq!(s.menu.look.kn_slide, None);
    assert!(fs::read_to_string(&path).unwrap().contains(&expect));
    println!(
        "Chinese F10: 720p and 2160p, preview only, reject stale geometry, release commits once, close cancels"
    );
}
