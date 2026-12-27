// Kestrel Native Lab: hit map belongs to the raster that is actually visible.
// Keep the explicit option id, not just a list position (filtering, tabs,
// language changes and a live capabilities refresh can all rearrange rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnTrack {
    pub tab: usize,
    pub row: usize,
    pub option: usize,
    pub count: usize,
    pub index: usize,
    pub left: u32,
    pub right: u32,
}

impl KnTrack {
    pub fn value_at(self, x: u32) -> usize {
        let span = u64::from(self.right.saturating_sub(self.left)).max(1);
        let dx = u64::from(x.saturating_sub(self.left)).min(span);
        ((dx * self.count.saturating_sub(1) as u64 + span / 2) / span) as usize
    }
}

impl Hits {
    fn kn_at(&self, point: (u32, u32)) -> Option<KnTrack> {
        // Hovering or hitting a popup must never set a row behind it.
        if self.menu.is_some() || self.typing || !self.answers.is_empty() {
            return None;
        }
        let Hit::Row {
            row,
            back: false,
            tag: false,
        } = self.hit(point)?
        else {
            return None;
        };
        let client = (
            point.0.checked_sub(self.at.0)?,
            point.1.checked_sub(self.at.1)?,
        );
        let &(option, count, _, rect) = self
            .kn_tracks
            .iter()
            .find(|(_, _, r, t)| *r == row && inside(*t, client))?;
        let mut track = KnTrack {
            tab: self.list.0,
            row,
            option,
            count,
            index: 0,
            left: self.at.0 + rect[0],
            right: self.at.0 + rect[2] - 1,
        };
        track.index = track.value_at(point.0);
        Some(track)
    }
}

pub fn kn_at(point: (u32, u32)) -> Option<KnTrack> {
    LAST.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .kn_at(point)
}

pub fn kn_same(track: KnTrack) -> bool {
    LAST.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|h| {
            h.list.0 == track.tab
                && h.menu.is_none()
                && !h.typing
                && h.answers.is_empty()
                && h.kn_tracks.iter().any(|&(option, count, row, r)| {
                    (row, option, count, h.at.0 + r[0], h.at.0 + r[2] - 1)
                        == (
                            track.row,
                            track.option,
                            track.count,
                            track.left,
                            track.right,
                        )
                })
        })
}

// The same premultiplied eagle as the F9 counter; scale in menu pixels.
fn kn_emblem(pixels: &mut [[u8; 4]], width: u32, height: u32, k: f32) {
    let src = include_bytes!("kn-eagle.rgba");
    let (x, y) = ((21.0 * k).round() as usize, (20.0 * k).round() as usize);
    let (w, h) = (
        (55.2 * k).round().max(1.0) as usize,
        (46.0 * k).round().max(1.0) as usize,
    );
    if x + w > width as usize
        || y + h > height as usize
        || pixels.len() != width as usize * height as usize
    {
        return;
    }
    for j in 0..h {
        for i in 0..w {
            let mut rgba = [0u32; 4];
            let mut area = 0;
            for sy in j * 120 / h..((j + 1) * 120).div_ceil(h) {
                for sx in i * 144 / w..((i + 1) * 144).div_ceil(w) {
                    for c in 0..4 {
                        rgba[c] += src[4 * (sy * 144 + sx) + c] as u32;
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

#[cfg(test)]
mod kn_lab_tracks {
    use super::*;
    #[test]
    fn all_levels_reachable_and_clamped() {
        for count in [2usize, 3, 4, 7, 11, 31, 64] {
            let t = KnTrack {
                tab: 1,
                row: 3,
                option: 42,
                count,
                index: 0,
                left: 140,
                right: 380,
            };
            let values = (0..=512).map(|x| t.value_at(x)).collect::<Vec<_>>();
            assert_eq!(values[0], 0);
            assert_eq!(values[512], count - 1);
            assert!(values.windows(2).all(|w| w[0] <= w[1] && w[1] <= w[0] + 1));
            for n in 0..count {
                assert!(values.contains(&n));
            }
        }
    }
    #[test]
    fn a_popup_a_switch_and_an_arrow_own_their_clicks() {
        let mut h = Hits {
            at: (100, 17),
            output: (1280, 720),
            list: (2, 0, 6, 6),
            ..Hits::default()
        };
        h.rows.push((4, [0, 40, 480, 84], Some((415, 440)), None));
        h.kn_tracks.push((37, 7, 4, [200, 48, 411, 74]));
        assert_eq!(h.kn_at((300, 65)).unwrap().index, 0);
        assert_eq!(h.kn_at((405, 70)).unwrap().index, 3);
        assert_eq!(h.kn_at((510, 90)).unwrap().index, 6);
        assert!(h.kn_at((515, 70)).is_none() && h.kn_at((302, 91)).is_none());
        h.typing = true;
        assert!(h.kn_at((405, 70)).is_none());
        h.typing = false;
        h.answers.push((false, [12, 24, 50, 52]));
        assert!(h.kn_at((405, 70)).is_none());
    }
}
