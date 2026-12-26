//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`kn_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in the top left corner, and the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, and the optional trigger
//! pressure card at top right, each shown and hidden independently.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is opaque. It is drawn into pixels on the processor once per
//! change of its content, into an upload buffer of its own, and each
//! present while it shows copies that buffer into the back buffer
//! (`CopyTextureRegion`). AMD's swap chain composites the same prepared
//! panels over both the real and the interpolated frame. With none shown,
//! the present reads one flag and nothing else is done.

mod deck;
mod font;
pub mod perf;
mod pressure;
mod slider;

pub use slider::{Scale, Slider};

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The visual style and colour of a span of text (and optional pill/keycap chip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A real two-state setting, not a multi-choice setting currently at "off".
    Switch(bool),
    /// Graphic with its own hit extent, alongside a separate value caption.
    Slider(Slider),
    /// A muted source label, or a reset button for an explicit override.
    Original { reset: bool },
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
    /// Active page tab pill in the title bar.
    TabActive,
    /// Inactive page tab pill in the title bar.
    TabInactive,
    /// Status pill for immediate live changes.
    BadgeNow,
    /// Status pill for changes requiring restart.
    BadgeLater,
    /// Status pill for environment-locked settings.
    BadgeFixed,
    /// Highlighted pill while editing a setting value.
    ValueEdit,
    /// 3D tactile keycap chip for input hints.
    KeyCap,
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// Settings column headings and the visible slice of the scrolling list.
    Subhead { first: usize, visible: usize, total: usize },
    /// The row the cursor is on.
    Selected,
    /// A thin row with a horizontal divider line across.
    Rule,
    /// Elevated bottom key-hint bar.
    Footer,
    /// A frame-time graph across the row, oldest bar first, the newest against
    /// the right margin: each bar's height (255 the row's) and colour.
    /// Its spans are not drawn.
    Bars(Vec<(u8, Tone)>),
    /// F9's one-number view, or the full view's wordmark + session time.
    Compact,
    Brand,
    /// Pairs of values and captions (output, native and frame time).
    Head,
    /// Contextual help and the selected setting's status.
    Help,
    /// A rounded progress / memory bar across the row, `thick` pixels high
    /// before scaling: a dark track, the parts laid on it from the left
    /// (each's length in 65,535ths of the track, and its colour), and a
    /// light mark at `mark` (the same scale). Its spans are not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// Normalized horizontal bounds (`0.0..=1.0` across the panel's width) of one
/// drawn span within a [`PanelGrid`] row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpanHit {
    pub column: u16,
    pub tone: Tone,
    /// Left edge of the span (including any pill/keycap padding), normalized to `0.0..=1.0` of panel width.
    pub u0: f32,
    /// Right edge of the span (including any pill/keycap padding), normalized to `0.0..=1.0` of panel width.
    pub u1: f32,
}

/// Normalized hit-testing geometry of a [`Panel`], matching [`raster`].
#[derive(Debug, Clone, PartialEq)]
pub struct PanelGrid {
    pub columns: u16,
    /// Unscaled `(width, height)` of the panel at scale 1.
    pub base_size: (u32, u32),
    /// Left/right margin as a fraction of the panel's width (`0.0..0.5`).
    pub margin_u: f32,
    /// Width of one grid column as a fraction of the panel's width.
    pub col_w_u: f32,
    /// Top and bottom edges of each row in `Panel::rows`, normalized to `0.0..=1.0` of panel height.
    pub rows: Vec<(f32, f32)>,
    /// Exact rasterized horizontal bounds of each visible span in each row.
    pub spans: Vec<Vec<SpanHit>>,
}

impl PanelGrid {
    /// Row index in `Panel::rows` containing normalized panel Y `v` (`0.0..=1.0`).
    pub fn row_at(&self, v: f32) -> Option<usize> {
        self.rows.iter().position(|&(y0, y1)| v >= y0 && v < y1)
    }

    /// Span `(index_in_row_spans, SpanHit)` in `row` containing normalized panel X `u` (`0.0..=1.0`).
    pub fn span_at(&self, row: usize, u: f32) -> Option<(usize, SpanHit)> {
        let spans = self.spans.get(row)?;
        spans
            .iter()
            .copied()
            .enumerate()
            .find(|&(_, s)| u >= s.u0 && u <= s.u1)
    }
}

/// Last presented [`Place::Middle`] panel placement in normalized (`0.0..=1.0`)
/// output coordinates, for mouse hit-testing (`kn_hle::settings`).
#[derive(Debug, Clone, PartialEq)]
pub struct MiddleLayout {
    /// `[x0, y0, x1, y1]` of the middle panel within the output back buffer (`0.0..=1.0`).
    pub rect: [f32; 4],
    pub grid: PanelGrid,
}

impl MiddleLayout {
    /// Converts normalized client/output coordinates `(nx, ny)` (`0.0..=1.0`)
    /// into normalized panel-local coordinates `(u, v)` (`0.0..=1.0`), or
    /// `None` if `(nx, ny)` lies outside the middle panel.
    pub fn panel_uv(&self, nx: f32, ny: f32) -> Option<(f32, f32)> {
        let [x0, y0, x1, y1] = self.rect;
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0.0 || h <= 0.0 || nx < x0 || nx > x1 || ny < y0 || ny > y1 {
            return None;
        }
        Some((((nx - x0) / w).clamp(0.0, 1.0), ((ny - y0) / h).clamp(0.0, 1.0)))
    }
}

static MIDDLE_LAYOUT: Mutex<Option<MiddleLayout>> = Mutex::new(None);

/// Returns the last presented [`Place::Middle`] panel placement for mouse hit-testing.
pub fn middle_layout() -> Option<MiddleLayout> {
    MIDDLE_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_middle_layout(layout: MiddleLayout) {
    *MIDDLE_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(layout);
}

fn clear_middle_layout() {
    *MIDDLE_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn invalidate_middle_layout_if_incompatible(was_shown: bool, columns: u16, base_size: (u32, u32)) {
    let mut guard = MIDDLE_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    if !was_shown
        || guard
            .as_ref()
            .is_some_and(|l| l.grid.columns != columns || l.grid.base_size != base_size)
    {
        *guard = None;
    }
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]) and the middle of its top ([`show_at_top`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
    Pressure = 3,
}

const PLACES: [Place; 4] = [Place::Middle, Place::Corner, Place::Top, Place::Pressure];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static SLOTS: [Slot; PLACES.len()] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; PLACES.len()];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Panel) {
    let slot = &SLOTS[place as usize];
    let base_size = (place == Place::Middle).then(|| size(&panel, &Look::menu(1.0)));
    let columns = panel.columns;
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let was_shown = slot.shown.swap(true, Ordering::AcqRel);
    SHOWN.store(true, Ordering::Release);
    if let Some(base_size) = base_size {
        invalidate_middle_layout_if_incompatible(was_shown, columns, base_size);
    }
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
    if place == Place::Middle {
        clear_middle_layout();
    }
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    put(Place::Middle, panel);
}

