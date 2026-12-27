// No title, plugin or live save. Exercise the real F10 input and paint paths.
#[test]
#[ignore = "process-isolated menu and transient fixture"]
fn kn_story_deck_parity() {
    use crate::story::{Deck, Tool};
    use std::fs;
    let profile = std::env::temp_dir().join(format!("kn-parity-deck-{}", std::process::id()));
    fs::create_dir(&profile).unwrap();
    let path = profile.join("settings.ini");
    let original = b"[picture]\nresolution = 3840x2160\n";
    fs::write(&path, original).unwrap();
    fs::write(profile.join("menu_style.ini"), "language = zh-CN\n").unwrap();
    crate::settings::load(path.clone());
    super::load(path.clone());
    let mut state = super::state();
    let s = state.as_mut().unwrap();
    s.story = Deck::mock();
    menu::open_now(s);
    let render = |s: &State, name: &str, sz: [u32; 2]| {
        let v = view(s);
        let (w, h, p) = paint(&v, sz[0], sz[1]).unwrap();
        if let Some(dir) = std::env::var_os("KN_LAB_PREVIEW_DIR") {
            fs::write(
                std::path::PathBuf::from(dir).join(format!("deck-{name}-{w}x{h}.rgba")),
                p.as_flattened(),
            )
            .unwrap();
        }
        darner_view(&v)
    };
    let choose = |s: &mut State, t: Tool| {
        s.menu.look.bar = None;
        s.menu.look.choosing = None;
        s.menu.look.search = None;
        s.menu.look.top = None;
        let pages = tabs(s);
        let page = pages
            .iter()
            .position(|p| p.name == KN_STORY)
            .expect("offline tools page");
        s.menu.look.tab = page;
        s.menu.look.row.resize(pages.len(), 0);
        s.menu.look.row[page] = rows(&pages[page])
            .iter()
            .position(|i| *i == Item::KnStory(t))
            .expect("tool on current page");
        s.story.show_story(true);
    };
    for expert in [true, false] {
        s.menu.look.expert = expert;
        let pages = tabs(s);
        for key in [QUICK, "look.tab.controls"] {
            assert!(
                rows(pages.iter().find(|p| p.name == key).unwrap()).contains(&Item::KnStory(Tool::Strength))
            );
        }
        assert!(!pages.iter().any(|p| p.name == ONLINE || p.name == TRAINER));
    }
    choose(s, Tool::Group);
    assert_eq!(s.story.count(Tool::Group), 9);
    let mut unique = std::collections::BTreeSet::new();
    let mut visits = 0;
    for group in 0..9 {
        // Keep the synthetic actor current on a slow rasterizer, without
        // changing the real 900 ms expiry or bypassing a state check.
        assert_eq!(s.story.current(Tool::Group), group);
        s.story = Deck::mock();
        set_to(s, Item::KnStory(Tool::Group), group);
        choose(s, Tool::Group);
        assert!(kn_story_page(s));
        assert_eq!(s.story.current(Tool::Group), group);
        let menu = render(s, &format!("zh-{group}"), [1920, 1080]);
        assert_eq!(menu.about_title, Tool::Group.label());
        assert_eq!(menu.values.len(), 9);
        assert!(menu.values[group].1);
        assert!(
            !menu
                .tabs
                .iter()
                .any(|name| name.starts_with("kn.") || name.starts_with("trainer."))
        );
        for t in s.story.rows() {
            choose(s, t);
            let m = darner_view(&view(s));
            assert_eq!(m.about_title, t.label());
            assert!(!m.about.is_empty());
            assert!(matches!(&m.rows[m.picked],dmenu::MenuRow::Setting{label,..} if label==t.label()));
            assert_eq!(m.values.len(), s.story.count(t));
            visits += 1;
            unique.insert(t as usize);
        }
        choose(s, Tool::Group);
        act_on(s, RIGHT);
    }
    assert_eq!(s.story.current(Tool::Group), 0);
    assert_eq!(unique.len(), crate::story::count_for_test());
    // Painting all nine pages may outlast the fixture's 900 ms heartbeat.
    // Start a fresh scene instead of bypassing the live freshness gate.
    s.story = Deck::mock();
    choose(s, Tool::Group);
    act_on(s, LEFT);
    assert_eq!(s.story.current(Tool::Group), 8);
    choose(s, Tool::TrainMax);
    act_on(s, RIGHT);
    let selected = darner_view(&view(s));
    assert!(!format!("{:?}", selected.rows).contains("再次确认"));
    click(
        s,
        dmenu::Hit::Row {
            row: selected.picked,
            back: false,
            tag: false,
        },
    );
    let m = render(s, "confirm", [2560, 1440]);
    assert!(format!("{:?}", m.rows).contains("再次确认"), "{:?}", m.rows);
    act_on(s, DOWN);
    act_on(s, UP);
    let m = darner_view(&view(s));
    assert!(!format!("{:?}", m.rows).contains("再次确认"));
    set_to(s, Item::KnStory(Tool::Group), 2);
    choose(s, Tool::TrainingPage);
    act_on(s, CONFIRM);
    assert_eq!(s.story.current(Tool::Group), 8);
    s.story = Deck::mock();
    choose(s, Tool::God);
    let visible = darner_view(&view(s));
    click(
        s,
        dmenu::Hit::Row {
            row: visible.picked,
            back: false,
            tag: false,
        },
    );
    assert_eq!(s.story.current(Tool::God), 1);
    act_on(s, CONFIRM);
    assert_eq!(s.story.current(Tool::God), 0);
    set_to(s, Item::KnStory(Tool::Group), 1);
    choose(s, Tool::Strength);
    assert_eq!(s.story.count(Tool::Strength), 13);
    act_on(s, CONFIRM);
    assert_eq!(s.menu.look.choosing, Some(0));
    act_on(s, UP);
    act_on(s, CONFIRM);
    assert_eq!(s.story.current(Tool::Strength), 12);
    let high = render(s, "aim-cn", [1920, 1080]);
    assert!(high.values[12].1);
    assert!(format!("{:?}", high.rows[high.picked]).contains("300%"));
    act_on(s, RESET);
    assert_eq!(s.story.current(Tool::Strength), 0);
    super::i18n::set_language(Some("en"));
    let m = render(s, "aim-en", [1280, 720]);
    assert_eq!(m.about_title, "Aim assist strength");
    assert!(m.values.iter().any(|v| v.0.contains("300%")));
    super::i18n::set_language(Some("zh-TW"));
    let m = render(s, "aim-tw", [1920, 1080]);
    assert_eq!(m.about_title, "輔助瞄準強度");
    menu::close(s);
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(!profile.join("save-backups").exists());
    println!(
        "KN_STORY_MENU groups=9 distinct={} visits={visits} aim=13 training=ok cancel=ok locales=3 no_profile_writes=true",
        unique.len()
    );
}
