//! Overlay typography: whole-string 2x supersampled Windows GDI rasterisation
//! using modern proportional UI fonts (`Microsoft YaHei UI` / `Microsoft
//! JhengHei UI` / `Segoe UI`), with a smoothed 5x9 ASCII bitmap fallback for
//! non-Windows targets and unit tests.

/// Glyphs from 0x20 (space) to 0x7E (tilde).
const GLYPHS: [&str; 95] = [
    "...../...../...../...../...../...../...../...../.....", // space
    "..#../..#../..#../..#../..#../...../..#../...../.....", // !
    ".#.#./.#.#./...../...../...../...../...../...../.....", // "
    ".#.#./.#.#./#####/.#.#./#####/.#.#./.#.#./...../.....", // #
    "..#../.####/#.#../.###./..#.#/####./..#../...../.....", // $
    "##.../##..#/...#./..#../.#.../#..##/...##/...../.....", // %
    ".##../#..#./#.#../.#.../#.#.#/#..#./.##.#/...../.....", // &
    "..#../..#../...../...../...../...../...../...../.....", // '
    "...#./..#../.#.../.#.../.#.../..#../...#./...../.....", // (
    ".#.../..#../...#./...#./...#./..#../.#.../...../.....", // )
    "...../..#../#.#.#/.###./#.#.#/..#../...../...../.....", // *
    "...../..#../..#../#####/..#../..#../...../...../.....", // +
    "...../...../...../...../...../..#../..#../.#.../.....", // ,
    "...../...../...../#####/...../...../...../...../.....", // -
    "...../...../...../...../...../...../..#../...../.....", // .
    "...../....#/...#./..#../.#.../#..../...../...../.....", // /
    ".###./#...#/#..##/#.#.#/##..#/#...#/.###./...../.....", // 0
    "..#../.##../..#../..#../..#../..#../.###./...../.....", // 1
    ".###./#...#/....#/...#./..#../.#.../#####/...../.....", // 2
    "#####/...#./..#../...#./....#/#...#/.###./...../.....", // 3
    "...#./..##./.#.#./#..#./#####/...#./...#./...../.....", // 4
    "#####/#..../####./....#/....#/#...#/.###./...../.....", // 5
    "..##./.#.../#..../####./#...#/#...#/.###./...../.....", // 6
    "#####/....#/...#./..#../.#.../.#.../.#.../...../.....", // 7
    ".###./#...#/#...#/.###./#...#/#...#/.###./...../.....", // 8
    ".###./#...#/#...#/.####/....#/...#./.##../...../.....", // 9
    "...../...../..#../...../...../..#../...../...../.....", // :
    "...../...../..#../...../...../..#../.#.../...../.....", // ;
    "...#./..#../.#.../#..../.#.../..#../...#./...../.....", // <
    "...../...../#####/...../#####/...../...../...../.....", // =
    ".#.../..#../...#./....#/...#./..#../.#.../...../.....", // >
    ".###./#...#/....#/...#./..#../...../..#../...../.....", // ?
    ".###./#...#/....#/.##.#/#.#.#/#.#.#/.###./...../.....", // @
    ".###./#...#/#...#/#####/#...#/#...#/#...#/...../.....", // A
    "####./#...#/#...#/####./#...#/#...#/####./...../.....", // B
    ".###./#...#/#..../#..../#..../#...#/.###./...../.....", // C
    "###../#..#./#...#/#...#/#...#/#..#./###../...../.....", // D
    "#####/#..../#..../####./#..../#..../#####/...../.....", // E
    "#####/#..../#..../####./#..../#..../#..../...../.....", // F
    ".###./#...#/#..../#.###/#...#/#...#/.####/...../.....", // G
    "#...#/#...#/#...#/#####/#...#/#...#/#...#/...../.....", // H
    ".###./..#../..#../..#../..#../..#../.###./...../.....", // I
    "..###/...#./...#./...#./...#./#..#./.##../...../.....", // J
    "#...#/#..#./#.#../##.../#.#../#..#./#...#/...../.....", // K
    "#..../#..../#..../#..../#..../#..../#####/...../.....", // L
    "#...#/##.##/#.#.#/#.#.#/#...#/#...#/#...#/...../.....", // M
    "#...#/#...#/##..#/#.#.#/#..##/#...#/#...#/...../.....", // N
    ".###./#...#/#...#/#...#/#...#/#...#/.###./...../.....", // O
    "####./#...#/#...#/####./#..../#..../#..../...../.....", // P
    ".###./#...#/#...#/#...#/#.#.#/#..#./.##.#/...../.....", // Q
    "####./#...#/#...#/####./#.#../#..#./#...#/...../.....", // R
    ".####/#..../#..../.###./....#/....#/####./...../.....", // S
    "#####/..#../..#../..#../..#../..#../..#../...../.....", // T
    "#...#/#...#/#...#/#...#/#...#/#...#/.###./...../.....", // U
    "#...#/#...#/#...#/#...#/#...#/.#.#./..#../...../.....", // V
    "#...#/#...#/#...#/#.#.#/#.#.#/#.#.#/.#.#./...../.....", // W
    "#...#/#...#/.#.#./..#../.#.#./#...#/#...#/...../.....", // X
    "#...#/#...#/#...#/.#.#./..#../..#../..#../...../.....", // Y
    "#####/....#/...#./..#../.#.../#..../#####/...../.....", // Z
    ".###./.#.../.#.../.#.../.#.../.#.../.###./...../.....", // [
    "...../#..../.#.../..#../...#./....#/...../...../.....", // backslash
    ".###./...#./...#./...#./...#./...#./.###./...../.....", // ]
    "..#../.#.#./#...#/...../...../...../...../...../.....", // ^
    "...../...../...../...../...../...../#####/...../.....", // _
    ".#.../..#../...../...../...../...../...../...../.....", // `
    "...../...../.###./....#/.####/#...#/.####/...../.....", // a
    "#..../#..../#.##./##..#/#...#/#...#/####./...../.....", // b
    "...../...../.###./#..../#..../#...#/.###./...../.....", // c
    "....#/....#/.##.#/#..##/#...#/#...#/.####/...../.....", // d
    "...../...../.###./#...#/#####/#..../.###./...../.....", // e
    "..##./.#..#/.#.../###../.#.../.#.../.#.../...../.....", // f
    "...../...../.####/#...#/#...#/#...#/.####/....#/.###.", // g
    "#..../#..../#.##./##..#/#...#/#...#/#...#/...../.....", // h
    "..#../...../.##../..#../..#../..#../.###./...../.....", // i
    "...#./...../..##./...#./...#./...#./...#./#..#./.##..", // j
    "#..../#..../#..#./#.#../##.../#.#../#..#./...../.....", // k
    ".##../..#../..#../..#../..#../..#../.###./...../.....", // l
    "...../...../##.#./#.#.#/#.#.#/#.#.#/#.#.#/...../.....", // m
    "...../...../#.##./##..#/#...#/#...#/#...#/...../.....", // n
    "...../...../.###./#...#/#...#/#...#/.###./...../.....", // o
    "...../...../####./#...#/#...#/#...#/####./#..../#....", // p
    "...../...../.####/#...#/#...#/#...#/.####/....#/....#", // q
    "...../...../#.##./##..#/#..../#..../#..../...../.....", // r
    "...../...../.###./#..../.###./....#/####./...../.....", // s
    ".#.../.#.../###../.#.../.#.../.#..#/..##./...../.....", // t
    "...../...../#...#/#...#/#...#/#..##/.##.#/...../.....", // u
    "...../...../#...#/#...#/#...#/.#.#./..#../...../.....", // v
    "...../...../#...#/#...#/#.#.#/#.#.#/.#.#./...../.....", // w
    "...../...../#...#/.#.#./..#../.#.#./#...#/...../.....", // x
    "...../...../#...#/#...#/#...#/#...#/.####/....#/.###.", // y
    "...../...../#####/...#./..#../.#.../#####/...../.....", // z
    "...#./..#../..#../.#.../..#../..#../...#./...../.....", // {
    "..#../..#../..#../..#../..#../..#../..#../...../.....", // |
    ".#.../..#../..#../...#./..#../..#../.#.../...../.....", // }
    "...../...../.#.../#.#.#/...#./...../...../...../.....", // ~
];