/// Status-only polls should not re-rasterize a menu whose contents are
/// identical. All F10 updates are serialized by the settings lock.
pub fn refresh_menu(panel: Panel) {
    let slot = &SLOTS[Place::Middle as usize];
    if slot.shown.load(Ordering::Acquire)
        && slot.panel.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            .is_some_and(|(_, current)| current == &panel)
    {
        return;
    }
    show(panel);
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    take_away(Place::Middle);
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(panel: Panel) {
    put(Place::Corner, panel);
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub(crate) fn show_at_top(panel: Panel) {
    put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// Manual analog trigger mode does not own the F9 or pipeline slots.
pub fn set_trigger_pressure(levels: Option<[u8; 2]>) {
    if let Some(values) = levels {
        put(Place::Pressure, pressure::panel(values, kn_core::i18n::language()));
    } else {
        take_away(Place::Pressure);
    }
}

/// Whether a panel is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// Grid metrics before scaling.
const CELL_W: u32 = 11;
const GLYPH_H: u32 = 20;
const ROW_H: u32 = 34;
const TITLE_H: u32 = 68;
const SUBHEAD_H: u32 = 36;
const FOOTER_H: u32 = 50;
const RULE_H: u32 = 10;
const MARGIN: u32 = 20;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
    /// Use the central settings skin, not the compact HUD/progress skin.
    menu: bool,
    /// Rounded card frame around the panel.
    border: bool,
}

impl Look {
    /// Settings text is rasterized at the output scale (not stretched).
    fn menu(scale: f32) -> Look {
        Look { scale, margin: MARGIN, row: ROW_H, menu: true, border: true }
    }

    /// Compact spacing for both telemetry and pipeline warm-up.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 14, row: 24, menu: false, border: true }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

// Kestrel night palette. Teal is navigational, orange marks transients.
const BACKGROUND: [u8; 3] = [10, 18, 30];
const CORNER_BEZEL: [u8; 3] = [5, 11, 18];
const BORDER: [u8; 3] = [47, 73, 92];
const ACCENT_LEFT: [u8; 3] = [42, 218, 247];
const ACCENT_RIGHT: [u8; 3] = [255, 117, 42];
const TITLE_BAND: [u8; 3] = [17, 32, 48];
const SUBHEAD_BAND: [u8; 3] = [16, 31, 47];
const FOOTER_BAND: [u8; 3] = [12, 24, 39];
const BAND_HAIRLINE: [u8; 3] = [34, 56, 75];
const SELECTED_FILL: [u8; 3] = [14, 67, 88];
const SELECTED_EDGE: [u8; 3] = [16, 40, 59];
const RULE: [u8; 3] = [36, 58, 76];
const METER_TRACK: [u8; 3] = [32, 47, 67];
const MARK: [u8; 3] = [241, 245, 249];

fn tone(tone: Tone) -> [u8; 3] {
    match tone {
        Tone::Heading => [248, 250, 252],
        Tone::Text => [226, 232, 240],
        Tone::Dim => [158, 181, 201],
        Tone::Value | Tone::Switch(true) | Tone::Slider(_) => [126, 223, 244],
        Tone::Original { reset: false } => [137, 161, 182],
        Tone::Original { reset: true } => [152, 221, 242],
        Tone::Switch(false) => [158, 181, 201],
        Tone::Fixed => [255, 176, 95],
        Tone::Now => [110, 231, 183],
        Tone::Later => [252, 211, 77],
        Tone::Rgb(colour) => colour,
        Tone::TabActive => ACCENT_LEFT,
        Tone::TabInactive => [166, 188, 206],
        Tone::BadgeNow => [115, 212, 189],
        Tone::BadgeLater => [255, 189, 122],
        Tone::BadgeFixed => [185, 181, 220],
        Tone::ValueEdit => [224, 242, 254],
        Tone::KeyCap => [248, 250, 252],
    }
}

#[derive(Clone, Copy)]
enum ChipStyle {
    Tab,
    Status,
    Switch(bool),
    Pool,
    Pill { fill: [u8; 3], border: [u8; 3] },
    KeyCap,
}

fn chip_style(span: &Span, menu: bool) -> Option<ChipStyle> {
    match span.tone {
        Tone::Switch(on) => Some(ChipStyle::Switch(on)),
        Tone::Rgb(_) if !menu && span.column == 0 => Some(ChipStyle::Pool),
        Tone::TabActive | Tone::TabInactive => Some(ChipStyle::Tab),
        Tone::BadgeNow | Tone::BadgeLater | Tone::BadgeFixed if menu => Some(ChipStyle::Status),
        Tone::BadgeNow => Some(ChipStyle::Pill { fill: [14, 52, 40], border: [26, 98, 74] }),
        Tone::BadgeLater => Some(ChipStyle::Pill { fill: [58, 40, 14], border: [112, 78, 24] }),
        Tone::BadgeFixed => Some(ChipStyle::Pill { fill: [44, 34, 62], border: [84, 64, 118] }),
        Tone::Original { reset: true } => Some(ChipStyle::Pill { fill: [15, 42, 57], border: [43, 92, 112] }),
        Tone::ValueEdit => Some(ChipStyle::Pill { fill: [14, 78, 98], border: ACCENT_LEFT }),
        Tone::KeyCap => Some(ChipStyle::KeyCap),
        _ => None,
    }
}

fn font_weight(tone: Tone, band: &Band) -> i32 {
    match tone {
        Tone::Heading | Tone::TabActive | Tone::ValueEdit | Tone::KeyCap => 700,
        Tone::Value | Tone::Switch(_) | Tone::BadgeNow | Tone::BadgeLater | Tone::BadgeFixed | Tone::Fixed | Tone::Now | Tone::Later => {
            600
        }
        Tone::Text if *band == Band::Selected => 600,
        Tone::Text | Tone::Dim | Tone::TabInactive | Tone::Rgb(_) | Tone::Slider(_) | Tone::Original { .. } => 400,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => if look.menu { TITLE_H } else { 40 },
        Band::Subhead { .. } => SUBHEAD_H,
        Band::Footer => FOOTER_H,
        Band::Rule => RULE_H,
        Band::Compact => 64,
        Band::Brand => 56,
        Band::Head => 68,
        Band::Help => 25,
        Band::Bars(_) => 2 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick).max(5) + 6,
        Band::Plain | Band::Selected => look.row,
    }
}

/// Where the first row starts before scaling: a title row sits directly under
/// the `1px` border + `3px` accent bar, any other a margin below the top.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| matches!(r.band, Band::Brand | Band::Compact)) {
        1
    } else if panel.rows.first().is_some_and(|r| r.band == Band::Title) {
        if look.border { 4 } else { 0 }
    } else {
        look.margin
    }
}

/// Space below the last row before scaling: a footer band sits flush against
/// the bottom border.
fn bottom(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.last().is_some_and(|r| matches!(r.band, Band::Footer | Band::Compact)) {
        u32::from(look.border)
    } else {
        look.margin
    }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let height =
        top(panel, look) + bottom(panel, look) + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// Leave breathing room on small back buffers. Use eighth steps at
/// 1440p / ultrawide resolutions rather than jumping from 1× to 2×.
fn scale(panel: &Panel, width: u32, height: u32) -> f32 {
    let (w, h) = size(panel, &Look::menu(1.0));
    let want = ((height as f32 / 1080. * 8.).round() / 8.).clamp(1., 3.);
    let fit_w = width.saturating_sub(24) as f32 / w.max(1) as f32;
    let fit_h = height.saturating_sub(24) as f32 / h.max(1) as f32;
    want.min(fit_w).min(fit_h)
}

fn corner_visible(menu_left: Option<u32>, inset: u32, width: u32) -> bool {
    menu_left.is_none_or(|edge| inset + width <= edge)
}

fn corner_look(panel: &Panel, wanted: f32, width: u32, height: u32, inset: u32) -> Option<Look> {
    let (w, h) = size(panel, &Look::corner(1.));
    let fit = (width as f32 / (w + 2 * inset) as f32).min(height as f32 / (h + 2 * inset) as f32);
    let scale = wanted.min(fit);
    (scale >= 0.5).then(|| Look::corner(scale))
}

/// A panel drawn: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

#[inline]
fn round_box_sd(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hx;
    let qy = (py - cy).abs() - hy;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 3]>,
}

