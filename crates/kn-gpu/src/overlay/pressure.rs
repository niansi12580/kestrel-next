//! Top-right, independent of the F9 performance view. The input thread
//! updates only on changes to the displayed integer percentages.
use super::{ACCENT_LEFT, ACCENT_RIGHT, Band, Panel, Row, Span, Tone};

pub(super) fn panel(values: [u8; 2], locale: &str) -> Panel {
    const COLUMNS: u16 = 28;
    let (heading, exit, labels, coarse, fine) = match locale {
        "zh-CN" => (
            "扳机调压",
            "F5 退出",
            ["左圈 · 鼠标右键", "右圈 · 鼠标左键"],
            "滚轮 ±5%",
            "Shift 微调 ±1%",
        ),
        "zh-TW" => (
            "扳機調壓",
            "F5 退出",
            ["左圈 · 滑鼠右鍵", "右圈 · 滑鼠左鍵"],
            "滾輪 ±5%",
            "Shift 微調 ±1%",
        ),
        _ => (
            "Trigger pressure",
            "F5  Exit",
            ["Left · RMB", "Right · LMB"],
            "Wheel ±5%",
            "Shift ±1%",
        ),
    };
    let line = |band, left: &str, first, right: &str, last| Row {
        band,
        spans: vec![
            Span {
                column: 0,
                text: left.into(),
                tone: first,
            },
            Span {
                column: COLUMNS,
                text: right.into(),
                tone: last,
            },
        ],
    };
    let mut rows = vec![line(Band::Title, heading, Tone::Heading, exit, Tone::Now)];
    for (i, colour) in [ACCENT_LEFT, ACCENT_RIGHT].into_iter().enumerate() {
        let n = values[i].min(100);
        let length = (u32::from(n) * u32::from(u16::MAX) / 100) as u16;
        rows.push(line(
            Band::Plain,
            labels[i],
            Tone::Text,
            &format!("{n}%"),
            Tone::Rgb(colour),
        ));
        rows.push(Row {
            band: Band::Meter {
                parts: vec![(length, colour)],
                mark: None,
                thick: 6,
            },
            spans: vec![],
        });
    }
    rows.push(line(Band::Plain, coarse, Tone::Dim, fine, Tone::Dim));
    Panel {
        columns: COLUMNS,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::{corner_look, raster_with_grid};

    #[test]
    fn pressure_card_fits_both_rings_in_all_languages_at_desktop_scales() {
        for locale in ["en", "zh-CN", "zh-TW"] {
            for (w, h, scale) in [
                (1280, 720, 0.875),
                (1920, 1080, 1.0),
                (2560, 1440, 1.25),
                (3840, 2160, 1.75),
            ] {
                for levels in [[0, 0], [38, 72], [100, 100]] {
                    let card = panel(levels, locale);
                    assert_eq!(card.rows.len(), 6);
                    let look = corner_look(&card, scale, w, h, 16).unwrap();
                    let (image, layout) = raster_with_grid(&card, look);
                    assert!(image.width < w / 2 && image.height < h / 4);
                    for row in [0, 1, 3, 5] {
                        let text = &layout.spans[row];
                        assert_eq!(text.len(), 2, "{locale} {w} {row}");
                        assert!(text[0].u1 < text[1].u0 && text[1].u1 < 1.0);
                    }
                    for (side, idx) in [2, 4].into_iter().enumerate() {
                        let Band::Meter { parts, .. } = &card.rows[idx].band else {
                            panic!("meter")
                        };
                        assert_eq!(u32::from(parts[0].0), u32::from(levels[side]) * 65535 / 100);
                    }
                }
            }
        }
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    #[ignore = "offline previews; requires PRESSURE_PREVIEW_DIR"]
    fn pressure_preview() {
        let out = std::path::PathBuf::from(std::env::var_os("PRESSURE_PREVIEW_DIR").unwrap());
        for locale in ["en", "zh-CN", "zh-TW"] {
            for (height, scale) in [(720, 0.875), (1080, 1.0), (1440, 1.25), (2160, 1.75)] {
                let card = panel([35, 68], locale);
                let (image, _) = raster_with_grid(
                    &card,
                    corner_look(&card, scale, height * 16 / 9, height, 16).unwrap(),
                );
                let mut ppm = format!("P6\n{} {}\n255\n", image.width, image.height).into_bytes();
                ppm.extend_from_slice(image.pixels.as_flattened());
                std::fs::write(out.join(format!("{locale}-{height}.ppm")), ppm).unwrap();
            }
        }
    }
}
