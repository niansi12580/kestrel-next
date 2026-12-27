#[cfg(test)]
#[test]
#[ignore = "one disposable input profile; no game or headset"]
fn kn_mouse_v1_menu() {
    use super::extra;
    use std::fs;
    let path = std::env::temp_dir().join(format!("mouse-v1-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let settings = path.join("settings.ini");
    let controls =
        std::path::PathBuf::from(std::env::var_os("DARNER_CONTROLS_INI").expect("test profile"));
    assert!(controls.starts_with(std::env::temp_dir()));
    assert!(darner_input::kn_classic_keys());
    let seed = "[picture]\nframe_generation = 2x\nupscaler = fsr\nresolution = 3840x2160\n";
    fs::write(&settings, seed).unwrap();
    fs::write(path.join("menu_style.ini"), "language = en\n").unwrap();
    fs::write(&controls,"aim_sensitivity = 0.60\nscope_sensitivity = 1.00\nscroll_scope_zoom = 1\ncustom_user_line = keep\n").unwrap();
    crate::settings::load(settings.clone());
    super::load(settings.clone());
    let mut g = super::state();
    let s = g.as_mut().unwrap();
    menu::open_now(s);
    let ime = extra::start("english_keyboard").unwrap();
    let pc = extra::start("pc_controls").unwrap();
    let selected_ime = || usize::from(darner_input::ways::on("english_keyboard"));
    assert_eq!(selected_ime(), 1);
    assert_eq!(extra::current(s, ime), 1);
    assert!(!extra::fixed(ime));
    assert_eq!(extra::STARTS[pc].values[1], ("darner", "Kestrel-Next"));
    let selected = |s: &mut State, key: &str| {
        let index = extra::start(key).expect("registered control row");
        let item = Item::Start(index);
        let pages = tabs(s);
        let (t, p) = pages
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == "look.tab.controls")
            .unwrap();
        let id = rows(p)
            .iter()
            .position(|r| *r == item)
            .unwrap_or_else(|| panic!("control not visible: {key}"));
        s.menu.look.row.resize(pages.len(), 0);
        s.menu.look.row[t] = id;
        s.menu.look.tab = t;
        s.menu.look.top = None;
        s.menu.look.bar = None;
        s.menu.look.choosing = None;
        s.menu.look.search = None;
        (index, item)
    };
    for expert in [false, true] {
        s.menu.look.expert = expert;
        for lang in ["en", "zh-CN", "zh-TW"] {
            super::i18n::set_language(Some(lang));
            let about = extra::words("pc_controls", "about");
            assert!(about.contains("Alt") && about.contains("F5") && !about.contains("Darner"));
            for key in ["aim_sensitivity", "scope_sensitivity", "scroll_scope_zoom"] {
                let (idx, item) = selected(s, key);
                let v = view(s);
                let actual = darner_view(&v);
                let expected = extra::words(key, "label");
                assert_ne!(expected, "?");
                assert!(!actual.about.is_empty());
                assert_eq!(
                    actual.about_title.to_uppercase(),
                    expected.to_uppercase(),
                    "{lang} {key}"
                );
                assert!(!extra::fixed(idx));
                assert!(waiting(s, idx).is_none(), "{key} disabled");
                assert!(values_of(s, &item).is_some());
                if !expert && let Some(out) = std::env::var_os("KN_LAB_PREVIEW_DIR") {
                    let (w, h, p) = paint(&v, 1920, 1080).unwrap();
                    fs::write(
                        std::path::PathBuf::from(out)
                            .join(format!("mouse-{lang}-{key}-{w}x{h}.rgba")),
                        p.as_flattened(),
                    )
                    .unwrap();
                }
            }
        }
    }
    // A real layout switch belongs to the window, not the offscreen test.
    assert_eq!(selected_ime(), 1);
    for (name, value, expected) in [
        ("aim_sensitivity", "0.35", (0.35, 1., true)),
        ("scope_sensitivity", "1.25", (0.35, 1.25, true)),
        ("scroll_scope_zoom", "0", (0.35, 1.25, false)),
    ] {
        let (idx, item) = selected(s, name);
        let pick = extra::STARTS[idx]
            .values
            .iter()
            .position(|(n, _)| *n == value)
            .unwrap();
        set_to(s, item, pick);
        assert_eq!(extra::current(s, idx), pick);
        assert_eq!(darner_input::kn_mouse_options(), expected);
    }
    let persisted = fs::read_to_string(&controls).unwrap();
    for line in [
        "aim_sensitivity = 0.35",
        "scope_sensitivity = 1.25",
        "scroll_scope_zoom = 0",
        "custom_user_line = keep",
    ] {
        assert!(persisted.contains(line), "{line} missing from {persisted}");
    }
    for name in ["aim_sensitivity", "scope_sensitivity", "scroll_scope_zoom"] {
        selected(s, name);
        act_on(s, RESET);
    }
    assert_eq!(darner_input::kn_mouse_options(), (0.60, 1., true));
    assert_eq!(fs::read_to_string(&settings).unwrap(), seed);
    println!("KN_MOUSE_UI locales=3 standard=3 expert=3 live=3 saved=3 reset=3 picture=unchanged");
}
