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
