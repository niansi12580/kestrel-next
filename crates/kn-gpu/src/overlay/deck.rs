//! The eagle, compact counter and telemetry headings. All geometry here is
//! local to the cached RGB picture, never an additional GPU pass.

use super::{
    ACCENT_LEFT, ACCENT_RIGHT, BACKGROUND, BAND_HAIRLINE, Canvas, Look, Row, Tone, fallback_span_mask, font,
    lerp_rgb, tone,
};
use std::sync::LazyLock;

type Rgb = [u8; 3];
const BIRD: (u32, u32) = (144, 120);
const NAME: (u32, u32) = (432, 48);
const SPLIT: usize = (BIRD.0 * BIRD.1 * 4) as usize;
const BYTES: usize = SPLIT + (NAME.0 * NAME.1 * 4) as usize;

// scripts/prepare-overlay-brand.py crops the two sprites from logo-dark.png.
// Decode lazily; a hidden HUD doesn't load an image or touch the filesystem.
static ART: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut rgba = vec![0; BYTES];
    let (data, result) = zlib_rs::decompress_slice(
        &mut rgba,
        include_bytes!("kestrel.rgba.z"),
        zlib_rs::InflateConfig::default(),
    );
    if result != zlib_rs::ReturnCode::Ok || data.len() != BYTES {
        rgba.clear();
    }
    rgba
});

#[derive(Clone, Copy)]
pub(super) enum Art {
    Eagle,
    Wordmark,
}

impl Canvas {
    /// Area filter premultiplied pixels: preserve the narrow white, cyan
    /// and orange feathers at fractional DPI without a dark matte.
    pub(super) fn sprite(&mut self, art: Art, x: u32, y: u32, w: u32, h: u32) {
        if ART.is_empty() || w == 0 || h == 0 {
            return;
        }
        let (bytes, (sw, sh)) = match art {
            Art::Eagle => (&ART[..SPLIT], BIRD),
            Art::Wordmark => (&ART[SPLIT..], NAME),
        };
        let dx = sw as f32 / w as f32;
        let dy = sh as f32 / h as f32;
        let area = dx * dy;
        for j in 0..h.min(self.height.saturating_sub(y)) {
            let (top, bottom) = (j as f32 * dy, (j + 1) as f32 * dy);
            for i in 0..w.min(self.width.saturating_sub(x)) {
                let (left, right) = (i as f32 * dx, (i + 1) as f32 * dx);
                let mut rgba = [0.0f32; 4];
                for sy in top as u32..(bottom.ceil() as u32).min(sh) {
                    let y_cov = bottom.min((sy + 1) as f32) - top.max(sy as f32);
                    for sx in left as u32..(right.ceil() as u32).min(sw) {
                        let coverage = y_cov * (right.min((sx + 1) as f32) - left.max(sx as f32));
                        let k = (4 * (sy * sw + sx)) as usize;
                        for c in 0..4 {
                            rgba[c] += f32::from(bytes[k + c]) * coverage;
                        }
                    }
                }
                if rgba[3] > 0.0 {
                    let at = ((y + j) * self.width + x + i) as usize;
                    let bg = self.pixels[at];
                    let inv = 1.0 - rgba[3] / (area * 255.0);
                    self.pixels[at] =
                        std::array::from_fn(|k| (rgba[k] / area + f32::from(bg[k]) * inv + 0.5) as u8);
                }
            }
        }
    }

