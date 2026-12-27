#[cfg(test)]
#[test]
#[ignore = "fresh exclusive synthetic profile; never opens a runtime or title"]
fn kn_vr_controls_parity() {
    use crate::render::{generate, kn_latency as al, vr};
    use std::fs;
    let root = std::env::temp_dir().join(format!("kn-vr-panel-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let f = root.join("settings.ini");
    let seed = "[picture]\nresolution = 3840x2160\nframe_generation = 2x\nreflex = boost\nantilag2 = on\nmotion_blur = off\n";
    fs::write(&f, seed).unwrap();
    fs::write(
        root.join("menu_style.ini"),
        "language = en\nquick_pins = frame_generation,reflex,vr_mode\n",
    )
    .unwrap();
    crate::settings::load(f.clone());
    super::load(f.clone());
    let mut g = super::state();
    let s = g.as_mut().unwrap();
    menu::open_now(s);
    let keys = super::vr_words::KEYS;
    let item = |s: &State, k: &str| Item::Opt(s.opts.iter().position(|o| o.def.key == k).unwrap());
    for expert in [true, false] {
        s.menu.look.expert = expert;
        let ps = tabs(s);
        assert_eq!(ps.iter().any(|p| p.name == "kn.vr"), vr::enabled());
        for p in &ps {
            for i in rows(p) {
                if let Item::Opt(o) = i {
                    let key = s.opts[o].def.key;
                    assert!(!super::vr_words::hides(key), "{} leaked into {}", key, p.name);
                }
            }
        }
        if !vr::enabled() {
            continue;
        }
        assert!(
            !ps.iter()
                .any(|p| p.name == KN_STORY || p.name == TRAINER || p.name == ONLINE)
        );
        let entries = rows(ps.iter().find(|p| p.name == "kn.vr").unwrap());
        for k in keys {
            assert!(entries.contains(&item(s, k)));
        }
        assert_eq!(entries.len(), 5);
    }
    if !vr::enabled() {
        assert_eq!(fs::read_to_string(f).unwrap(), seed);
        println!("KN_VR_UI desktop_no_rows=true no_writes=true");
        return;
    }
    assert_eq!(vr::controls_for_test(), [true, true, true, true, false]);
    assert!(!vr::active() && !vr::receives() && !al::requested());
    generate::ask(3);
    assert_eq!(generate::status(), "Frame generation is off");
    assert_eq!(vr::adapter().is_some(), false);
    let select = |s: &mut State, i: Item| {
        let ps = tabs(s);
        let t = ps.iter().position(|p| p.name == "kn.vr").unwrap();
        s.menu.look.row.resize(ps.len(), 0);
        s.menu.look.row[t] = rows(&ps[t]).iter().position(|r| *r == i).unwrap();
        s.menu.look.tab = t;
        s.menu.look.top = None;
        s.menu.look.bar = None;
        s.menu.look.choosing = None;
        s.menu.look.search = None;
    };
    for (tag, res) in [
        ("zh-CN", [1920, 1080]),
        ("zh-TW", [2560, 1440]),
        ("en", [1280, 720]),
    ] {
        super::i18n::set_language(Some(tag));
        for k in keys {
            let i = item(s, k);
            select(s, i);
            let model = view(s);
            let visible = darner_view(&model);
            assert_eq!(visible.about_title, super::vr_words::text(k));
            assert_eq!(visible.values.len(), 2);
            assert!(visible.values[1].1);
            assert!(!visible.about.is_empty());
            assert_eq!(values_of(s, &i), Some((2, 1)));
            assert!(!visible.tabs.iter().any(|t| t.starts_with("kn.")));
            if k == "vr_mode"
                && let Some(path) = std::env::var_os("KN_LAB_PREVIEW_DIR")
            {
                let (w, h, p) = paint(&model, res[0], res[1]).unwrap();
                fs::write(
                    std::path::PathBuf::from(path).join(format!("vr-{tag}-{w}x{h}.rgba")),
                    p.as_flattened(),
                )
                .unwrap();
            }
        }
    }
    for (n, k) in keys.iter().enumerate() {
        let i = item(s, k);
        select(s, i);
        act_on(s, CONFIRM);
        assert!(!vr::controls_for_test()[n], "{k}");
        assert_eq!(values_of(s, &i), Some((2, 0)));
        assert!(s.menu.look.choosing.is_none());
        set_to(s, i, 2);
        assert!(vr::controls_for_test()[n]);
        set_to(s, i, 1);
        assert!(!vr::controls_for_test()[n]);
        set_to(s, i, 0);
        assert!(vr::controls_for_test()[n]);
        act_on(s, LEFT);
        assert!(!vr::controls_for_test()[n]);
    }
    let persisted = fs::read_to_string(&f).unwrap();
    for line in [
        "vr_mode = screen",
        "vr_hud = world",
        "vr_head_look = off",
        "vr_hands = off",
        "frame_generation = 2x",
        "motion_blur = off",
        "reflex = boost",
    ] {
        assert!(persisted.contains(line), "{line} missing: {persisted}");
    }
    assert!(vr::key_mode());
    super::renew(s);
    assert_eq!(values_of(s, &item(s, "vr_mode")), Some((2, 1)));
    assert_eq!(fs::read_to_string(&f).unwrap(), persisted);
    select(s, Item::KnCenter);
    act_on(s, CONFIRM);
    assert_eq!(s.menu.note, Some(super::vr_words::status()));
    assert!(!vr::controls_for_test()[4]);
    menu::close(s);
    drop(g);
    crate::settings::load(f.clone());
    assert_eq!(vr::controls_for_test(), [false; 5]);
    println!("KN_VR_UI profiles=isolated options=4 recenter=guarded ctrl_f11=live locales=3 fg=off reload=ok");
}
