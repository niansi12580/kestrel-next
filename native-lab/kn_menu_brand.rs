// Kestrel's wing-cut title band. All geometry is in the existing menu's
// logical coordinates. No navigation, scaling or pointer targets are shifted.
fn kn_ribbon(c: &mut Canvas, k: f32, w: f32, h: f32, dock: bool) {
    let a = |v: f32| (v * k).round().max(0.) as u32;
    let p = |v: f32| v * k;
    c.shade(
        (p(1.), p(1.), p(w - 1.), p(70.)),
        (13, 40, 58),
        (12, 22, 37),
        1.,
        1.,
    );
    c.shade(
        (p(1.), p(70.), p(w - 1.), p(71.)),
        (34, 56, 75),
        (34, 56, 75),
        1.,
        1.,
    );
    let cut = w * 0.75;
    for y in 0..a(4.).max(2) {
        let x = a(cut).saturating_sub(y);
        c.fill_rect(1, y, x, y + 1, theme::CYAN);
        c.fill_rect(x + a(4.), y, x + a(17.), y + 1, theme::PINK);
        c.fill_rect(x + a(21.), y, a(w - 1.), y + 1, (39, 75, 96));
    }
    c.fill_rect(
        a(282.),
        a(27.),
        a(283.).max(a(282.) + 1),
        a(55.),
        (62, 91, 113),
    );
    if !dock {
        c.round_rect(
            (p(786.), p(134.), p(w - 19.), p(593.)),
            p(8.),
            (13, 26, 41),
            (14, 30, 46),
            1.,
            None,
        );
        c.round_rect(
            (p(786.), p(134.), p(w - 19.), p(593.)),
            p(8.),
            (34, 56, 75),
            (32, 47, 67),
            1.,
            Some(p(1.).max(1.)),
        );
        c.shade(
            (p(1.), p(640.), p(w - 1.), p(h - 1.)),
            (12, 24, 39),
            (12, 24, 39),
            1.,
            1.,
        );
    }
}

fn kn_wordmark(pixels: &mut [[u8; 4]], width: u32, height: u32, k: f32) {
    let src = include_bytes!("kn-wordmark.rgba");
    let at = |n: f32| (n * k).round() as usize;
    let (x, y, w, h) = (at(84.), at(31.), at(180.), at(20.));
    if x + w > width as usize || y + h > height as usize || h == 0 || w == 0 {
        return;
    }
    for j in 0..h {
        for i in 0..w {
            let mut rgba = [0u32; 4];
            let mut area = 0;
            for sy in j * 48 / h..((j + 1) * 48).div_ceil(h) {
                for sx in i * 432 / w..((i + 1) * 432).div_ceil(w) {
                    for c in 0..4 {
                        rgba[c] += src[4 * (sy * 432 + sx) + c] as u32;
                    }
                    area += 1;
                }
            }
            if rgba[3] == 0 {
                continue;
            }
            let to = &mut pixels[(y + j) * width as usize + x + i];
            let a = rgba[3] / area;
            for c in 0..3 {
                to[c] = (rgba[c] / area + to[c] as u32 * (255 - a) / 255).min(255) as u8;
            }
            to[3] = (a + u32::from(to[3]) * (255 - a) / 255).min(255) as u8;
        }
    }
}
pub(crate) fn kn_strings(v: MenuView) -> MenuView {
    kn_view_for(v, crate::render::kn_using_radeon())
}

pub(crate) fn kn_view_for(mut v: MenuView, radeon: bool) -> MenuView {
    use crate::panels::kn_words::{chinese, localized_for, word};
    if !chinese() {
        return v;
    }
    let nr_inactive = v
        .notes
        .iter()
        .any(|s| s.starts_with(crate::panels::kn_runtime::DLSS_UNUSED));
    let tr = |s: &mut String| {
        *s = localized_for(s, radeon);
    };
    for s in [
        &mut v.title,
        &mut v.about_title,
        &mut v.about,
        &mut v.note,
        &mut v.hint,
        &mut v.expert_label,
        &mut v.optimize_label,
        &mut v.search_hint,
    ] {
        tr(s);
    }
    for s in v.tabs.iter_mut().chain(&mut v.notes) {
        tr(s);
    }
    for (s, _) in &mut v.values {
        tr(s);
    }
    for row in &mut v.rows {
        match row {
            MenuRow::Heading(s) => tr(s),
            MenuRow::Setting {
                label,
                value,
                tags,
                toggle,
                ..
            } => {
                // Never translate custom profile names, even if they match a word in the UI.
                let name = matches!(
                    label.as_str(),
                    "Active slot" | "Duplicate to next slot" | "Profile name"
                );
                tr(label);
                if !name {
                    tr(value);
                }
                // Preserve the requested switch state while showing the actual result.
                if nr_inactive && *toggle == Some(true) && label == word("Enable DLSS 5") {
                    tags.insert(0, ("未生效".into(), Mark::Warn));
                }
                for (s, _) in tags {
                    tr(s);
                }
            }
        }
    }
    if let Some((_, presets)) = &mut v.presets {
        for s in presets {
            tr(s);
        }
    }
    if let Some(b) = &mut v.bar {
        tr(&mut b.zip);
        tr(&mut b.close);
        tr(&mut b.save);
        for t in &mut b.menus {
            tr(&mut t.label);
            if let Some(s) = t.prefix.as_mut() {
                tr(s);
            }
        }
        if let Some(m) = &mut b.open {
            if let Some(s) = &mut m.header {
                tr(s);
            }
            for line in &mut m.lines {
                if let BarLine::Entry { label, hint, .. } = line {
                    tr(label);
                    tr(hint);
                }
            }
        }
    }
    if let Some(card) = &mut v.live {
        tr(&mut card.title);
        tr(&mut card.line);
        tr(&mut card.memory_line);
    }
    if let Some(q) = &mut v.question {
        tr(&mut q.title);
        tr(&mut q.text);
        tr(&mut q.yes);
        tr(&mut q.no);
    }
    if let Some(n) = &mut v.waiting {
        tr(&mut n.title);
        tr(&mut n.how);
        for r in &mut n.rows {
            tr(r);
        }
    }
    // tools_label is also used as an input discriminator; translate only when painting it.
    if let Some(t) = &mut v.text_box {
        t.title = word(&t.title).into();
        tr(&mut t.hint);
    }
    v
}
