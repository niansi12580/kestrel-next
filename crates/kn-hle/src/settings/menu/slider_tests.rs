use super::swallow_tests::full_test_state;
use super::*;
use kn_gpu::overlay::{PanelGrid, Scale, Slider, SpanHit};

fn slider(row: &Row) -> Slider {
    row.spans
        .iter()
        .find_map(|span| match span.tone {
            Tone::Slider(bar) => Some(bar),
            _ => None,
        })
        .expect("visible engine row has a bar")
}

fn at(s: &State, slot: usize) -> Slider {
    slider(&build_panel(s).rows[FIRST_ITEM_ROW + slot])
}

#[test]
fn all_engine_choices_are_reachable_without_a_fake_default_step() {
    let mut s = full_test_state(Default::default());
    let items = items_on_page(&s, s.menu.page);
    assert_eq!(items.len(), 79);
    assert_eq!((at(&s, 0).steps, at(&s, 1).steps), (7, 4));
    for &item in &items[2..] {
        let Item::Opt(i) = item else { unreachable!() };
        let choices = s.opts[i].def.choices;
        let default = choices.iter().position(|c| Some(c.text) == s.opts[i].def.series_x);
        let original = slider(&sliders::engine_row(&s, item, false));
        assert_eq!(original.at.map(usize::from), default, "{}", s.opts[i].def.key);
        assert_eq!(usize::from(original.steps), choices.len());
        for (j, choice) in choices.iter().enumerate() {
            s.opts[i].title = Some(choice.value);
            assert_eq!(slider(&sliders::engine_row(&s, item, false)).at, Some(j as u8));
            s.menu.edit = Some(j + 1);
            assert_eq!(slider(&sliders::engine_row(&s, item, true)).at, Some(j as u8));
        }
        s.menu.edit = None;
        s.opts[i].title = None;
    }
    let Item::Opt(i) = items[2] else { unreachable!() };
    assert_eq!(at(&s, 2).scale, Scale::Grades);
    s.opts[i].title = Some(5.0);
    assert_eq!(at(&s, 2).at, None, "title-only Special is not Ultra");
    s.opts[i].wanted = Some(1);
    assert_eq!(at(&s, 2).at, Some(1));
    s.opts[i].env = Some(("low".into(), 0.));
    let fixed = at(&s, 2);
    assert_eq!(fixed.at, Some(0));
    assert!(fixed.locked);
    assert_eq!(fixed.stop(0.75), None);
}

#[test]
fn horizontal_edit_follows_the_visible_stop_even_when_inherited() {
    let mut s = full_test_state(Default::default());
    let page = s.menu.page;
    s.menu.cursor[page] = 2;
    let Item::Opt(i) = items_on_page(&s, page)[2] else {
        unreachable!()
    };
    act_on(&mut s, CONFIRM);
    assert_eq!(at(&s, 2).at, Some(2)); // Series X high
    act_on(&mut s, RIGHT);
    assert_eq!(at(&s, 2).at, Some(3));
    act_on(&mut s, RIGHT);
    assert_eq!(at(&s, 2).at, Some(3)); // no wrap
    act_on(&mut s, LEFT);
    assert_eq!(s.menu.edit, Some(0)); // high, still inherited
    act_on(&mut s, LEFT);
    assert_eq!(at(&s, 2).at, Some(1));
    act_on(&mut s, BACK);
    assert!(s.opts[i].wanted.is_none() && s.opts[i].queued.is_none());
    s.opts[i].title = Some(0.);
    act_on(&mut s, CONFIRM);
    act_on(&mut s, LEFT);
    assert_eq!(s.menu.edit, Some(0));
    act_on(&mut s, RIGHT);
    assert_eq!(at(&s, 2).at, Some(1));
    act_on(&mut s, BACK);
    s.menu.cursor[page] = 1;
    act_on(&mut s, CONFIRM);
    act_on(&mut s, LEFT);
    assert_eq!(s.menu.edit, Some(1), "Custom is not a preset to apply");
    act_on(&mut s, RIGHT);
    assert_eq!(s.menu.edit, Some(2));
}