/// Fallback bitmap glyph size before Scale2x smoothing.
pub(crate) const WIDTH: usize = 5;
pub(crate) const HEIGHT: usize = 9;

/// The glyph of `c` as rows of bits (bit 4 the left column), a box for
/// what the fallback bitmap font does not have.
fn rows(c: char) -> [u8; HEIGHT] {
    let code = c as u32;
    if !(0x20..0x7F).contains(&code) {
        return [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F, 0, 0];
    }
    let mut out = [0u8; HEIGHT];
    for (row, text) in GLYPHS[(code - 0x20) as usize]
        .split('/')
        .enumerate()
        .take(HEIGHT)
    {
        out[row] = text
            .bytes()
            .fold(0, |bits, b| (bits << 1) | u8::from(b == b'#'));
    }
    out
}

/// Fallback glyph of `c` smoothed to twice its size (`2 * HEIGHT` rows of
/// `2 * WIDTH` pixels, true where set).
pub(crate) fn glyph(c: char) -> [[bool; 2 * WIDTH]; 2 * HEIGHT] {
    let rows = rows(c);
    let at = |x: isize, y: isize| {
        (0..WIDTH as isize).contains(&x)
            && (0..HEIGHT as isize).contains(&y)
            && rows[y as usize] >> (WIDTH as isize - 1 - x) & 1 != 0
    };
    let mut out = [[false; 2 * WIDTH]; 2 * HEIGHT];
    for y in 0..HEIGHT as isize {
        for x in 0..WIDTH as isize {
            let p = at(x, y);
            let (up, left, right, down) = (at(x, y - 1), at(x - 1, y), at(x + 1, y), at(x, y + 1));
            let e0 = if left == up && left != down && up != right {
                up
            } else {
                p
            };
            let e1 = if up == right && up != left && right != down {
                right
            } else {
                p
            };
            let e2 = if down == left && down != right && left != up {
                left
            } else {
                p
            };
            let e3 = if right == down && right != up && down != left {
                down
            } else {
                p
            };
            let (ox, oy) = (2 * x as usize, 2 * y as usize);
            out[oy][ox] = e0;
            out[oy][ox + 1] = e1;
            out[oy + 1][ox] = e2;
            out[oy + 1][ox + 1] = e3;
        }
    }
    out
}