impl Canvas {
    fn new(width: u32, height: u32, bg: [u8; 3]) -> Self {
        Self { width, height, pixels: vec![bg; (width * height) as usize] }
    }

    fn fill(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 3]) {
        let (x0, x1) = (x0.min(self.width), x1.min(self.width));
        if x0 >= x1 {
            return;
        }
        for y in y0..y1.min(self.height) {
            let row = (y * self.width) as usize;
            self.pixels[row + x0 as usize..row + x1 as usize].fill(colour);
        }
    }

    fn fill_horiz_gradient(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, left: [u8; 3], right: [u8; 3]) {
        let (x0, x1) = (x0.min(self.width), x1.min(self.width));
        let (y0, y1) = (y0.min(self.height), y1.min(self.height));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let denom = (x1 - x0).saturating_sub(1).max(1) as f32;
        for x in x0..x1 {
            let col = lerp_rgb(left, right, (x - x0) as f32 / denom);
            for y in y0..y1 {
                self.pixels[(y * self.width + x) as usize] = col;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn round_rect(
        &mut self,
        x0: u32,
        y0: u32,
        x1: u32,
        y1: u32,
        radius: f32,
        fill_col: [u8; 3],
        border: Option<([u8; 3], f32)>,
    ) {
        let (x0, x1) = (x0.min(self.width), x1.min(self.width));
        let (y0, y1) = (y0.min(self.height), y1.min(self.height));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (w, h) = ((x1 - x0) as f32, (y1 - y0) as f32);
        let r = radius.min(w * 0.5).min(h * 0.5);
        let (cx, cy) = (x0 as f32 + w * 0.5, y0 as f32 + h * 0.5);
        let (hx, hy) = (w * 0.5 - r, h * 0.5 - r);

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row_off = (y * self.width) as usize;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let sd = round_box_sd(px, py, cx, cy, hx, hy, r);
                let outer_cov = (0.5 - sd).clamp(0.0, 1.0);
                if outer_cov <= 0.0 {
                    continue;
                }
                let shape_col = match border {
                    Some((b_col, bw)) => {
                        let inner_cov = (0.5 - (sd + bw)).clamp(0.0, 1.0);
                        lerp_rgb(b_col, fill_col, inner_cov)
                    }
                    None => fill_col,
                };
                let idx = row_off + x as usize;
                self.pixels[idx] = lerp_rgb(self.pixels[idx], shape_col, outer_cov);
            }
        }
    }

    fn blit_mask(&mut self, x0: u32, y0: u32, mask_w: u32, mask_h: u32, mask: &[u8], colour: [u8; 3], clip_x1: u32) {
        let x1 = (x0 + mask_w).min(clip_x1).min(self.width);
        let y1 = (y0 + mask_h).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            let my = (y - y0) as usize;
            let row_off = (y * self.width) as usize;
            let mask_off = my * (mask_w as usize);
            for x in x0..x1 {
                let alpha = mask[mask_off + (x - x0) as usize];
                if alpha > 0 {
                    let idx = row_off + x as usize;
                    self.pixels[idx] = lerp_rgb(self.pixels[idx], colour, f32::from(alpha) / 255.0);
                }
            }
        }
    }

    fn apply_card_frame(&mut self, radius: f32, border_w: f32, border_col: [u8; 3], bezel_col: [u8; 3]) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let r = radius.min(w * 0.5).min(h * 0.5);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let (hx, hy) = (w * 0.5 - r, h * 0.5 - r);
        let edge_band = (r.ceil() as u32 + border_w.ceil() as u32 + 2).min(self.width);

        let mut shade_pixel = |x: u32, y: u32| {
            let sd = round_box_sd(x as f32 + 0.5, y as f32 + 0.5, cx, cy, hx, hy, r);
            let outer_cov = (0.5 - sd).clamp(0.0, 1.0);
            let inner_cov = (0.5 - (sd + border_w)).clamp(0.0, 1.0);
            if outer_cov < 1.0 || inner_cov < 1.0 {
                let idx = (y * self.width + x) as usize;
                let inside = lerp_rgb(border_col, self.pixels[idx], inner_cov);
                self.pixels[idx] = lerp_rgb(bezel_col, inside, outer_cov);
            }
        };

        let top_band = edge_band.min(self.height);
        let bot_start = self.height.saturating_sub(edge_band).max(top_band);
        for y in 0..top_band {
            for x in 0..self.width {
                shade_pixel(x, y);
            }
        }
        for y in top_band..bot_start {
            let right_start = self.width.saturating_sub(edge_band).max(edge_band);
            for x in 0..edge_band {
                shade_pixel(x, y);
            }
            for x in right_start..self.width {
                shade_pixel(x, y);
            }
        }
        for y in bot_start..self.height {
            for x in 0..self.width {
                shade_pixel(x, y);
            }
        }
    }
}

/// Bitmap Scale2x fallback rasteriser for non-Windows environments.
fn fallback_span_mask(text: &str, max_width_px: u32, height_px: u32, scale_k: f32) -> (u32, Vec<u8>) {
    if max_width_px == 0 || height_px == 0 || text.is_empty() {
        return (0, Vec::new());
    }
    let total_cols: u32 = text.chars().map(|c| kn_core::i18n::char_width(c) as u32).sum();
    let out_w = (((total_cols * CELL_W) as f32 * scale_k).round() as u32).clamp(1, max_width_px);
    let mut mask = vec![0u8; (out_w * height_px) as usize];

    let glyph_k = (height_px as f32 / (2 * font::HEIGHT) as f32).max(0.25);
    let mut col = 0u32;
    for c in text.chars() {
        let cw = kn_core::i18n::char_width(c) as u32;
        if c != ' ' {
            let glyph = font::glyph(c);
            let x0 = ((col * CELL_W) as f32 * scale_k + scale_k).round() as u32;
            let gw_px = ((glyph[0].len() as f32) * glyph_k).round() as u32;
            let x1 = (x0 + gw_px).min(out_w);
            for y in 0..height_px {
                let (v0, v1) = (y as f32 / glyph_k, (y + 1) as f32 / glyph_k);
                for x in x0..x1 {
                    let (u0, u1) = ((x - x0) as f32 / glyph_k, (x + 1 - x0) as f32 / glyph_k);
                    let mut cover = 0.0f32;
                    for gy in (v0 as usize)..glyph.len().min(v1.ceil() as usize) {
                        let tall = v1.min(gy as f32 + 1.0) - v0.max(gy as f32);
                        for gx in (u0 as usize)..glyph[gy].len().min(u1.ceil() as usize) {
                            if glyph[gy][gx] {
                                cover += tall * (u1.min(gx as f32 + 1.0) - u0.max(gx as f32));
                            }
                        }
                    }
                    let denom = ((u1 - u0) * (v1 - v0)).max(1e-5);
                    let a = ((cover / denom).clamp(0.0, 1.0) * 255.0).round() as u8;
                    mask[(y * out_w + x) as usize] = a;
                }
            }
        }
        col += cw;
    }
    (out_w, mask)
}

