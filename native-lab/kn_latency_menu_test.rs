// Standalone test process; all writes confined to a fresh synthetic profile.
#[cfg(test)]
#[test]
#[ignore = "uses the installed AMD D3D12 driver, with no game entry point"]
fn kn_amd_menu_roundtrip() {
    use crate::render::{kn_latency as al, reflex};
    use std::fs;
    let root = std::env::temp_dir().join(format!("kn-menu-antilag-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let file = root.join("settings.ini");
    let original = "[picture]\nresolution = 3840x2160\nupscaler_mode = balanced\nframe_generation = off\nreflex = off\nmotion_blur = off\n";
    fs::write(&file, original).unwrap();
    fs::write(
        root.join("menu_style.ini"),
        "language = zh-CN\nquick_pins = reflex\n",
    )
    .unwrap();
    crate::settings::load(file.clone());
    super::load(file.clone());
    crate::render::card().unwrap();
    assert!(al::available() && al::requested() && !al::active());
    let mut guard = super::state();
    let s = guard.as_mut().unwrap();
    menu::open_now(s);
    let locate = |s: &mut State, want: &str| {
        s.menu.look.search = None;
        s.menu.look.tab = 0;
        s.menu.look.top = None;
        s.menu.look.bar = None;
        s.menu.note = None;
        let idx = s.opts.iter().position(|o| o.def.key == want).unwrap();
        for expert in [true, false] {
            s.menu.look.expert = expert;
            let pages = tabs(s);
            for page in &pages {
                for item in rows(page) {
                    if let Item::Opt(o) = item {
                        let key = s.opts[o].def.key;
                        if expert && want == al::AMD_KEY && key == "reflex" {
                            assert!(not_ready(s, item).is_some());
                            continue;
                        }
                        if ["reflex", "antilag2", "xell_status"].contains(&key) {
                            assert_eq!(key, want, "wrong provider on {}", page.name);
                        }
                    }
                }
            }
            let quick = pages.iter().position(|p| p.name == QUICK).unwrap();
            let options = rows(&pages[quick]);
            let selected = options
                .iter()
                .position(|i| *i == Item::Opt(idx))
                .expect("latency row is visible");
            assert_eq!(options.iter().filter(|i| **i == Item::Opt(idx)).count(), 1);
            if want == al::AMD_KEY {
                let refs: Vec<_> = options
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| {
                        matches!(item,Item::Opt(o) if s.opts[*o].def.key=="reflex").then_some(i)
                    })
                    .collect();
                assert_eq!(refs, if expert { vec![selected + 1] } else { vec![] });
            }
            assert!(
                pages
                    .iter()
                    .any(|page| page.name != QUICK && rows(page).contains(&Item::Opt(idx)))
            );
            s.menu.look.row.resize(pages.len(), 0);
            s.menu.look.row[quick] = selected;
            s.menu.look.tab = quick;
        }
        idx
    };
    let opt = locate(s, al::AMD_KEY);
    assert!(s.opts[opt].ready && s.opts[opt].env.is_none());
    assert_eq!(s.opts[opt].wanted, None);
    assert_eq!(values_of(s, &Item::Opt(opt)), Some((2, 1)));
    assert!(!kn_can_slide(&s.opts[opt]));
    let capture = |s: &State, name: &str, sz: [u32; 2]| {
        let v = view(s);
        let (w, h, p) = paint(&v, sz[0], sz[1]).expect("paint native F10");
        if let Some(folder) = std::env::var_os("KN_LAB_PREVIEW_DIR") {
            let out = std::path::PathBuf::from(folder);
            fs::write(
                out.join(format!("low-{name}-{w}x{h}.rgba")),
                p.as_flattened(),
            )
            .unwrap();
        }
        darner_view(&v)
    };
    let assert_amd = |v: &dmenu::MenuView, on: bool| {
        assert_eq!(v.about_title, "AMD Anti-Lag 2");
        assert_eq!(v.values.len(), 2);
        assert_eq!(v.values[usize::from(on)].1, true);
        assert!(
            !v.notes
                .iter()
                .any(|s| s.contains("DARNER_") || s.contains("对照测试"))
        );
        assert!(!format!("{:?}", v.rows).contains("NVIDIA Reflex"));
        assert!(
            matches!(&v.rows[v.picked],dmenu::MenuRow::Setting{label,dim:false,toggle:Some(yes),..}
            if label=="AMD Anti-Lag 2" && *yes==on)
        );
    };
    let wait = darner_view(&view(s));
    assert_amd(&wait, true);
    assert!(wait.notes.iter().any(|x| x.contains("进入游戏")));
    reflex::a_tick(true);
    assert!(al::active());
    assert_eq!(
        crate::panels::kn_latency_ui::metric(0),
        Some(("ANTI-LAG 2", "ON", true))
    );
    let v = capture(s, "amd-zh-on", [2560, 1440]);
    assert_amd(&v, true);
    assert!(v.about.contains("鼠标") && v.notes.iter().any(|s| s.contains("已生效")));
    // Pick an actual pixel in the switch row, not the profile model.
    let hit = (0..1440)
        .step_by(6)
        .find_map(|y| {
            (0..2560).step_by(18).find_map(|x| {
                dmenu::hit_at((x, y))
                    .filter(|h| matches!(h,dmenu::Hit::Row{row,tag:false,..} if *row==v.picked))
            })
        })
        .expect("hit the painted Anti-Lag 2 row");
    click(s, hit);
    assert_eq!(s.opts[opt].wanted, Some(0));
    assert!(!al::requested());
    reflex::a_tick(true);
    assert!(!al::active());
    assert_eq!(
        crate::panels::kn_latency_ui::metric(0),
        Some(("ANTI-LAG 2", "OFF", false))
    );
    let off = fs::read_to_string(&file).unwrap();
    assert!(off.contains("antilag2 = off"));
    for line in original.lines() {
        assert!(off.contains(line), "lost {line}");
    }
    let v = capture(s, "amd-zh-off", [1280, 720]);
    assert_amd(&v, false);
    // Re-read the saved option through the real restart path.
    al::request(true);
    crate::settings::of_the_card(&file);
    assert!(!al::requested());
    act_on(s, CONFIRM);
    assert_eq!(s.opts[opt].wanted, Some(1));
    assert!(al::requested() && s.menu.look.choosing.is_none());
    assert!(fs::read_to_string(&file).unwrap().contains("antilag2 = on"));
    reflex::a_tick(true);
    assert!(al::active());
    super::i18n::set_language(Some("en"));
    let v = capture(s, "amd-en-on", [3840, 2160]);
    assert_amd(&v, true);
    assert!(v.about.contains("mouse") && v.notes.iter().any(|s| s.contains("Active")));
    act_on(s, LEFT);
    assert!(!al::requested());
    act_on(s, RESET);
    assert!(al::requested() && s.opts[opt].wanted.is_none());
    let reset = fs::read_to_string(&file).unwrap();
    assert!(reset.contains("reflex = off") && !reset.contains("antilag2 = off"));
    // Profiles and undo use 0 = default, 1 = off and 2 = on. This is
    // distinct from the two-position visual switch.
    for (pick, on) in [(1, false), (2, true), (0, true)] {
        set_to(s, Item::Opt(opt), pick);
        reflex::a_tick(true);
        assert_eq!((al::requested(), al::active()), (on, on));
    }
    s.menu.look.search = Some("anti-lag".to_string());
    let all = tabs(s);
    let result = all.iter().find(|x| x.name == SEARCH).unwrap();
    assert!(rows(result).contains(&Item::Opt(opt)));
    // Expert can inspect Reflex on Radeon, without unlocking the NVIDIA path.
    let before = fs::read(&file).unwrap();
    let nv = s.opts.iter().position(|o| o.def.key == "reflex").unwrap();
    s.menu.look.search = None;
    s.menu.look.expert = true;
    let all = tabs(s);
    let q = all.iter().position(|p| p.name == QUICK).unwrap();
    s.menu.look.tab = q;
    s.menu.look.row.resize(all.len(), 0);
    s.menu.look.row[q] = rows(&all[q])
        .iter()
        .position(|i| *i == Item::Opt(nv))
        .unwrap();
    assert!(values_of(s, &Item::Opt(nv)).is_none());
    for (lang, name, limit) in [
        ("en", "amd-expert-en", "NVIDIA only"),
        ("zh-CN", "amd-expert-zh", "仅限 N 卡"),
    ] {
        super::i18n::set_language(Some(lang));
        let menu = capture(s, name, [2560, 1440]);
        assert!(menu.about_title.eq_ignore_ascii_case("NVIDIA Reflex"));
        if lang == "zh-CN" {
            assert!(!menu.note.contains("NVIDIA only"));
        }
        assert!(menu.values.is_empty() && menu.notes.iter().any(|note| note.contains(limit)));
        assert!(matches!(&menu.rows[menu.picked],dmenu::MenuRow::Setting{
            dim:true,toggle:None,kind:dmenu::RowKind::KnStatus,value,..
        } if value.eq_ignore_ascii_case(limit)));
        assert!(menu.rows.iter().any(
            |r| matches!(r,dmenu::MenuRow::Setting{label,toggle:Some(true),dim:false,..}
            if label.eq_ignore_ascii_case("AMD Anti-Lag 2"))
        ));
        for action in [RIGHT, CONFIRM, LEFT, RESET] {
            act_on(s, action);
        }
        assert_eq!(fs::read(&file).unwrap(), before);
    }
    s.menu.look.search = Some("reflex".to_string());
    let all = tabs(s);
    assert!(rows(all.iter().find(|p| p.name == SEARCH).unwrap()).contains(&Item::Opt(nv)));
    println!(
        "KN_AL2_EXPERT quick=amd expert=amd+reflex position=adjacent readonly=true saved_unchanged=true en_zh=true"
    );
    assert_eq!(
        crate::panels::kn_latency_ui::quick_pair(),
        Some(("antilag2", "on"))
    );
    al::shutdown();
    assert!(!al::active());
    // The following are UI-only fixtures. No second vendor SDK is loaded.
    super::i18n::set_language(Some("zh-CN"));
    al::preview(al::AMD, false);
    locate(s, al::AMD_KEY);
    let v = capture(s, "unavailable", [1280, 720]);
    assert!(v.values.is_empty() && v.notes.iter().any(|x| x.contains("驱动")));
    assert!(matches!(
        &v.rows[v.picked],
        dmenu::MenuRow::Setting {
            dim: true,
            toggle: None,
            ..
        }
    ));
    let kept = fs::read(&file).unwrap();
    act_on(s, RIGHT);
    assert_eq!(fs::read(&file).unwrap(), kept);
    al::preview(al::NVIDIA, false);
    locate(s, "reflex");
    let v = darner_view(&view(s));
    assert_eq!(v.about_title, "NVIDIA Reflex");
    assert!(!format!("{:?}", v.rows).contains("Anti-Lag"));
    assert_eq!(
        crate::panels::kn_latency_ui::metric(2),
        Some(("REFLEX", "ON + BOOST", true))
    );
    al::preview(al::INTEL, false);
    locate(s, al::INTEL_KEY);
    let v = darner_view(&view(s));
    assert!(v.about_title.contains("XeLL") && v.values.is_empty());
    assert!(v.notes.iter().any(|x| x.contains("XeSS")));
    act_on(s, CONFIRM);
    assert_eq!(fs::read(&file).unwrap(), kept);
    al::preview(0, false);
    menu::close(s);
    println!(
        "KN_AL2_F10 amd_live=true mouse=ok keyboard=ok reload=ok reset=ok profiles=ok zh_en=ok amd_missing=disabled nvidia=reflex intel=xell_status compact_unchanged=true"
    );
}

// UI and setting roundtrip only. No claim of driving an NVIDIA card.
#[cfg(test)]
#[test]
#[ignore = "isolated menu; simulated NVIDIA selection, no driver calls"]
fn kn_nv_menu_no_lock() {
    use crate::render::kn_latency as al;
    use std::fs;
    assert!(std::env::var_os("DARNER_REFLEX").is_none());
    let root = std::env::temp_dir().join(format!("kn-menu-nv-only-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let file = root.join("settings.ini");
    fs::write(&file, "[picture]\nreflex = off\nantilag2 = on\n").unwrap();
    fs::write(
        root.join("menu_style.ini"),
        "language = zh-CN\nquick_pins = antilag2\n",
    )
    .unwrap();
    al::preview(al::NVIDIA, false);
    crate::settings::load(file.clone());
    super::load(file.clone());
    let mut guard = super::state();
    let s = guard.as_mut().unwrap();
    menu::open_now(s);
    super::i18n::set_language(Some("zh-CN"));
    let nv = s.opts.iter().position(|o| o.def.key == "reflex").unwrap();
    let amd = s.opts.iter().position(|o| o.def.key == "antilag2").unwrap();
    assert_eq!(
        crate::panels::kn_latency_ui::quick_pair(),
        Some(("reflex", "on"))
    );
    for expert in [true, false] {
        s.menu.look.expert = expert;
        let pages = tabs(s);
        assert!(pages.iter().all(|p| !rows(p).contains(&Item::Opt(amd))));
        let q = pages.iter().position(|p| p.name == QUICK).unwrap();
        s.menu.look.tab = q;
        s.menu.look.row.resize(pages.len(), 0);
        s.menu.look.row[q] = rows(&pages[q])
            .iter()
            .position(|i| *i == Item::Opt(nv))
            .unwrap();
        assert!(not_ready(s, Item::Opt(nv)).is_none());
        assert!(s.opts[nv].env.is_none());
    }
    assert_eq!(s.opts[nv].wanted, Some(0));
    for (action, want, name) in [
        (RIGHT, 1, "on"),
        (RIGHT, 2, "boost"),
        (LEFT, 1, "on"),
        (LEFT, 0, "off"),
    ] {
        act_on(s, action);
        assert_eq!(s.opts[nv].wanted, Some(want));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(&format!("reflex = {name}")) && text.contains("antilag2 = on"));
        let v = darner_view(&view(s));
        assert_eq!(v.about_title, "NVIDIA Reflex");
        assert!(v.values.iter().any(|(name, _)| name == "增强"));
        assert!(matches!(
            &v.rows[v.picked],
            dmenu::MenuRow::Setting { dim: false, .. }
        ));
        if want == 2
            && let Some(dir) = std::env::var_os("KN_LAB_PREVIEW_DIR")
        {
            let (w, h, p) = paint(&view(s), 2560, 1440).unwrap();
            fs::write(
                std::path::PathBuf::from(dir).join(format!("low-nvidia-zh-fixture-{w}x{h}.rgba")),
                p.as_flattened(),
            )
            .unwrap();
        }
    }
    menu::close(s);
    println!(
        "KN_AL2_NV fixture_only=true driver_calls=0 settings=off,on,boost,on,off unrelated_amd_unchanged=true"
    );
}