/// Rasterises a whole text span into an 8-bit coverage mask (`0..=255`) of
/// height `height_px` and tight width `out_w <= max_width_px`, using 2x
/// supersampled Windows GDI rendering. Returns `Some((out_w, alpha))` on
/// Windows, or `None` on non-Windows targets / GDI failure.
pub(super) fn rasterize_span(
    text: &str,
    max_width_px: u32,
    height_px: u32,
    weight: i32,
    traditional_cjk: bool,
) -> Option<(u32, Vec<u8>)> {
    #[cfg(windows)]
    {
        windows_gdi::rasterize_span(text, max_width_px, height_px, weight, traditional_cjk)
    }
    #[cfg(not(windows))]
    {
        let _ = (text, max_width_px, height_px, weight, traditional_cjk);
        None
    }
}

#[cfg(windows)]
mod windows_gdi {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    #[repr(C)]
    struct GdiSize {
        cx: i32,
        cy: i32,
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateDIBSection(
            hdc: *mut c_void,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut c_void,
            section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
        fn DeleteObject(object: *mut c_void) -> i32;
        #[allow(clippy::too_many_arguments)]
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strikeout: u32,
            charset: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch_and_family: u32,
            face: *const u16,
        ) -> *mut c_void;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
        fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
        fn GetTextFaceW(hdc: *mut c_void, count: i32, face: *mut u16) -> i32;
        fn GdiFlush() -> i32;
    }

    const TRANSPARENT: i32 = 1;
    const ANTIALIASED_QUALITY: u32 = 4;
    const FW_NORMAL: i32 = 400;