struct PreparedSpan {
    column: u16,
    tone: Tone,
    chip: Option<ChipStyle>,
    is_right: bool,
    text_w: u32,
    text_h: u32,
    outer_w: u32,
    pad_x: u32,
    text_y0: u32,
    x0: u32,
    mask: Vec<u8>,
}

/// Draws `panel` as `look` has it into an opaque RGB [`Picture`].
#[cfg(test)]
fn raster(panel: &Panel, look: Look) -> Picture {
    raster_with_grid(panel, look).0
}

/// Exercise the same raster and hit map as the desktop F10 menu without a
/// swap chain. Intended for offline diagnostics tests, never a title capture.
#[cfg(feature = "diagnostics")]
pub fn preview_menu(panel: &Panel, width: u32, height: u32) -> (PanelGrid, Vec<u8>) {
    let (image, grid) = raster_with_grid(panel, Look::menu(scale(panel, width, height)));
    let mut out = format!("P6\n{} {}\n255\n", image.width, image.height).into_bytes();
    out.extend_from_slice(image.pixels.as_flattened());
    (grid, out)
}

/// Draws `panel` as `look` has it into an opaque RGB [`Picture`] along with its
/// normalized [`PanelGrid`] hit-testing layout.
fn raster_with_grid(panel: &Panel, look: Look) -> (Picture, PanelGrid) {
    let (w, h) = size(panel, &look);
    let base_size = size(panel, &Look::menu(1.0));
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let (inv_w, inv_h) = (1.0 / (width as f32), 1.0 / (height as f32));
    let one = px(1).max(1);
    let two = px(2).max(1);
    let mut canvas = Canvas::new(width, height, BACKGROUND);
    let menu = look.menu;

    if look.border && !menu && panel.rows.first().is_some_and(|r| r.band == Band::Title) {
        let accent_y1 = px(4).max(one + 1);
        canvas.fill_horiz_gradient(
            one,
            one,
            width.saturating_sub(one),
            accent_y1.min(height.saturating_sub(one)),
            ACCENT_LEFT,
            ACCENT_RIGHT,
        );
    }

    let is_zh_tw = kn_core::i18n::language() == "zh-TW";
    let left_margin = px(look.margin);
    let right_margin = width.saturating_sub(left_margin).max(left_margin);
    let max_content_w = right_margin.saturating_sub(left_margin).max(1);

    let mut y = top(panel, &look);
    let last_idx = panel.rows.len().saturating_sub(1);
    let mut rows_norm = Vec::with_capacity(panel.rows.len());
    let mut spans_norm = Vec::with_capacity(panel.rows.len());

    for (row_idx, row) in panel.rows.iter().enumerate() {
        let rh = row_height(&row.band, &look);
        let y0 = px(y);
        let y1 = if row_idx == last_idx && row.band == Band::Footer && look.border {
            height.saturating_sub(one).max(y0 + 1)
        } else {
            px(y + rh)
        };
        rows_norm.push((
            (y0 as f32 * inv_h).clamp(0.0, 1.0),
            (y1 as f32 * inv_h).clamp(0.0, 1.0),
        ));

        match &row.band {
            Band::Compact | Band::Brand | Band::Head | Band::Bars(_) => {
                match &row.band {
                    Band::Compact => canvas.compact(look, row, y0, y1),
                    Band::Brand => canvas.brand(look, row, y0, y1),
                    Band::Head => canvas.rates(look, row, y0, y1),
                    Band::Bars(bars) => canvas.graph(look, bars, y0 + two, y1.saturating_sub(two)),
                    _ => unreachable!(),
                }
                spans_norm.push(Vec::new());
                y += rh;
                continue;
            }
            Band::Title if menu => {
                canvas.ribbon(look, one, y1);
                let center = (y0 + y1) / 2;
                canvas.sprite(deck::Art::Eagle, px(20), center.saturating_sub(px(23)), px(54), px(45));
                canvas.sprite(deck::Art::Wordmark, px(84), center.saturating_sub(px(10)), px(180), px(20));
                canvas.fill(px(284), center.saturating_sub(px(13)), px(284) + one, center + px(13), [62, 91, 113]);
            }
            Band::Title => {
                canvas.fill(one, y0, width.saturating_sub(one), y1, TITLE_BAND);
                if y1 > y0 + one {
                    canvas.fill(one, y1 - one, width.saturating_sub(one), y1, BAND_HAIRLINE);
                }
            }
            Band::Subhead { first, visible, total } => {
                if total > visible && *visible != 0 {
                    let height = px(look.row * *visible as u32);
                    let at = |i: usize| y1 + (height as f32 * i as f32 / *total as f32).round() as u32;
                    let track = width.saturating_sub(px(9));
                    let edge = track + px(3).max(1);
                    canvas.fill(track, y1, edge, y1 + height, BAND_HAIRLINE);
                    canvas.fill(track, at(*first), edge, at(*first + visible), ACCENT_LEFT);
                }
                canvas.fill(one, y0, width.saturating_sub(one), y1, SUBHEAD_BAND);
                if y1 > y0 + one {
                    canvas.fill(one, y1 - one, width.saturating_sub(one), y1, BAND_HAIRLINE);
                }
            }
            Band::Footer => {
                canvas.fill(one, y0, width.saturating_sub(one), y1, FOOTER_BAND);
                canvas.fill(one, y0, width.saturating_sub(one), (y0 + one).min(y1), BAND_HAIRLINE);
            }
            Band::Selected => {
                let edge = px(12);
                canvas.fill_horiz_gradient(edge, y0, width.saturating_sub(edge), y1, SELECTED_FILL, SELECTED_EDGE);
                canvas.fill(edge, y0, edge + px(4).max(1), y1, ACCENT_LEFT);
                let cy = (y0 + y1) as f32 / 2.0;
                let arrow = |x, dy| [px(x) as f32, cy + dy * look.scale];
                canvas.stroke(arrow(25, -4.), arrow(29, 0.), 1.8 * look.scale, ACCENT_LEFT);
                canvas.stroke(arrow(29, 0.), arrow(25, 4.), 1.8 * look.scale, ACCENT_LEFT);
            }
            Band::Help => {
                canvas.fill(one, y0, width.saturating_sub(one), y1, [13, 26, 41]);
                if row.spans.first().is_some_and(|sp| sp.tone != Tone::Text) {
                    let ink = tone(row.spans[0].tone);
                    let cy = (y0 + y1) / 2;
                    canvas.fill(px(24), cy.saturating_sub(one), px(34), cy + one, ink);
                }
            }
            Band::Rule => {
                let line = px(y + rh / 2);
                canvas.fill(left_margin, line, right_margin, line + one, RULE);
                spans_norm.push(Vec::new());
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                let eff_thick = u32::from(*thick).max(5);
                let bar_h = px(eff_thick).max(4);
                let m_top = y0 + y1.saturating_sub(y0).saturating_sub(bar_h) / 2;
                let m_bot = (m_top + bar_h).min(height);
                let track_r = (bar_h as f32) * 0.5;

                canvas.round_rect(left_margin, m_top, right_margin, m_bot, track_r, METER_TRACK, None);

                if right_margin > left_margin && m_bot > m_top {
                    let (tw, th) = ((right_margin - left_margin) as f32, (m_bot - m_top) as f32);
                    let r = track_r.min(tw * 0.5).min(th * 0.5);
                    let (cx, cy) = (left_margin as f32 + tw * 0.5, m_top as f32 + th * 0.5);
                    let (hx, hy) = (tw * 0.5 - r, th * 0.5 - r);

                    let along = |at: u64| left_margin + (at * u64::from(right_margin - left_margin) / u64::from(u16::MAX)) as u32;
                    let mut at = 0u64;
                    for &(len, colour) in parts {
                        if len == 0 {
                            continue;
                        }
                        let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                        let sx0 = along(at);
                        let sx1 = along(next);
                        let highlight = [
                            colour[0].saturating_add(24),
                            colour[1].saturating_add(24),
                            colour[2].saturating_add(24),
                        ];
                        for py_u in m_top..m_bot {
                            let py = py_u as f32 + 0.5;
                            let seg_col = if py_u < m_top + one { highlight } else { colour };
                            for px_u in sx0..sx1 {
                                let sd = round_box_sd(px_u as f32 + 0.5, py, cx, cy, hx, hy, r);
                                let cov = (0.5 - sd).clamp(0.0, 1.0);
                                if cov > 0.0 {
                                    let idx = (py_u * canvas.width + px_u) as usize;
                                    canvas.pixels[idx] = lerp_rgb(canvas.pixels[idx], seg_col, cov);
                                }
                            }
                        }
                        at = next;
                    }

                    if let Some(mark_val) = mark {
                        let mx = along(u64::from(*mark_val)).min(right_margin.saturating_sub(one));
                        let mark_y0 = m_top.saturating_sub(one);
                        let mark_y1 = (m_bot + one).min(y1).min(height);
                        canvas.fill(mx, mark_y0, (mx + one).min(right_margin), mark_y1, MARK);
                    }
                }
                spans_norm.push(Vec::new());
                y += rh;
                continue;
            }
            Band::Plain => {
                if menu && row_idx % 2 == 1 {
                    canvas.fill(px(12), y0, width.saturating_sub(px(12)), y1, [14, 24, 38]);
                }
            }
        }

        // Measure and rasterise all spans in this row so chips and right-aligned
        // spans align cleanly without overlapping.
        let row_px_h = y1.saturating_sub(y0);
        let pad_y_chip = px(3);

        let slider_row = menu && row.spans.iter().any(|s| matches!(s.tone, Tone::Slider(_)));
        let mut prepared = Vec::with_capacity(row.spans.len());
        for (index, span) in row.spans.iter().enumerate() {
            if let Tone::Slider(_) = span.tone {
                prepared.push(PreparedSpan {
                    column: span.column,
                    tone: span.tone,
                    chip: None,
                    is_right: false,
                    text_w: 0,
                    text_h: 0,
                    outer_w: px(u32::from(Slider::COLUMNS) * CELL_W),
                    pad_x: 0,
                    text_y0: y0,
                    x0: 0,
                    mask: Vec::new(),
                });
                continue;
            }
            let chip = chip_style(span, menu);
            let render_text = if chip.is_some() { span.text.trim_matches(' ') } else { span.text.as_str() };
            if render_text.trim().is_empty() {
                continue;
            }

            let compact_tabs = menu && row.band == Band::Title && row.spans.len() >= 5;
            let (pad, trailing) = match chip {
                Some(ChipStyle::Tab) if compact_tabs => (36, 10),
                Some(ChipStyle::Tab) => (41, 15),
                Some(ChipStyle::Status | ChipStyle::Pool) => (15, 0),
                Some(ChipStyle::Switch(_)) => (40, 0),
                Some(_) => (8, 8),
                None => (0, 0),
            };
            let (pad_x, end_pad) = (px(pad), px(trailing));
            let em = match (&row.band, span.tone) {
                (Band::Title, Tone::Heading) if menu => 23,
                (Band::Title, _) if compact_tabs => 18,
                (Band::Subhead { .. }, _) => 17,
                (Band::Help | Band::Footer, _) => 18,
                (_, Tone::BadgeNow | Tone::BadgeLater | Tone::BadgeFixed) => 17,
                (_, Tone::Original { .. }) => 15,
                (_, Tone::Value | Tone::ValueEdit | Tone::Fixed) if slider_row => 18,
                _ => GLYPH_H,
            };
            let mut text_h = px(em).max(1);
            let weight = font_weight(span.tone, &row.band);
            let raster = |h, limit| {
                font::rasterize_span(render_text, limit, h, weight, is_zh_tw)
                    .unwrap_or_else(|| {
                        let zoom = if slider_row { h as f32 } else { em as f32 * look.scale };
                        fallback_span_mask(render_text, limit, h, zoom / 20.)
                    })
            };
            let max_span_w = max_content_w.saturating_sub(pad_x + end_pad).max(1);
            let (mut text_w, mut mask) = raster(text_h, max_span_w);
            if slider_row {
                // A long translation must never shift a slider under the mouse.
                let here = px(look.margin + u32::from(span.column) * CELL_W);
                let end = row.spans.get(index + 1).map_or(right_margin, |next| {
                    px(look.margin + u32::from(next.column) * CELL_W).saturating_sub(px(7))
                });
                let limit = end.saturating_sub(here + pad_x + end_pad).max(1);
                if text_w > limit {
                    text_h = (text_h * limit / text_w).max(px(13)).max(1);
                    (text_w, mask) = raster(text_h, limit);
                }
            }
            let text_y0 = y0 + row_px_h.saturating_sub(text_h) / 2;
            if text_w == 0 {
                continue;
            }

            let outer_w = text_w + pad_x + end_pad;
            let disp_w = kn_core::i18n::display_width(&span.text) as u32;
            let is_right = !slider_row && span.column > 0 && u32::from(span.column) + disp_w >= u32::from(panel.columns);

            prepared.push(PreparedSpan {
                column: span.column,
                tone: span.tone,
                chip,
                is_right,
                text_w,
                text_h,
                outer_w,
                pad_x,
                text_y0,
                x0: 0,
                mask,
            });
        }

        // Horizontal layout pass.
        let footer_keycap_flow = row.band == Band::Footer && prepared.iter().any(|p| p.tone == Tone::KeyCap);
        if row.band == Band::Title && menu {
            // Preserve [heading, tabs...] in the hit map. Align
            // against actual glyph widths, not English character counts.
            let mut right = right_margin;
            for tab in prepared.iter_mut().skip(1).rev() {
                tab.x0 = right.saturating_sub(tab.outer_w);
                right = tab.x0.saturating_sub(px(6));
            }
            if let Some(heading) = prepared.first_mut() {
                heading.x0 = px(303);
                heading.outer_w = heading.outer_w.min(right.saturating_sub(heading.x0));
            }
        } else if footer_keycap_flow {
            let total = prepared.iter().map(|p| p.outer_w).sum::<u32>();
            let labels = prepared.len() / 2;
            let gap = max_content_w.saturating_sub(total + labels as u32 * px(7))
                / labels.saturating_sub(1).max(1) as u32;
            let mut flow_x = left_margin;
            for i in 0..prepared.len() {
                if prepared[i].is_right {
                    prepared[i].x0 = right_margin.saturating_sub(prepared[i].outer_w).max(flow_x);
                    flow_x = prepared[i].x0 + prepared[i].outer_w + px(8);
                } else {
                    prepared[i].x0 = flow_x;
                    let next_is_keycap = prepared.get(i + 1).is_some_and(|n| n.tone == Tone::KeyCap);
                    let gap = if prepared[i].tone == Tone::KeyCap {
                        if next_is_keycap { px(4) } else { px(7) }
                    } else {
                        gap
                    };
                    flow_x = prepared[i].x0 + prepared[i].outer_w + gap;
                }
            }
        } else {
            let mut flow_x = left_margin;
            for p in &mut prepared {
                if p.is_right {
                    p.x0 = right_margin.saturating_sub(p.outer_w);
                } else {
                    let grid_x = px(look.margin + u32::from(p.column) * CELL_W);
                    p.x0 = grid_x.max(flow_x);
                    let gap = if p.chip.is_some() { px(6) } else { px(4) };
                    flow_x = p.x0 + p.outer_w + gap;
                }
            }

            // Ensure right-aligned items and preceding pills never collide or overflow right_margin.
            if let Some(last) = prepared.last_mut() {
                last.x0 = last.x0.min(right_margin.saturating_sub(last.outer_w)).max(left_margin);
            }
            for i in (0..prepared.len().saturating_sub(1)).rev() {
                let next_x0 = prepared[i + 1].x0;
                let gap = if prepared[i].chip.is_some() || prepared[i + 1].chip.is_some() { px(6) } else { px(4) };
                if prepared[i].x0 + prepared[i].outer_w + gap > next_x0 {
                    prepared[i].x0 = next_x0.saturating_sub(prepared[i].outer_w + gap).max(left_margin);
                }
            }
            for i in 1..prepared.len() {
                let gap = if prepared[i - 1].chip.is_some() || prepared[i].chip.is_some() { px(6) } else { px(4) };
                let min_x0 = prepared[i - 1].x0 + prepared[i - 1].outer_w + gap;
                if prepared[i].x0 < min_x0 {
                    prepared[i].x0 = min_x0;
                }
            }
        }

        // Draw pill / 3D keycap backgrounds and blit supersampled glyph coverage masks.
        let chip_r = px(4).max(2) as f32;
        for (index, p) in prepared.iter().enumerate() {
            if p.x0 >= right_margin {
                continue;
            }
            let chip_x1 = (p.x0 + p.outer_w).min(right_margin);
            if let Tone::Slider(bar) = p.tone {
                canvas.slider(look, bar, [p.x0, y0, chip_x1, y1], row.band == Band::Selected);
                continue;
            }
            let mut text_y = p.text_y0;

            if let Some(style) = p.chip {
                let chip_y0 = p.text_y0.saturating_sub(pad_y_chip).max(y0 + one);
                let chip_y1 = (p.text_y0 + p.text_h + pad_y_chip).min(y1.saturating_sub(one)).max(chip_y0 + 2);
                match style {
                    ChipStyle::Tab => {
                        let active = p.tone == Tone::TabActive;
                        if active {
                            canvas.fill(p.x0, y0 + px(6), chip_x1, y1 - one, [17, 51, 69]);
                            canvas.fill(p.x0, y1.saturating_sub(px(3)), chip_x1, y1, ACCENT_LEFT);
                        }
                        canvas.tab_icon(look, index.saturating_sub(1), p.x0 + px(if row.spans.len() >= 5 { 9 } else { 13 }), (y0 + y1) / 2, tone(p.tone));
                    }
                    ChipStyle::Switch(on) => canvas.switch(look, p.x0, (y0 + y1) / 2, on),
                    ChipStyle::Status | ChipStyle::Pool => {
                        let dot = px(3).max(1);
                        let cy = (y0 + y1) / 2;
                        canvas.round_rect(p.x0, cy.saturating_sub(dot), p.x0 + 2 * dot, cy + dot,
                            dot as f32, tone(p.tone), None);
                    }
                    ChipStyle::Pill { fill, border } => {
                        canvas.round_rect(p.x0, chip_y0, chip_x1, chip_y1, chip_r, fill, Some((border, one as f32)));
                    }
                    ChipStyle::KeyCap => {
                        // 3D keycap: dark 2px bottom base + lighter bordered cap face above it.
                        canvas.round_rect(p.x0, chip_y0, chip_x1, chip_y1, chip_r, [18, 24, 36], None);
                        let cap_y1 = chip_y1.saturating_sub(two).max(chip_y0 + 2);
                        canvas.round_rect(
                            p.x0,
                            chip_y0,
                            chip_x1,
                            cap_y1,
                            chip_r,
                            [38, 48, 68],
                            Some(([88, 106, 142], one as f32)),
                        );
                        text_y = text_y.saturating_sub(two / 2);
                    }
                }
            }

            canvas.blit_mask(
                p.x0 + p.pad_x,
                text_y,
                p.text_w,
                p.text_h,
                &p.mask,
                match (&row.band, p.tone) {
                    _ if matches!(p.chip, Some(ChipStyle::Pool)) => tone(Tone::Dim),
                    (Band::Selected, Tone::Value) => ACCENT_LEFT,
                    (Band::Help, Tone::Text) => [190, 208, 225],
                    _ => tone(p.tone),
                },
                chip_x1,
            );
        }

        let mut row_hits = Vec::with_capacity(prepared.len());
        for p in &prepared {
            if p.x0 >= right_margin {
                continue;
            }
            let x1 = (p.x0 + p.outer_w).min(right_margin);
            row_hits.push(SpanHit {
                column: p.column,
                tone: p.tone,
                u0: (p.x0 as f32 * inv_w).clamp(0.0, 1.0),
                u1: (x1 as f32 * inv_w).clamp(0.0, 1.0),
            });
        }
        spans_norm.push(row_hits);

        y += rh;
    }

    if look.border {
        let card_r = px(6).max(2) as f32;
        canvas.apply_card_frame(card_r, one as f32, BORDER, CORNER_BEZEL);
    }

    let grid = PanelGrid {
        columns: panel.columns,
        base_size,
        margin_u: (left_margin as f32 * inv_w).clamp(0.0, 0.5),
        col_w_u: ((CELL_W as f32) * look.scale * inv_w).clamp(0.0, 1.0),
        rows: rows_norm,
        spans: spans_norm,
    };

    (Picture { width: canvas.width, height: canvas.height, pixels: canvas.pixels }, grid)
}

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize) {
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30;
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [half(linear(r)), half(linear(g)), half(linear(b)), half(1.0)];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// The panel to draw at `place`: its number, its picture, its hit-testing grid
/// and the look it was drawn with (`look_of` gives it, or none if the panel
/// does not fit), unless it is the one numbered `drawn`. Drawn outside the
/// place's lock, which [`show`] takes.
fn picture(
    place: Place,
    drawn: u64,
    look_of: impl FnOnce(&Panel) -> Option<Look>,
) -> Option<(u64, Picture, PanelGrid, Look)> {
    let (number, panel) = {
        let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        let (number, panel) = panel.as_ref()?;
        if *number == drawn {
            return None;
        }
        (*number, panel.clone())
    };
    let look = look_of(&panel)?;
    let (pic, grid) = raster_with_grid(&panel, look);
    Some((number, pic, grid, look))
}

fn current_slot_number(place: Place) -> Option<u64> {
    SLOTS[place as usize]
        .panel
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(n, _)| *n)
}

