// Kestrel Native Lab. A drag is only a preview. The normal menu setter is
// called once at release, never for intermediate pipeline/texture settings.
fn kn_can_slide(opt: &super::Opt) -> bool {
    use super::base::game::settings::{Kind, Target};
    opt.env.is_none()
        && (3..=100).contains(&opt.def.choices.len())
        && matches!(
            opt.def.target,
            Target::Field {
                kind: Kind::F32 | Kind::U32 | Kind::I32,
                ..
            } | Target::UpscalerScale
                | Target::Exposure
                | Target::Sharpening
                | Target::Warmth
                | Target::HudScale
                | Target::TextureDetail
                | Target::CrowdDensity
                | Target::TrafficDensity
                | Target::DrawDistance
                | Target::CarDetailDistance
        )
}

fn kn_valid(s: &State, t: dmenu::KnTrack) -> bool {
    let l = &s.menu.look;
    if !super::menu_open()
        || l.tab != t.tab
        || l.typing.is_some()
        || l.ask_reset
        || l.ask_tempt
        || l.choosing.is_some()
        || l.open.is_some()
        || studio::active(s)
        || super::tools::list_open()
        || menu::rebinding(s).is_some()
        || !dmenu::kn_same(t)
    {
        return false;
    }
    let Some(o) = s.opts.get(t.option) else {
        return false;
    };
    if !kn_can_slide(o)
        || o.def.choices.len() + 1 != t.count
        || t.index >= t.count
        || unused(s, o)
        || not_ready(s, Item::Opt(t.option)).is_some()
    {
        return false;
    }
    let tabs = tabs(s);
    let Some(tab) = tabs.get(t.tab) else {
        return false;
    };
    let mut line = 0usize;
    for section in &tab.sections {
        let start = line + 1;
        if (start..start + section.items.len()).contains(&t.row) {
            return matches!(section.items[t.row-start],Item::Opt(x) if x==t.option);
        }
        line = start + section.items.len();
    }
    false
}

fn kn_cancelled() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: test the current button state only while the menu owns focus.
    our_window().is_none() || unsafe { GetAsyncKeyState(0x02) < 0 || GetAsyncKeyState(0x1b) < 0 }
}

fn kn_hold(s: &mut State, mut t: dmenu::KnTrack, x: u32, down: bool) -> bool {
    if !kn_valid(s, t) {
        s.menu.look.kn_slide = None;
        return true;
    }
    let old = s.menu.look.kn_slide;
    t.index = t.value_at(x);
    if down {
        s.menu.look.kn_slide = Some(t);
        return old != Some(t);
    }
    s.menu.look.kn_slide = None;
    set_to(s, Item::Opt(t.option), t.index);
    true
}

#[cfg(test)]
mod kn_lab_picker {
    #[test]
    fn slider_zero_is_reset_and_every_choice_round_trips() {
        use super::menu;
        assert_eq!(menu::pick(0), None);
        for v in 0..=100 {
            assert_eq!(menu::index(menu::pick(v)), v);
        }
    }
}
