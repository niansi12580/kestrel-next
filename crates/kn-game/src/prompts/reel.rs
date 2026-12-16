use super::{BLACK, Contour, Edge, Icons, Point, WheelHint, gfx, read_icons};

/// Draw a mouse with a solid wheel and one or two arrows. Outlines rather
/// than a font-specific pictograph keep the small cap legible in all locales.
fn wheel_glyph(both_ways: bool) -> Vec<Contour> {
    let p = |x, y| Point { x, y };
    let line = |x, y| Edge::Line(p(x, y));
    let curve = |cx, cy, x, y| Edge::Curve {
        control: p(cx, cy),
        to: p(x, y),
    };
    let mut shapes = vec![
        Contour {
            start: p(440, 156),
            edges: vec![
                curve(742, 156, 742, 465),
                line(742, 805),
                curve(742, 1114, 440, 1114),
                curve(138, 1114, 138, 805),
                line(138, 465),
                curve(138, 156, 440, 156),
            ],
        },
        Contour {
            start: p(440, 250),
            edges: vec![
                curve(235, 250, 235, 465),
                line(235, 805),
                curve(235, 1020, 440, 1020),
                curve(645, 1020, 645, 805),
                line(645, 465),
                curve(645, 250, 440, 250),
            ],
        },
        Contour {
            start: p(440, 327),
            edges: vec![
                curve(512, 327, 512, 399),
                line(512, 567),
                curve(512, 639, 440, 639),
                curve(368, 639, 368, 567),
                line(368, 399),
                curve(368, 327, 440, 327),
            ],
        },
    ];
    let arrow = if both_ways {
        Contour {
            start: p(971, 152),
            edges: vec![
                line(1175, 455),
                line(1031, 455),
                line(1031, 825),
                line(1175, 825),
                line(971, 1128),
                line(767, 825),
                line(911, 825),
                line(911, 455),
                line(767, 455),
                line(971, 152),
            ],
        }
    } else {
        Contour {
            start: p(911, 310),
            edges: vec![
                line(1031, 310),
                line(1031, 685),
                line(1164, 685),
                line(971, 966),
                line(778, 685),
                line(911, 685),
                line(911, 310),
            ],
        }
    };
    shapes.push(arrow);
    shapes
}

/// Substitute just the ink. The white cap, A/D, clicks and all unrelated
/// stick directions must remain the same even while a reader is open.
pub(super) fn caps(keycaps: &[u8], hint: WheelHint) -> Option<Vec<u8>> {
    let targets: &[u32] = match hint {
        WheelHint::Normal => return None,
        WheelHint::Read => &[27],
        WheelHint::Reel => &[26, 29, 59],
    };
    let Icons { movie, icons } = read_icons(keycaps).ok()?;
    let glyph = wheel_glyph(hint == WheelHint::Read);
    let mut changes = Vec::new();
    for (number, shapes) in icons {
        if targets.contains(&number)
            && let [_, front, ..] = shapes.as_slice()
        {
            changes.push(gfx::shape(*front, BLACK, &glyph)?);
        }
    }
    if changes.is_empty() {
        None
    } else {
        movie.replace_shapes(&changes)
    }
}