pub(crate) use copy::{PreparedPanels, prepare, record};

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::Mutex;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{
        Look, MiddleLayout, PLACES, Panel, PanelGrid, Place, SLOTS, Texel, clear_middle_layout,
        corner_look, current_slot_number, encode, picture, scale, set_middle_layout,
    };

    /// A place's drawn panel: an upload buffer laid out as a texture of the
    /// back buffer's format, for one output, and the number of the panel in
    /// it. A changed panel is drawn into a new buffer; the one before lives
    /// on with the lists that copy from it.
    struct Drawn {
        output: (u32, u32, i32),
        buffer: Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
        grid: Option<PanelGrid>,
        number: u64,
        /// How far the picture stands in from the output's edges (the
        /// corner's panel).
        inset: u32,
    }

    /// Between the corner's panel and the output's edges, before scaling.
    const CORNER_INSET: u32 = 16;

    /// The scale the corner's panel is drawn at: the monitor's scale for
    /// text (its DPI over 96) times how much the picture is stretched into
    /// the window, so that the panel is as large on the screen as the
    /// system's setting asks of text. At 96 DPI it is 7/8 (~18px glyphs),
    /// quantised in eighths so panel edges remain crisp across refreshes.
    fn corner_scale(back_height: u32) -> f32 {
        const AT_96_DPI: f32 = 0.875;
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, back_height));
        let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
        ((dpi as f32 / 96.0 * AT_96_DPI * stretch * 8.0).round() / 8.0).clamp(0.5, 4.0)
    }

    static DRAWN: [Mutex<Option<Drawn>>; PLACES.len()] = [const { Mutex::new(None) }; PLACES.len()];

    #[derive(Clone)]
    struct PanelCopy {
        buffer: ID3D12Resource,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        offset: [u32; 2],
    }

    /// Panels for one output, with their immutable upload buffers kept alive.
    #[derive(Clone)]
    pub(crate) struct PreparedPanels(Vec<PanelCopy>);

    impl PartialEq for PreparedPanels {
        fn eq(&self, other: &Self) -> bool {
            // Each upload has one immutable footprint.
            self.0.len() == other.0.len()
                && self.0.iter().zip(&other.0).all(|(a, b)| a.buffer == b.buffer && a.offset == b.offset)
        }
    }

    impl PreparedPanels {
        /// Records the copies into the output in copy-destination state.
        /// Keep this snapshot until the list has run.
        pub(crate) fn record(&self, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource) {
            let to = D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: a borrowed pointer the location never releases.
                pResource: unsafe { std::mem::transmute_copy(back) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            for panel in &self.0 {
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    // SAFETY: as above.
                    pResource: unsafe { std::mem::transmute_copy(&panel.buffer) },
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: panel.footprint },
                };
                let [x, y] = panel.offset;
                // SAFETY: an open list and a copy destination matching the prepared output.
                unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
            }
        }
    }

    fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            _ => return None,
        })
    }

    /// Prepares and records the panels into the output in copy-destination
    /// state. The caller keeps the snapshot until the list has run.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<PreparedPanels> {
        let panels = prepare(host, format, width, height)?;
        panels.record(list, back);
        Some(panels)
    }

    /// Reuses the uploads for panels whose content and output are unchanged.
    pub(crate) fn prepare(
        host: &crate::host::Host,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<PreparedPanels> {
        let texel = texel(format)?;
        // The centered menu owns its hit region. On narrow windows the
        // larger telemetry view can otherwise cover the settings labels.
        // Keep its state and history; it reappears when the menu closes.
        let mut menu_left = None;
        let panels: Vec<_> = PLACES
            .iter()
            .filter(|&&place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire))
            .filter_map(|&place| {
                // Never cover the settings menu or pipeline progress, even
                // on the one frame before input sees the context change.
                if place == Place::Pressure && (menu_left.is_some()
                    || SLOTS[Place::Top as usize].shown.load(std::sync::atomic::Ordering::Acquire)) {
                    return None;
                }
                let panel = prepare_one(host, format, texel, width, height, place)?;
                if place == Place::Middle {
                    menu_left = Some(panel.offset[0]);
                } else if place == Place::Corner
                    && !super::corner_visible(menu_left, panel.offset[0], panel.footprint.Footprint.Width)
                {
                    return None;
                }
                Some(panel)
            })
            .collect();
        (!panels.is_empty()).then_some(PreparedPanels(panels))
    }

    /// [`prepare`] for the panel at `place`.
    fn prepare_one(
        host: &crate::host::Host,
        format: DXGI_FORMAT,
        texel: Texel,
        width: u32,
        height: u32,
        place: Place,
    ) -> Option<PanelCopy> {
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let output = (width, height, format.0);
        if drawn.as_ref().is_some_and(|d| d.output != output) {
            *drawn = None;
            if place == Place::Middle {
                clear_middle_layout();
            }
        }
        let d = drawn.get_or_insert_with(|| Drawn {
            output,
            buffer: None,
            grid: None,
            number: 0,
            inset: 0,
        });
        let Some(slot_number) = current_slot_number(place) else {
            d.buffer = None;
            d.grid = None;
            d.number = 0;
            if place == Place::Middle {
                clear_middle_layout();
            }
            return None;
        };
        let look_of = |panel: &Panel| match place {
            Place::Middle => {
                let s = scale(panel, width, height);
                (s >= 0.5).then(|| Look::menu(s))
            }
            Place::Corner | Place::Top | Place::Pressure => corner_look(panel, corner_scale(height), width, height, CORNER_INSET),
        };
        if d.number != slot_number {
            let Some((number, picture, grid, look)) = picture(place, d.number, look_of) else {
                d.buffer = None;
                d.grid = None;
                d.number = 0;
                if place == Place::Middle {
                    clear_middle_layout();
                }
                return None;
            };
            let pitch = (picture.width as u64 * texel.bytes() as u64)
                .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
            let Some((resource, data)) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height)) else {
                d.buffer = None;
                d.grid = None;
                d.number = 0;
                if place == Place::Middle {
                    clear_middle_layout();
                }
                return None;
            };
            let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: picture.width,
                    Height: picture.height,
                    Depth: 1,
                    RowPitch: pitch as u32,
                },
            };
            // SAFETY: the new buffer, mapped, is `pitch` bytes a row for the
            // picture's rows, and nothing reads it yet.
            unsafe { encode(&picture, texel, data, pitch as usize) };
            d.buffer = Some((resource, footprint));
            d.grid = Some(grid);
            d.number = number;
            d.inset = if place == Place::Middle { 0 } else { look.px(CORNER_INSET) };
        }
        let Some((buffer, footprint)) = d.buffer.as_ref() else {
            if place == Place::Middle {
                clear_middle_layout();
            }
            return None;
        };
        let f = footprint.Footprint;
        let inset = d.inset;
        if width == 0 || height == 0 || f.Width + inset > width || f.Height + inset > height {
            if place == Place::Middle {
                clear_middle_layout();
            }
            return None;
        }
        let offset = match place {
            Place::Middle => [(width - f.Width) / 2, (height - f.Height) / 2],
            Place::Corner => [inset, inset],
            Place::Top => [(width - f.Width) / 2, inset],
            Place::Pressure => [width - f.Width - inset, inset],
        };
        if place == Place::Middle
            && let Some(grid) = d.grid.as_ref()
        {
            let [ox, oy] = offset;
            let (fw, fh) = (width as f32, height as f32);
            set_middle_layout(MiddleLayout {
                rect: [
                    ox as f32 / fw,
                    oy as f32 / fh,
                    (ox + f.Width) as f32 / fw,
                    (oy + f.Height) as f32 / fh,
                ],
                grid: grid.clone(),
            });
        }
        Some(PanelCopy { buffer: buffer.clone(), footprint: *footprint, offset })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(column: u16, text: &str, tone: Tone) -> Span {
        Span { column, text: text.to_owned(), tone }
    }

    #[test]
    fn menu_panel_fits_1080p_at_scale_1_and_4k_at_scale_2() {
        let mut rows = vec![
            Row {
                band: Band::Title,
                spans: vec![
                    span(1, "设置", Tone::Heading),
                    span(56, "画面", Tone::TabActive),
                    span(66, "实验项", Tone::TabInactive),
                ],
            },
            Row {
                band: Band::Subhead { first: 0, visible: 14, total: 14 },
                spans: vec![span(1, "画面与超分辨率选项", Tone::Dim), span(73, "1/14", Tone::Value)],
            },
        ];
        for i in 0..14 {
            rows.push(Row {
                band: if i == 0 { Band::Selected } else { Band::Plain },
                spans: vec![
                    span(2, "超分辨率模式", if i == 0 { Tone::Heading } else { Tone::Text }),
                    span(34, "DLSS 质量", if i == 0 { Tone::ValueEdit } else { Tone::Value }),
                    span(60, "立即生效", match i % 3 {
                        0 => Tone::BadgeNow,
                        1 => Tone::BadgeLater,
                        _ => Tone::BadgeFixed,
                    }),
                ],
            });
        }
        rows.push(Row { band: Band::Rule, spans: Vec::new() });
        for _ in 0..5 {
            rows.push(Row { band: Band::Plain, spans: vec![span(1, "说明文字", Tone::Text)] });
        }
        rows.push(Row {
            band: Band::Footer,
            spans: vec![
                span(1, "↑↓", Tone::KeyCap),
                span(5, "选择", Tone::Dim),
                span(12, "←→", Tone::KeyCap),
                span(16, "翻页", Tone::Dim),
                span(24, "Enter", Tone::KeyCap),
                span(30, "修改", Tone::Dim),
                span(38, "F10", Tone::KeyCap),
                span(43, "关闭", Tone::Dim),
            ],
        });

        let panel = Panel { columns: 78, rows };
        let (w, h) = size(&panel, &Look::menu(1.0));
        assert_eq!(w, 898);
        assert!(h <= 1080, "menu height {h} exceeds 1080");
        assert_eq!(scale(&panel, 1920, 1080), 1.0);
        assert_eq!(scale(&panel, 3840, 2160), 2.0);

        let pic = raster(&panel, Look::menu(1.0));
        assert_eq!(pic.width, w);
        assert_eq!(pic.height, h);
        // Exterior corner pixel is the dark rounded-card bezel, while mid-top border is BORDER.
        assert_eq!(pic.pixels[0], CORNER_BEZEL);
        assert_eq!(pic.pixels[(pic.width / 2) as usize], BORDER);
        // Row y=1 in the middle sits inside the 3px cyan accent line.
        let mid_accent = pic.pixels[(pic.width + pic.width / 2) as usize];
        assert!(mid_accent[2] > 200, "expected cyan top accent bar, got {mid_accent:?}");
    }

    #[test]
    fn corner_hud_renders_head_bars_and_meter_with_rounded_frame() {
        let panel = Panel {
            columns: 32,
            rows: vec![
                Row {
                    band: Band::Head,
                    spans: vec![
                        span(0, "120", Tone::Heading),
                        span(0, "Output FPS", Tone::Dim),
                        span(0, "60", Tone::Value),
                        span(0, "Native FPS", Tone::Dim),
                        span(0, "16.7", Tone::Text),
                        span(0, "Frame time (ms)", Tone::Dim),
                    ],
                },
                Row {
                    band: Band::Bars(vec![(90, Tone::Value), (180, Tone::Fixed), (100, Tone::Value)]),
                    spans: Vec::new(),
                },
                Row {
                    band: Band::Meter {
                        parts: vec![(24_000, [56, 189, 248]), (12_000, [99, 102, 241])],
                        mark: Some(60_000),
                        thick: 6,
                    },
                    spans: Vec::new(),
                },
            ],
        };
        let pic = raster(&panel, Look::corner(0.875));
        assert!(pic.width > 200 && pic.height > 80);
        assert_eq!(pic.pixels[0], CORNER_BEZEL);
    }

    #[test]
    fn compact_and_full_fit_small_outputs_without_covering_menu_targets() {
        let mini = Panel {
            columns: 15,
            rows: vec![Row { band: Band::Compact, spans: vec![span(0, "101", Tone::Heading)] }],
        };
        let full = Panel {
            columns: 36,
            rows: vec![Row { band: Band::Plain, spans: Vec::new() }; 26],
        };
        for panel in [&mini, &full] {
            for (w, h) in [(960, 540), (1280, 720), (1920, 1080), (3840, 2160)] {
                let look = corner_look(panel, 3., w, h, 16).expect("must fit");
                let (a, b) = size(panel, &look);
                assert!(look.px(a) + look.px(16) <= w && look.px(b) + look.px(16) <= h);
            }
        }
        let view = raster(&mini, Look::corner(0.875));
        assert!(view.width <= 175 && view.height <= 60);
        assert!(corner_visible(None, 14, 371));
        assert!(corner_visible(Some(191), 14, view.width));
        assert!(!corner_visible(Some(191), 14, 371));
        assert!(corner_visible(Some(511), 14, 371));
        assert_eq!(PLACES[0], Place::Middle);
        assert_eq!(PLACES[1], Place::Corner);
    }

    #[test]
    fn panel_grid_and_middle_layout_track_rows_spans_and_lifecycle() {
        let panel = Panel {
            columns: 78,
            rows: vec![
                Row {
                    band: Band::Title,
                    spans: vec![
                        span(1, "Settings", Tone::Heading),
                        span(44, "Picture", Tone::TabActive),
                        span(56, "Controls", Tone::TabInactive),
                    ],
                },
                Row { band: Band::Rule, spans: Vec::new() },
                Row {
                    band: Band::Selected,
                    spans: vec![
                        span(1, "Vignette", Tone::Heading),
                        span(34, "‹ off ›", Tone::ValueEdit),
                    ],
                },
                Row {
                    band: Band::Footer,
                    spans: vec![span(1, "F10", Tone::KeyCap), span(5, "Close", Tone::Dim)],
                },
            ],
        };
        let (_, grid) = raster_with_grid(&panel, Look::menu(1.0));
        assert_eq!(grid.rows.len(), 4);
        assert_eq!(grid.spans.len(), 4);
        assert!(grid.spans[1].is_empty());
        assert_eq!(grid.spans[0].len(), 3);

        let mid_title_v = (grid.rows[0].0 + grid.rows[0].1) * 0.5;
        assert_eq!(grid.row_at(mid_title_v), Some(0));
        let tab1_mid_u = (grid.spans[0][2].u0 + grid.spans[0][2].u1) * 0.5;
        assert_eq!(grid.span_at(0, tab1_mid_u).map(|(i, s)| (i, s.tone)), Some((2, Tone::TabInactive)));

        let layout = MiddleLayout { rect: [0.25, 0.2, 0.75, 0.8], grid: grid.clone() };
        assert_eq!(layout.panel_uv(0.1, 0.5), None);
        assert_eq!(layout.panel_uv(0.5, 0.5), Some((0.5, 0.5)));

        show(panel.clone());
        set_middle_layout(layout.clone());
        assert_eq!(middle_layout(), Some(layout.clone()));
        // Same-sized in-place update keeps layout active until next present refreshes it.
        show(panel);
        assert_eq!(middle_layout(), Some(layout));
        // Hiding clears middle_layout immediately.
        hide();
        assert_eq!(middle_layout(), None);
    }
}