    fn matches_face(asked: &str, got: &str) -> bool {
        if got.eq_ignore_ascii_case(asked) {
            return true;
        }
        match asked {
            "Microsoft YaHei UI" => got == "微软雅黑 UI",
            "Microsoft YaHei" => got == "微软雅黑",
            "Microsoft JhengHei UI" => got == "微軟正黑體 UI",
            "Microsoft JhengHei" => got == "微軟正黑體",
            _ => false,
        }
    }

    fn installed(families: &[&str]) -> Vec<u16> {
        let wide = |name: &str| name.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: self-owned DC and font objects, deleted before returning.
        let found = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return wide(families[0]);
            }
            let found = families.iter().copied().find(|family| {
                let asked = wide(family);
                let font = CreateFontW(-16, 0, 0, 0, FW_NORMAL, 0, 0, 0, 1, 0, 0, 0, 0, asked.as_ptr());
                if font.is_null() {
                    return false;
                }
                let old = SelectObject(dc, font);
                if old.is_null() {
                    DeleteObject(font);
                    return false;
                }
                let mut got = [0u16; 64];
                let len = GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
                SelectObject(dc, old);
                DeleteObject(font);
                let len = usize::try_from(len).unwrap_or(0).min(got.len());
                let got = String::from_utf16_lossy(&got[..len]);
                matches_face(family, got.trim_end_matches('\0'))
            });
            DeleteDC(dc);
            found
        };
        wide(found.unwrap_or(families[0]))
    }

    fn face_for(traditional_cjk: bool) -> &'static [u16] {
        static UI_SC: OnceLock<Vec<u16>> = OnceLock::new();
        static UI_TC: OnceLock<Vec<u16>> = OnceLock::new();
        if traditional_cjk {
            UI_TC.get_or_init(|| {
                installed(&[
                    "Microsoft JhengHei UI",
                    "Microsoft JhengHei",
                    "Microsoft YaHei UI",
                    "Segoe UI",
                ])
            })
        } else {
            UI_SC.get_or_init(|| installed(&["Microsoft YaHei UI", "Microsoft YaHei", "Segoe UI"]))
        }
    }

    type SpanCacheKey = (String, u32, u32, i32, bool);

    pub(super) fn rasterize_span(
        text: &str,
        max_width_px: u32,
        height_px: u32,
        weight: i32,
        traditional_cjk: bool,
    ) -> Option<(u32, Vec<u8>)> {
        if max_width_px == 0 || height_px == 0 {
            return None;
        }
        if text.is_empty() {
            return Some((0, Vec::new()));
        }

        static CACHE: OnceLock<Mutex<HashMap<SpanCacheKey, (u32, Vec<u8>)>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let key = (text.to_owned(), max_width_px, height_px, weight, traditional_cjk);
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(hit.clone());
        }

        let utf16: Vec<u16> = text.encode_utf16().collect();
        let count = i32::try_from(utf16.len()).ok()?;
        static FIGURES: OnceLock<Vec<u16>> = OnceLock::new();
        static LATIN: OnceLock<Vec<u16>> = OnceLock::new();
        let face = if weight >= 700 && (text == "FPS" || text.bytes().all(|c| c.is_ascii_digit() || c == b'.')) {
            FIGURES.get_or_init(|| installed(&["Bahnschrift", "Segoe UI"]))
        } else if text.is_ascii() {
            LATIN.get_or_init(|| installed(&["Segoe UI"]))
        } else {
            face_for(traditional_cjk)
        };

        let ss_h = height_px.saturating_mul(2).max(2);
        let font_px = (((ss_h as f32) * 0.84).round() as i32).max(8);

        let out_w: u32;
        let mut alpha = Vec::new();

        // SAFETY: DC, font, and DIB section are owned by this call and released before returning.
        let ok = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let font = CreateFontW(
                -font_px,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                ANTIALIASED_QUALITY,
                0,
                face.as_ptr(),
            );
            if font.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old_font = SelectObject(dc, font);

            let mut extent = GdiSize { cx: 0, cy: 0 };
            if GetTextExtentPoint32W(dc, utf16.as_ptr(), count, &mut extent) == 0 {
                SelectObject(dc, old_font);
                DeleteObject(font);
                DeleteDC(dc);
                return None;
            }

            let ext_cx = u32::try_from(extent.cx.max(0)).unwrap_or(0);
            let ss_w = (ext_cx + 4).min(max_width_px.saturating_mul(2)).max(2);
            out_w = (ss_w + 1) / 2;

            let info = BitmapInfo {
                header: BitmapInfoHeader {
                    size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                    width: ss_w as i32,
                    height: -(ss_h as i32),
                    planes: 1,
                    bit_count: 32,
                    compression: 0,
                    size_image: 0,
                    x_pels_per_meter: 0,
                    y_pels_per_meter: 0,
                    clr_used: 0,
                    clr_important: 0,
                },
                colors: [0],
            };

            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &info, 0, &mut bits_ptr, std::ptr::null_mut(), 0);
            if bmp.is_null() || bits_ptr.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                SelectObject(dc, old_font);
                DeleteObject(font);
                DeleteDC(dc);
                return None;
            }
            let old_bmp = SelectObject(dc, bmp);

            let total_ss = (ss_w as usize) * (ss_h as usize);
            std::ptr::write_bytes(bits_ptr.cast::<u32>(), 0, total_ss);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, 0x00FF_FFFF);

            let y = (ss_h as i32 - extent.cy) / 2;
            TextOutW(dc, 1, y, utf16.as_ptr(), count);
            GdiFlush();

            let raw = std::slice::from_raw_parts(bits_ptr.cast::<u32>(), total_ss);
            let lum = |pixel: u32| -> u32 {
                let r = (pixel >> 16) & 0xFF;
                let g = (pixel >> 8) & 0xFF;
                let b = pixel & 0xFF;
                (r + 2 * g + b + 2) / 4
            };

            let stride = ss_w as usize;
            let out_w_usize = out_w as usize;
            let out_h_usize = height_px as usize;
            alpha.reserve(out_w_usize * out_h_usize);

            for oy in 0..out_h_usize {
                let r0 = &raw[(oy * 2) * stride..(oy * 2 + 1) * stride];
                let r1 = &raw[(oy * 2 + 1) * stride..(oy * 2 + 2) * stride];
                for ox in 0..out_w_usize {
                    let sx0 = ox * 2;
                    let sx1 = sx0 + 1;
                    let p00 = lum(r0[sx0]);
                    let p01 = if sx1 < stride { lum(r0[sx1]) } else { 0 };
                    let p10 = lum(r1[sx0]);
                    let p11 = if sx1 < stride { lum(r1[sx1]) } else { 0 };
                    alpha.push(((p00 + p01 + p10 + p11 + 2) / 4) as u8);
                }
            }

            SelectObject(dc, old_bmp);
            DeleteObject(bmp);
            SelectObject(dc, old_font);
            DeleteObject(font);
            DeleteDC(dc);
            true
        };

        if !ok {
            return None;
        }

        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= 2048 {
            guard.clear();
        }
        guard.insert(key, (out_w, alpha.clone()));
        Some((out_w, alpha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_glyph_has_expected_dimensions_and_ink() {
        let g = glyph('A');
        assert_eq!(g.len(), 2 * HEIGHT);
        assert_eq!(g[0].len(), 2 * WIDTH);
        assert!(g.iter().flatten().any(|&on| on));
    }

    #[cfg(windows)]
    #[test]
    fn supersampled_span_renders_latin_arrows_and_cjk() {
        let empty = rasterize_span("", 200, 20, 400, false).expect("empty span");
        assert_eq!(empty, (0, Vec::new()));

        let (w, mask) =
            rasterize_span("↑↓←→ 着色器 60 FPS", 400, 20, 600, false).expect("GDI span");
        assert!(w > 0 && w <= 400);
        assert_eq!(mask.len(), (w * 20) as usize);
        assert!(mask.iter().any(|&a| a > 0));
    }
}
