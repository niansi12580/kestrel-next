// Kestrel-Next HUD / GPL-3.0-or-later. First view: one real or measured output rate.
// Source is the project's own premultiplied eagle, not another renderer pass.
impl Said {
    pub(super) fn kestrel(frame: Option<f32>, shown: Option<u32>) -> Said {
        match shown.filter(|v| *v != 0) {
            Some(n) => Said {
                words: vec![(n.to_string(), Kind::Shown), ("FPS".into(), Kind::Label)],
            },
            None => Said::of(
                frame.filter(|m| m.is_finite() && *m > 0.0),
                None,
                None,
                false,
            ),
        }
    }
}

impl Laid {
    fn eagle(&mut self) {
        // Already cropped and premultiplied by Kestrel. Box-filter instead of
        // taking just the center: narrow white feathers survive even at 720p.
        let src = include_bytes!("kn-eagle.rgba");
        const W: usize = 144;
        const H: usize = 120;
        const _: () = assert!(include_bytes!("kn-eagle.rgba").len() == W * H * 4);
        let [w, h] = self.size.map(|v| v as usize);
        let th = h * 4 / 5;
        let tw = th * W / H;
        let (dx, dy) = (h / 6, (h - th) / 2);
        if tw == 0 || th == 0 || tw + dx > w {
            return;
        }
        for y in 0..th {
            for x in 0..tw {
                let mut sum = [0u32; 4];
                let mut n = 0u32;
                for j in (y * H / th)..((y + 1) * H).div_ceil(th) {
                    for i in (x * W / tw)..((x + 1) * W).div_ceil(tw) {
                        let a = 4 * (j * W + i);
                        for c in 0..4 {
                            sum[c] += u32::from(src[a + c]);
                        }
                        n += 1;
                    }
                }
                self.texels[(y + dy) * w + x + dx] = sum.map(|v| ((v + n / 2) / n) as u8);
            }
        }
    }
}

#[cfg(test)]
mod kn_lab_overlay {
    use super::*;
    #[test]
    fn one_measured_counter_only() {
        let words = |s: Said| {
            s.words
                .into_iter()
                .map(|w| w.0)
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(words(Said::kestrel(Some(25.0), Some(77))), "77 FPS");
        assert_eq!(words(Said::kestrel(Some(25.0), None)), "40 FPS");
        assert_eq!(words(Said::kestrel(Some(25.0), Some(0))), "40 FPS");
        assert_eq!(words(Said::kestrel(None, None)), "- FPS");
        assert_eq!(words(Said::kestrel(Some(f32::NAN), None)), "- FPS");
    }
    #[test]
    fn compact_has_eagle_and_matches_dpi() {
        let mut pen = Pen::new().unwrap();
        for h in [720u32, 1080, 1440, 2160] {
            let ([w, y], pixels) = Said::kestrel(Some(25.0), Some(78)).paint(
                &mut pen,
                h,
                1.0,
                0.67,
                &[[8, 20, 32]; 4],
            );
            assert_eq!(pixels.len(), (w * y) as usize);
            assert!(w > y * 2 && w < h / 2 && pixels[0] >> 24 > 0);
            let mut bird = 0;
            let mut text = 0;
            for (i, v) in pixels.iter().enumerate() {
                if *v >> 24 > 245 {
                    if i % (w as usize) < y as usize {
                        bird += 1;
                    } else {
                        text += 1;
                    }
                }
            }
            assert!(
                bird > 10 && text > 10,
                "icon {bird}, counter {text} at {h}p"
            );
            if let Some(dir) = std::env::var_os("KN_LAB_PREVIEW_DIR") {
                let path = std::path::PathBuf::from(dir).join(format!("f9-{h}-{w}x{y}.bgra"));
                let bytes = pixels
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<u8>>();
                std::fs::write(path, bytes).unwrap();
            }
        }
    }
}