#[test]
fn scrubbing_never_applies_intermediate_values_and_reset_restores_title() {
    let _serial = super::super::TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!("kn-engine-slider-{}.ini", std::process::id()));
    assert!(!path.exists());
    let mut s = full_test_state(path.clone());
    let page = s.menu.page;
    let Item::Opt(i) = items_on_page(&s, page)[2] else {
        unreachable!()
    };
    let row = FIRST_ITEM_ROW + 2;
    let mut spans = vec![vec![]; FIRST_ITEM_ROW + VISIBLE];
    spans[row] = vec![
        SpanHit {
            column: sliders::TRACK,
            tone: Tone::Slider(at(&s, 2)),
            u0: 0.3,
            u1: 0.7,
        },
        SpanHit {
            column: 53,
            tone: Tone::Original { reset: true },
            u0: 0.76,
            u1: 0.84,
        },
    ];
    let layout = MiddleLayout {
        rect: [0.1, 0.1, 0.9, 0.9],
        grid: PanelGrid {
            columns: COLUMNS,
            base_size: (898, 686),
            margin_u: 0.02,
            col_w_u: 0.01,
            rows: (0..spans.len())
                .map(|i| (i as f32 / 20., (i + 1) as f32 / 20.))
                .collect(),
            spans,
        },
    };
    let press = |s: &mut State| handle_mouse_click_in_layout(s, &layout, 0.35, 0.28);
    assert!(press(&mut s));
    assert_eq!(at(&s, 2).at, Some(0));
    assert!(!apply_mouse_wheel_steps(&mut s, -1));
    assert!(sliders::motion(&mut s.menu, 0.95, true));
    assert_eq!(at(&s, 2).at, Some(3));
    assert!(!sliders::motion(&mut s.menu, 0.90, true));
    assert_eq!((s.opts[i].wanted, s.opts[i].queued), (None, None));
    act_on(&mut s, BACK);
    assert!(s.menu.open && s.menu.drag.is_none());
    assert!(!sliders::release(&mut s, 0.95));
    assert!(press(&mut s));
    assert!(sliders::motion(&mut s.menu, 0.95, false));
    assert!(!sliders::release(&mut s, 0.95));
    assert!(!path.exists());
    assert!(press(&mut s));
    assert!(sliders::release(&mut s, 0.95));
    assert!(!sliders::release(&mut s, 0.35));
    assert_eq!(s.opts[i].wanted, Some(3));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("directional_shadow_quality = ultra")
    );
    assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.74, 0.28));
    assert_eq!(s.opts[i].wanted, None);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("directional_shadow_quality = default")
    );
    s.menu.top[page] = 1;
    assert!(!press(&mut s), "ignore a stale hit map");
    assert!(s.menu.drag.is_none());
    s.menu.top[page] = 0;
    s.opts[i].env = Some(("low".into(), 0.));
    assert!(!press(&mut s));
    assert_eq!(s.opts[i].wanted, None);
    std::fs::remove_file(path).unwrap();
}

// The raster is the real F10 code, not a mock-up. Run alone as it varies locale.
#[cfg(feature = "diagnostics")]
#[test]
#[ignore = "offline engine menu raster; run with --ignored --test-threads=1"]
fn engine_slider_raster() {
    let out = std::env::var_os("F10_PREVIEW_DIR").map(std::path::PathBuf::from);
    let mut count = 0;
    for (lang, _) in kn_core::i18n::languages() {
        kn_core::i18n::set_language(Some(lang));
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
            let mut s = full_test_state(Default::default());
            s.menu.story = Deck::mock();
            let page = s.menu.page;
            let list = items_on_page(&s, page);
            let mut seen = std::collections::HashSet::new();
            for start in (0..list.len()).step_by(VISIBLE) {
                let first = start.min(list.len() - VISIBLE);
                s.menu.top[page] = first;
                s.menu.cursor[page] = first;
                let panel = build_panel(&s);
                let (grid, ppm) = overlay::preview_menu(&panel, w, h);
                let layout = MiddleLayout {
                    grid,
                    rect: [0.17, 0.13, 0.83, 0.87],
                };
                let mut reference = None;
                for slot in 0..VISIBLE {
                    let idx = FIRST_ITEM_ROW + slot;
                    let hits = &layout.grid.spans[idx];
                    assert_eq!(hits.len(), panel.rows[idx].spans.len());
                    for pair in hits.windows(2) {
                        assert!(pair[0].u1 <= pair[1].u0, "overlap {lang} {h} {idx}");
                    }
                    let hit = hits[1];
                    let Tone::Slider(bar) = hit.tone else {
                        panic!("missing track")
                    };
                    seen.insert(bar.id);
                    let extent = (hit.u0, hit.u1);
                    assert_eq!(*reference.get_or_insert(extent), extent, "{lang} {h} {idx}");
                    let (a, b) = layout.grid.rows[idx];
                    let ny = 0.13 + 0.74 * (a + b) / 2.;
                    for step in 0..bar.steps {
                        let u = (step as f32 + 0.5) / bar.steps as f32;
                        let nx = 0.17 + 0.66 * (hit.u0 + (hit.u1 - hit.u0) * u);
                        assert!(handle_mouse_click_in_layout(&mut s, &layout, nx, ny));
                        assert_eq!(s.menu.cursor[page], first + slot);
                        assert_eq!(
                            slider(&sliders::engine_row(&s, list[first + slot], true)).at,
                            Some(step)
                        );
                        s.menu.drag = None;
                    }
                }
                if let Some(home) = &out
                    && h == 1080
                {
                    std::fs::write(home.join(format!("{lang}-engine-{first}.ppm")), ppm).unwrap();
                }
                count += 1;
            }
            assert_eq!(seen.len(), list.len());
            assert!(s.opts.iter().all(|o| o.wanted.is_none() && o.queued.is_none()));
        }
    }
    kn_core::i18n::set_language(Some("en"));
    println!("PASS {count} engine panels, all slider stops and hit maps");
}