    /// Low-cost anti-aliased strokes for the small tab and clock icons.
    pub(super) fn stroke(&mut self, from: [f32; 2], to: [f32; 2], width: f32, color: Rgb) {
        let [x, y] = from;
        let (dx, dy) = (to[0] - x, to[1] - y);
        let len = (dx * dx + dy * dy).max(0.01);
        let r = width * 0.5 + 0.5;
        let x1 = ((x.max(to[0]) + r).ceil() as u32).min(self.width);
        let y1 = ((y.max(to[1]) + r).ceil() as u32).min(self.height);
        for j in (y.min(to[1]) - r) as u32..y1 {
            for i in (x.min(to[0]) - r) as u32..x1 {
                let (a, b) = (i as f32 + 0.5 - x, j as f32 + 0.5 - y);
                let t = ((a * dx + b * dy) / len).clamp(0.0, 1.0);
                let (u, v) = (a - t * dx, b - t * dy);
                let at = (j * self.width + i) as usize;
                self.pixels[at] = lerp_rgb(self.pixels[at], color, r - (u * u + v * v).sqrt());
            }
        }
    }

    /// High-contrast titles with a small flame-coloured cut from the logo.
    pub(super) fn ribbon(&mut self, look: Look, y0: u32, y1: u32) {
        let px = |v| look.px(v);
        let one = px(1).max(1);
        let end = self.width.saturating_sub(one);
        self.fill_horiz_gradient(one, y0, end, y1, [13, 40, 58], [12, 22, 37]);
        let cut = self.width * 3 / 4;
        for y in one..(one + px(3).max(2)).min(y1) {
            let x = cut.saturating_sub(y - one);
            self.fill(one, y, x, y + 1, ACCENT_LEFT);
            self.fill(x + px(4), y, x + px(17), y + 1, ACCENT_RIGHT);
            self.fill(x + px(21), y, end, y + 1, [39, 75, 96]);
        }
        self.fill(one, y1.saturating_sub(one), end, y1, BAND_HAIRLINE);
    }

    /// 20×20 glyphs: display, controls, sliders, story reticle.
    pub(super) fn tab_icon(&mut self, look: Look, tab: usize, x: u32, center: u32, ink: Rgb) {
        let s = look.scale;
        let p = |u: f32, v: f32| [x as f32 + u * s, center as f32 + (v - 10.) * s];
        let w = (1.65 * s).max(1.);
        let mut path = |pts: &[(f32, f32)]| {
            for pair in pts.windows(2) {
                self.stroke(p(pair[0].0, pair[0].1), p(pair[1].0, pair[1].1), w, ink);
            }
        };
        match tab {
            0 => {
                path(&[(2., 3.), (18., 3.), (18., 14.), (2., 14.), (2., 3.)]);
                path(&[(10., 14.), (10., 17.)]);
                path(&[(6., 17.), (14., 17.)]);
            }
            1 => {
                path(&[
                    (4., 5.),
                    (16., 5.),
                    (19., 14.),
                    (17., 16.),
                    (13., 12.),
                    (7., 12.),
                    (3., 16.),
                    (1., 14.),
                    (4., 5.),
                ]);
                path(&[(5., 8.5), (8., 8.5)]);
                path(&[(6.5, 7.), (6.5, 10.)]);
                path(&[(12., 9.), (12.2, 9.)]);
                path(&[(14.5, 7.5), (14.7, 7.5)]);
            }
            3 => {
                for (x, y) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
                    path(&[(10. + 3. * x, 10. + 7. * y), (10. + 7. * x, 10. + 7. * y),
                        (10. + 7. * x, 10. + 3. * y)]);
                }
                path(&[(7., 10.), (13., 10.)]);
                path(&[(10., 7.), (10., 13.)]);
            }
            _ => {
                for (u, v) in [(7., 4.), (13., 10.), (7., 16.)] {
                    path(&[(2., v), (u - 2., v)]);
                    path(&[(u + 2., v), (18., v)]);
                    path(&[(u, v - 1.7), (u, v + 1.7)]);
                }
            }
        }
    }

    /// Decorative switch beside an unambiguous on/off label. The text and
    /// the existing click/keyboard actions remain available.
    pub(super) fn switch(&mut self, look: Look, x: u32, cy: u32, enabled: bool) {
        let px = |v| look.px(v);
        let w = px(30);
        let r = px(8).max(2);
        let inset = px(3).max(1);
        let (bg, fg) = if enabled {
            ([19, 107, 125], [119, 240, 255])
        } else {
            ([45, 62, 81], [161, 180, 199])
        };
        self.round_rect(x, cy.saturating_sub(r), x + w, cy + r, r as f32, bg, None);
        let cx = if enabled { x + w.saturating_sub(r) } else { x + r };
        let dot = r.saturating_sub(inset).max(1);
        self.round_rect(
            cx.saturating_sub(dot),
            cy.saturating_sub(dot),
            cx + dot,
            cy + dot,
            dot as f32,
            fg,
            None,
        );
    }

    /// Numbers and short labels with a fixed center. A four-digit counter
    /// scales inside its reserved width instead of pushing the FPS unit away.
    fn centered(&mut self, text: &str, bounds: [u32; 4], height: u32, weight: i32, ink: Rgb) {
        let [x0, y0, x1, y1] = bounds;
        let available = x1.saturating_sub(x0);
        if available == 0 || y1 <= y0 {
            return;
        }
        let mut h = height.min(y1 - y0).max(1);
        let tc = kn_core::i18n::language() == "zh-TW";
        let mask = |h| {
            font::rasterize_span(text, available + 1, h, weight, tc)
                .unwrap_or_else(|| fallback_span_mask(text, available + 1, h, h as f32 / 20.0))
        };
        let (mut w, mut a) = mask(h);
        while w > available && h > 8 {
            h = (h * 9 / 10).max(8);
            (w, a) = mask(h);
        }
        let x = x0 + available.saturating_sub(w) / 2;
        let y = y0 + (y1 - y0 - h) / 2;
        self.blit_mask(x, y, w, h, &a, ink, x1);
    }

    pub(super) fn compact(&mut self, look: Look, row: &Row, y0: u32, y1: u32) {
        let px = |v| look.px(v);
        let width = self.width;
        self.fill_horiz_gradient(0, y0, width, y1, [13, 43, 61], BACKGROUND);
        self.sprite(Art::Eagle, px(8), y0 + px(7), px(60), px(50));
        let axis = px(76);
        self.fill(
            axis,
            y0 + px(14),
            axis + px(1).max(1),
            y1.saturating_sub(px(14)),
            [45, 81, 103],
        );
        let unit = width.saturating_sub(px(48));
        let text = row.spans.first().map_or("—", |v| &v.text);
        self.centered(text, [axis + px(3), y0, unit, y1], px(43), 700, tone(Tone::Heading));
        self.centered(
            "FPS",
            [unit, y0 + px(9), width.saturating_sub(px(11)), y1],
            px(20),
            700,
            ACCENT_LEFT,
        );
    }

    pub(super) fn brand(&mut self, look: Look, row: &Row, y0: u32, y1: u32) {
        let px = |v| look.px(v);
        self.ribbon(look, y0, y1);
        let cy = (y0 + y1) / 2;
        self.sprite(Art::Eagle, px(12), cy.saturating_sub(px(20)), px(48), px(40));
        self.sprite(Art::Wordmark, px(69), cy.saturating_sub(px(8)), px(153), px(17));
        if let Some(time) = row.spans.first() {
            let end = self.width.saturating_sub(px(12));
            let cx = end.saturating_sub(px(96));
            let r = px(7).max(2);
            let ink = tone(Tone::Dim);
            let w = (1.5 * look.scale).max(1.);
            self.round_rect(
                cx.saturating_sub(r),
                cy.saturating_sub(r),
                cx + r,
                cy + r,
                r as f32,
                [12, 24, 38],
                Some((ink, w)),
            );
            let c = [cx as f32, cy as f32];
            self.stroke(c, [c[0], c[1] - 3. * look.scale], w, ink);
            self.stroke(c, [c[0] + 3. * look.scale, c[1] + look.scale], w, ink);
            self.centered(&time.text, [cx + px(12), y0, end, y1], px(19), 600, tone(Tone::Text));
        }
    }

    pub(super) fn rates(&mut self, look: Look, row: &Row, y0: u32, y1: u32) {
        let px = |v| look.px(v);
        let count = (row.spans.len() / 2).max(1) as u32;
        let pad = px(7);
        let size = self.width.saturating_sub(2 * pad);
        for (i, group) in row.spans.chunks_exact(2).enumerate() {
            let x0 = pad + size * i as u32 / count;
            let x1 = pad + size * (i as u32 + 1) / count;
            if i > 0 {
                self.fill(
                    x0,
                    y0 + px(13),
                    x0 + px(1).max(1),
                    y1.saturating_sub(px(10)),
                    BAND_HAIRLINE,
                );
            }
            let mid = y0 + px(44);
            let value = if i == 0 { ACCENT_LEFT } else { tone(Tone::Heading) };
            self.centered(&group[0].text, [x0 + px(2), y0 + px(2), x1, mid], px(38), 700, value);
            self.centered(
                &group[1].text,
                [x0 + px(2), mid, x1, y1.saturating_sub(px(3))],
                px(17),
                500,
                tone(Tone::Dim),
            );
        }
    }

    pub(super) fn graph(&mut self, look: Look, bars: &[(u8, Tone)], y0: u32, y1: u32) {
        let px = |v| look.px(v);
        let x0 = px(look.margin);
        let x1 = self.width.saturating_sub(x0);
        let one = px(1).max(1);
        if x1 <= x0 + 2 * one || y1 <= y0 + 4 * one || y1 > self.height {
            return;
        }
        self.fill(x0, y0, x1, y1, [9, 24, 36]);
        for line in 1..=3 {
            let y = y0 + (y1 - y0) * line / 4;
            for x in (x0..x1).step_by(px(8).max(2) as usize) {
                self.fill(x, y, (x + px(4)).min(x1), y + one, [24, 46, 63]);
            }
        }
        let bottom = y1 - one;
        let stride = (2. * look.scale).max(1.);
        let limit = (((x1 - x0 - one * 2) as f32 / stride).floor() as usize).min(bars.len());
        let mut prev: Option<[f32; 2]> = None;
        for (i, &(v, t)) in bars[bars.len() - limit..].iter().enumerate() {
            let x = (x1 - one) as f32 - (limit - i) as f32 * stride;
            let y = bottom as f32 - (bottom - y0 - one) as f32 * f32::from(v) / 255.;
            let ink = if t == Tone::Fixed { ACCENT_RIGHT } else { ACCENT_LEFT };
            if let Some([lx, ly]) = prev {
                let shade = lerp_rgb([9, 24, 36], ink, 0.30);
                for column in lx.round() as u32..x.round() as u32 {
                    let surface = ly + (y - ly) * ((column as f32 + 0.5 - lx) / stride).clamp(0., 1.);
                    for h in surface.ceil() as u32..bottom {
                        let f = (h as f32 - surface) / (bottom as f32 - surface).max(1.);
                        self.pixels[(h * self.width + column) as usize] = lerp_rgb(shade, [9, 24, 36], f);
                    }
                }
                self.stroke([lx, ly], [x, y], (1.65 * look.scale).max(1.), ink);
            }
            prev = Some([x, y]);
        }

        if let Some(last) = prev {
            self.stroke(last, last, 4.0 * look.scale, [222, 251, 255]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_contains_both_cropped_sprites() {
        assert_eq!(ART.len(), BYTES);
        for image in [&ART[..SPLIT], &ART[SPLIT..]] {
            assert!(image.chunks_exact(4).any(|p| p[1] > 150 && p[2] > 190 && p[0] < 100));
            assert!(image.chunks_exact(4).any(|p| p[0] > 200 && p[1] < 170 && p[2] < 90));
        }
    }
}
