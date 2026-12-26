//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A and B and the shoulders, by the keyboard's
//! arrows, Enter, Escape, Tab and the page keys, or directly with the mouse
//! (hover to select rows, click tabs, left/right-click rows to step values,
//! drag engine sliders and scroll the wheel to move through the list). While it is open, and until
//! closing inputs are let go after it closes (bounded by [`SWALLOW_MAX`]),
//! the title is given no pad or keyboard input. Drawn by `kn_gpu::overlay`.

mod sliders;
#[cfg(test)]
mod slider_tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kn_game::settings::{EngineGroup, Page, Target, When};
use kn_gpu::overlay::{self, Band, MiddleLayout, Panel, Row, Span, Tone};

use crate::story::{Deck, Tool};
use super::{MENU_OPEN, Pick, QUEUED, State, file, save, state};
use crate::modules::gameinput::mouse::{self, AutoCenterMode};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: F7 switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Upper bound on post-close input swallowing: long enough for a slow
/// controller close chord (e.g. holding View+Menu for ~1 s so View does not
/// leak into the title and open the map), yet short enough that a stuck key or
/// button cannot permanently lock out input devices (#1254).
pub(crate) const SWALLOW_MAX: Duration = Duration::from_secs(2);

/// Tracks every digital input held when closing the F10 menu so held
/// keys/buttons are swallowed until released or [`SWALLOW_MAX`] elapses.
/// Analog stick/trigger drift or unrelated inputs pressed after close cannot
/// hold input blocked (#1254).
#[derive(Clone, Debug)]
pub(crate) struct Swallow {
    actions: u32,
    pad_buttons: u32,
    vks: Vec<u8>,
    deadline: Instant,
}

impl Swallow {
    pub(crate) fn start(actions: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> Self {
        Self {
            actions,
            pad_buttons,
            vks: raw_vks.to_vec(),
            deadline: now + SWALLOW_MAX,
        }
    }

    fn any_held(&self, held: u32, pad_buttons: u32, raw_vks: &[u8]) -> bool {
        (held & self.actions) != 0
            || (pad_buttons & self.pad_buttons) != 0
            || self.vks.iter().any(|vk| raw_vks.contains(vk))
    }

    pub(crate) fn active(&self, held: u32, pad_buttons: u32, raw_vks: &[u8], now: Instant) -> bool {
        if now >= self.deadline {
            return false;
        }
        self.any_held(held, pad_buttons, raw_vks)
    }
}

const COLUMNS: u16 = 78;
/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 13;
const FIRST_ITEM_ROW: usize = 2;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 34;
const WHEN_AT: u16 = 60;
/// Rows of the selected option's description.
const ABOUT_ROWS: usize = 2;
const WHEEL_DETENT: i32 = 120;

// Focus, capture and size messages can be sent synchronously by Win32
// during an unrelated settings change. Never re-enter STATE on those paths.
static CANCEL_DRAG: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuTab {
    Picture = 0,
    Controls = 1,
    Untested = 2,
    Story = 3,
}

const TABS: [MenuTab; 4] = [MenuTab::Picture, MenuTab::Controls, MenuTab::Untested, MenuTab::Story];
const PAGE_COUNT: usize = TABS.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlItem {
    DarnerMouse,
    MouseSensitivity,
    AimSensitivity,
    InvertY,
    WheelInvert,
    ScrollScopeZoom,
    ScopeSensitivity,
    SmoothSteering,
    KeyboardDriving,
    VehicleAutoCenter,
    VehicleAutoCenterDelay,
}

const CONTROL_ITEMS: [ControlItem; 11] = [
    ControlItem::DarnerMouse,
    ControlItem::MouseSensitivity,
    ControlItem::AimSensitivity,
    ControlItem::InvertY,
    ControlItem::WheelInvert,
    ControlItem::ScrollScopeZoom,
    ControlItem::ScopeSensitivity,
    ControlItem::SmoothSteering,
    ControlItem::KeyboardDriving,
    ControlItem::VehicleAutoCenter,
    ControlItem::VehicleAutoCenterDelay,
];

const MOUSE_SENS_CHOICES: [f32; 9] = [0.25, 0.50, 0.75, 1.00, 1.25, 1.50, 2.00, 2.50, 3.00];
const AIM_SENS_CHOICES: [f32; 19] = [
    0.10, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.45, 0.50, 0.55,
    0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90, 0.95, 1.00,
];
const SCOPE_SENS_CHOICES: [f32; 8] = [0.25, 0.50, 0.75, 1.00, 1.25, 1.50, 1.75, 2.00];
const AUTO_CENTER_DELAY_CHOICES: [f32; 5] = [0.5, 1.0, 1.5, 2.0, 2.5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EngineTool {
    CategoryFilter,
    QualityPreset,
}

const ENGINE_TOOLS: [EngineTool; 2] = [
    EngineTool::CategoryFilter,
    EngineTool::QualityPreset,
];

const ENGINE_FILTER_COUNT: usize = 7;
const ENGINE_PRESET_COUNT: usize = 5;

const PRESET_FPS_BOOST: &[(&str, &str)] = &[
    ("volumetrics_quality", "medium"),
    ("volumetrics_lighting_quality", "low"),
    ("water_quality", "high"),
    ("water_reflection_res_x", "256"),
    ("water_reflection_res_y", "128"),
    ("shadow_soft_shadows", "medium"),
    ("shadow_grass_shadows", "low"),
    ("shadow_alpha_shadow_quality", "low"),
    ("hair_simulation_quality", "medium"),
    ("ssro_sample_count", "1"),
    ("grass_lod", "0.75"),
    ("small_cull_threshold", "2"),
    ("particle_quality", "low"),
];

const PRESET_PC_HIGH: &[(&str, &str)] = &[
    ("lighting_quality", "high"),
    ("volumetrics_quality", "ultra"),
    ("volumetrics_lighting_quality", "high"),
    ("water_reflection_res_x", "1024"),
    ("water_reflection_res_y", "512"),
    ("tree_quality", "high"),
    ("imposter_quality", "high"),
    ("directional_screen_space_shadow_quality", "2"),
    ("world_height_shadow_quality", "2"),
    ("vehicle_hd_count", "4"),
    ("max_tex_upgrades_per_frame", "10"),
    ("manual_mip_bias", "-0.5"),
];

const PRESET_PC_ULTRA: &[(&str, &str)] = &[
    ("directional_shadow_quality", "ultra"),
    ("local_shadow_quality", "ultra"),
    ("shadow_soft_shadows", "ultra"),
    ("directional_screen_space_shadow_quality", "3"),
    ("world_height_shadow_quality", "3"),
    ("shadow_grass_shadows", "ultra"),
    ("shadow_long_shadows", "on"),
    ("lighting_quality", "ultra"),
    ("volumetrics_lighting_quality", "ultra"),
    ("timecycle_quality", "ultra"),
    ("water_lighting_quality", "ultra"),
    ("water_reflection_res_x", "1024"),
    ("water_reflection_res_y", "512"),
    ("water_tessellation_quality", "ultra"),
    ("mirror_quality", "ultra"),
    ("ssro_sample_count", "4"),
    ("tree_quality", "ultra"),
    ("imposter_quality", "ultra"),
    ("lod_scale", "1.5"),
    ("grass_lod", "1.5"),
    ("vehicle_hd_count", "4"),
    ("particle_quality", "ultra"),
    ("tessellation", "ultra"),
    ("decal_quality", "ultra"),
    ("pom_quality", "ultra"),
    ("subsurface_scatter_quality", "ultra"),
    ("fur_display_quality", "ultra"),
    ("weapon_max_texture_quality", "ultra"),
    ("max_tex_upgrades_per_frame", "20"),
    ("manual_mip_bias", "-0.5"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Opt(usize),
    Control(ControlItem),
    EngineTool(EngineTool),
    Story(Tool),
}

fn nearest_f32_index(choices: &[f32], value: f32) -> usize {
    choices
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            ((*a - value).abs())
                .partial_cmp(&((*b - value).abs()))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map_or(0, |(idx, _)| idx)
}

impl ControlItem {
    fn key(self) -> &'static str {
        match self {
            Self::DarnerMouse => "darner_mouse",
            Self::MouseSensitivity => "mouse_sensitivity",
            Self::AimSensitivity => "aim_sensitivity",
            Self::InvertY => "invert_y",
            Self::WheelInvert => "wheel_invert",
            Self::ScrollScopeZoom => "scroll_scope_zoom",
            Self::ScopeSensitivity => "scope_sensitivity",
            Self::SmoothSteering => "smooth_steering",
            Self::KeyboardDriving => "keyboard_driving",
            Self::VehicleAutoCenter => "vehicle_auto_center",
            Self::VehicleAutoCenterDelay => "vehicle_auto_center_delay",
        }
    }

    fn fallback_label(self) -> &'static str {
        match self {
            Self::DarnerMouse => "Mouse and keyboard (1:1 camera)",
            Self::MouseSensitivity => "Mouse sensitivity",
            Self::AimSensitivity => "Right-click aim sensitivity",
            Self::InvertY => "Invert mouse Y",
            Self::WheelInvert => "Invert scroll wheel",
            Self::ScrollScopeZoom => "Mouse wheel zooms scopes",
            Self::ScopeSensitivity => "Scope sensitivity",
            Self::SmoothSteering => "Smooth keyboard steering",
            Self::KeyboardDriving => "Keyboard driving (W / S)",
            Self::VehicleAutoCenter => "Vehicle camera auto-center",
            Self::VehicleAutoCenterDelay => "Vehicle auto-center delay",
        }
    }

    fn fallback_about(self) -> &'static str {
        match self {
            Self::DarnerMouse => {
                "Turns the camera 1:1 with raw mouse input. Click the window to capture; F6 releases; [ and ] adjust sensitivity live."
            }
            Self::MouseSensitivity => {
                "Overall mouse look speed multiplier, saved to controls.ini and applied immediately."
            }
            Self::AimSensitivity => {
                "On foot, hold the right mouse button for slower look. Default 0.60x; 1.00x restores normal speed. Zoom uses its own setting."
            }
            Self::InvertY => {
                "Inverts vertical mouse look (up pitches down, down pitches up)."
            }
            Self::WheelInvert => {
                "Reverses cycling and zoom only. Tap F5 for trigger pressure; hold F5 to scroll text. Fishing: A/D steer, down to reel, up to stop. Alt assist."
            }
            Self::ScrollScopeZoom => {
                "While aiming through a sniper or marksman rifle scope, scrolling the mouse wheel steps magnification in and out instead of cycling weapons. Game build 1.0.2.1 only."
            }
            Self::ScopeSensitivity => {
                "Extra mouse turn-speed multiplier while aiming through a zoomed sniper or marksman scope (on top of automatic optical magnification scaling)."
            }
            Self::SmoothSteering => {
                "Progressively ramps keyboard A / D vehicle steering (120 ms exponential curve with instant deadzone lift and fast centering) instead of snapping to full lock."
            }
            Self::KeyboardDriving => {
                "W / S drive and brake. Shift / Ctrl operate the boom or lean without throttle. Hold Alt for dual-stick minigames."
            }
            Self::VehicleAutoCenter => {
                "Follow-camera auto-centering in vehicles: on keeps stock centering, auto holds the camera free after mouse movement before centering, and off disables auto-centering. F8 cycles live."
            }
            Self::VehicleAutoCenterDelay => {
                "How long the vehicle camera stays free after moving the mouse when Vehicle camera auto-center is set to auto (0.5 s to 2.5 s)."
            }
        }
    }

    fn label(self) -> &'static str {
        let key = format!("setting.{}.label", self.key());
        kn_core::i18n::lookup(&key).unwrap_or_else(|| self.fallback_label())
    }

    fn about(self) -> &'static str {
        let key = format!("setting.{}.about", self.key());
        kn_core::i18n::lookup(&key).unwrap_or_else(|| self.fallback_about())
    }

    fn env_lock(self, s: &State) -> Option<(&'static str, String)> {
        match self {
            Self::DarnerMouse => s
                .opts
                .iter()
                .find(|o| o.def.target == Target::DarnerMouse)
                .and_then(|o| Some((o.def.env?, o.env.as_ref()?.0.clone()))),
            Self::SmoothSteering if mouse::smooth_steering_env_locked() => {
                let text = if mouse::smooth_steering_enabled() {
                    kn_core::i18n::text("menu.choice.on").to_owned()
                } else {
                    kn_core::i18n::text("menu.choice.off").to_owned()
                };
                Some(("KN_SMOOTH_STEERING", text))
            }
            _ => None,
        }
    }

    fn choice_count(self, s: &State) -> usize {
        match self {
            Self::DarnerMouse => s
                .opts
                .iter()
                .find(|o| o.def.target == Target::DarnerMouse)
                .map_or(2, |o| o.def.choices.len() + 1),
            Self::MouseSensitivity => MOUSE_SENS_CHOICES.len(),
            Self::AimSensitivity => AIM_SENS_CHOICES.len(),
            Self::InvertY
            | Self::WheelInvert
            | Self::ScrollScopeZoom
            | Self::SmoothSteering
            | Self::KeyboardDriving => 2,
            Self::ScopeSensitivity => SCOPE_SENS_CHOICES.len(),
            Self::VehicleAutoCenter => 3,
            Self::VehicleAutoCenterDelay => AUTO_CENTER_DELAY_CHOICES.len(),
        }
    }

    fn current_index(self, s: &State) -> usize {
        match self {
            Self::DarnerMouse => s
                .opts
                .iter()
                .find(|o| o.def.target == Target::DarnerMouse)
                .map_or(usize::from(crate::modules::gameinput::mnk::enabled()), |o| {
                    index(o.wanted)
                }),
            Self::MouseSensitivity => {
                nearest_f32_index(&MOUSE_SENS_CHOICES, mouse::sensitivity())
            }
            Self::AimSensitivity => nearest_f32_index(&AIM_SENS_CHOICES, mouse::aim_sensitivity()),
            Self::InvertY => usize::from(mouse::invert_y()),
            Self::WheelInvert => usize::from(mouse::wheel_invert()),
            Self::ScrollScopeZoom => usize::from(mouse::scroll_scope_zoom()),
            Self::ScopeSensitivity => {
                nearest_f32_index(&SCOPE_SENS_CHOICES, mouse::scope_sensitivity())
            }
            Self::SmoothSteering => usize::from(mouse::smooth_steering_enabled()),
            Self::KeyboardDriving => usize::from(mouse::keyboard_driving_wanted()),
            Self::VehicleAutoCenter => match mouse::vehicle_auto_center_mode() {
                AutoCenterMode::On => 0,
                AutoCenterMode::Auto => 1,
                AutoCenterMode::Off => 2,
            },
            Self::VehicleAutoCenterDelay => nearest_f32_index(
                &AUTO_CENTER_DELAY_CHOICES,
                mouse::vehicle_auto_center_delay(),
            ),
        }
    }

    fn display_choice_at(self, s: &State, idx: usize) -> String {
        let on_off = |i: usize| {
            let k = if i == 0 {
                "menu.choice.off"
            } else {
                "menu.choice.on"
            };
            kn_core::i18n::text(k).to_owned()
        };
        match self {
            Self::DarnerMouse => {
                if let Some(o) = s.opts.iter().find(|o| o.def.target == Target::DarnerMouse) {
                    o.display_text(pick(idx))
                } else {
                    on_off(idx)
                }
            }
            Self::MouseSensitivity => {
                let v = MOUSE_SENS_CHOICES
                    .get(idx)
                    .copied()
                    .unwrap_or(1.0);
                format!("{v:.2}x")
            }
            Self::AimSensitivity => {
                let v = AIM_SENS_CHOICES.get(idx).copied().unwrap_or(mouse::DEFAULT_AIM_SENS);
                format!("{v:.2}x")
            }
            Self::InvertY
            | Self::WheelInvert
            | Self::ScrollScopeZoom
            | Self::SmoothSteering
            | Self::KeyboardDriving => on_off(idx),
            Self::ScopeSensitivity => {
                let v = SCOPE_SENS_CHOICES
                    .get(idx)
                    .copied()
                    .unwrap_or(1.0);
                format!("{v:.2}x")
            }
            Self::VehicleAutoCenter => match idx {
                1 => kn_core::i18n::text("menu.choice.auto").to_owned(),
                2 => kn_core::i18n::text("menu.choice.off").to_owned(),
                _ => kn_core::i18n::text("menu.choice.on").to_owned(),
            },
            Self::VehicleAutoCenterDelay => {
                let v = AUTO_CENTER_DELAY_CHOICES
                    .get(idx)
                    .copied()
                    .unwrap_or(1.5);
                let unit = kn_core::i18n::lookup("menu.unit.seconds").unwrap_or("s");
                format!("{v:.1}{unit}")
            }
        }
    }

    fn apply_index(self, s: &mut State, idx: usize) {
        match self {
            Self::DarnerMouse => {
                if let Some(pos) = s
                    .opts
                    .iter()
                    .position(|o| o.def.target == Target::DarnerMouse)
                {
                    change(s, pos, pick(idx));
                } else {
                    crate::modules::gameinput::mnk::set_enabled(idx != 0);
                }
            }
            Self::MouseSensitivity => {
                if let Some(&v) = MOUSE_SENS_CHOICES.get(idx) {
                    mouse::set_sensitivity(v);
                }
            }
            Self::AimSensitivity => {
                if let Some(&v) = AIM_SENS_CHOICES.get(idx) {
                    mouse::set_aim_sensitivity(v);
                }
            }
            Self::InvertY => mouse::set_invert_y(idx != 0),
            Self::WheelInvert => mouse::set_wheel_invert(idx != 0),
            Self::ScrollScopeZoom => mouse::set_scroll_scope_zoom(idx != 0),
            Self::ScopeSensitivity => {
                if let Some(&v) = SCOPE_SENS_CHOICES.get(idx) {
                    mouse::set_scope_sensitivity(v);
                }
            }
            Self::SmoothSteering => mouse::set_smooth_steering(idx != 0),
            Self::KeyboardDriving => mouse::set_keyboard_driving(idx != 0),
            Self::VehicleAutoCenter => {
                let mode = match idx {
                    1 => AutoCenterMode::Auto,
                    2 => AutoCenterMode::Off,
                    _ => AutoCenterMode::On,
                };
                mouse::set_vehicle_auto_center_mode(mode);
            }
            Self::VehicleAutoCenterDelay => {
                if let Some(&v) = AUTO_CENTER_DELAY_CHOICES.get(idx) {
                    mouse::set_vehicle_auto_center_delay(v);
                }
            }
        }
    }
}

fn filter_group(filter_idx: usize) -> Option<EngineGroup> {
    match filter_idx {
        1 => Some(EngineGroup::Shadows),
        2 => Some(EngineGroup::Lighting),
        3 => Some(EngineGroup::WaterReflections),
        4 => Some(EngineGroup::DetailFoliage),
        5 => Some(EngineGroup::Textures),
        6 => Some(EngineGroup::EffectsGpu),
        _ => None,
    }
}

fn is_visible_engine_opt(def: &kn_game::settings::Setting) -> bool {
    def.page == Page::Untested && def.group != Some(EngineGroup::Hidden)
}

fn visible_engine_count(s: &State) -> usize {
    s.opts.iter().filter(|o| is_visible_engine_opt(o.def)).count()
}

fn preset_overrides(preset_idx: usize) -> Option<&'static [(&'static str, &'static str)]> {
    match preset_idx {
        1 => Some(&[]),
        2 => Some(PRESET_FPS_BOOST),
        3 => Some(PRESET_PC_HIGH),
        4 => Some(PRESET_PC_ULTRA),
        _ => None,
    }
}

fn expected_preset_pick(def: &kn_game::settings::Setting, overrides: &[(&str, &str)]) -> Pick {
    let text = overrides
        .iter()
        .find_map(|&(k, v)| (k == def.key).then_some(v))?;
    def.choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(text))
}

fn matches_engine_preset(s: &State, preset_idx: usize) -> bool {
    let Some(overrides) = preset_overrides(preset_idx) else {
        return false;
    };
    let mut any = false;
    for opt in &s.opts {
        if !is_visible_engine_opt(opt.def) || opt.env.is_some() {
            continue;
        }
        any = true;
        if opt.wanted != expected_preset_pick(opt.def, overrides) {
            return false;
        }
    }
    any
}

fn detect_engine_preset(s: &State) -> usize {
    if (1..ENGINE_PRESET_COUNT).contains(&s.menu.engine_preset)
        && matches_engine_preset(s, s.menu.engine_preset)
    {
        return s.menu.engine_preset;
    }
    for idx in 1..ENGINE_PRESET_COUNT {
        if matches_engine_preset(s, idx) {
            return idx;
        }
    }
    0
}

fn apply_engine_preset(s: &mut State, preset_idx: usize) {
    let Some(overrides) = preset_overrides(preset_idx) else {
        s.menu.engine_preset = detect_engine_preset(s);
        return;
    };
    let mut changed_count = 0usize;
    let mut skipped_env = 0usize;
    let mut any_queued = false;
    let mut any_next_start = false;
    let mut lod_changed = false;

    for opt in &mut s.opts {
        let def = opt.def;
        if !is_visible_engine_opt(def) {
            continue;
        }
        if opt.env.is_some() {
            skipped_env += 1;
            continue;
        }
        let to = expected_preset_pick(def, overrides);
        if opt.wanted == to {
            continue;
        }
        opt.wanted = to;
        let text = to.map_or("default", |i| def.choices[i].text);
        s.file.set(def.key, text, def.page);
        changed_count += 1;
        if def.key == super::LOD_KEY {
            lod_changed = true;
        }
        if def.when == When::Now && s.live {
            opt.queued = Some(to);
            any_queued = true;
        } else {
            opt.queued = None;
            any_next_start = true;
        }
    }

    s.menu.engine_preset = preset_idx;
    if any_next_start {
        s.menu.note = Some(kn_core::i18n::text("menu.note.preset_some_next_start").to_owned());
    }

    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };

    if any_queued {
        super::PRESET_SETTLE_ASKS.store(super::PRESET_SETTLE_WINDOW, Ordering::Release);
        QUEUED.store(true, Ordering::Release);
    }
    if lod_changed {
        super::sync_lod_want(s);
    }

    println!(
        "settings       menu: engine preset #{preset_idx} applied ({changed_count} changed, {skipped_env} env-locked skipped); {saved}"
    );
}

impl EngineTool {
    fn key(self) -> &'static str {
        match self {
            Self::CategoryFilter => "engine_filter",
            Self::QualityPreset => "engine_preset",
        }
    }

    fn fallback_label(self) -> &'static str {
        match self {
            Self::CategoryFilter => "Category Filter",
            Self::QualityPreset => "Engine Quality Preset",
        }
    }

    fn fallback_about(self) -> &'static str {
        match self {
            Self::CategoryFilter => {
                "Filters the engine graphics list by rendering subsystem so you can inspect shadows, volumetrics, water, LOD distances, textures, or GPU effects without scrolling through all 77 parameters."
            }
            Self::QualityPreset => {
                "Applies a curated one-click engine preset across all unlocked subsystems and saves settings.ini in a single write: stock Xbox Series X defaults, FPS Boost, PC High, or PC Ultra+."
            }
        }
    }

    fn label(self) -> &'static str {
        let key = format!("setting.{}.label", self.key());
        kn_core::i18n::lookup(&key).unwrap_or_else(|| self.fallback_label())
    }

    fn about(self) -> &'static str {
        let key = format!("setting.{}.about", self.key());
        kn_core::i18n::lookup(&key).unwrap_or_else(|| self.fallback_about())
    }

    fn choice_count(self) -> usize {
        match self {
            Self::CategoryFilter => ENGINE_FILTER_COUNT,
            Self::QualityPreset => ENGINE_PRESET_COUNT,
        }
    }

    fn current_index(self, s: &State) -> usize {
        match self {
            Self::CategoryFilter => s.menu.engine_filter.min(ENGINE_FILTER_COUNT - 1),
            Self::QualityPreset => detect_engine_preset(s),
        }
    }

    fn display_choice_at(self, s: &State, idx: usize) -> String {
        match self {
            Self::CategoryFilter => match idx {
                0 => {
                    let count = visible_engine_count(s);
                    if kn_core::i18n::lookup("menu.engine_filter.all").is_some() {
                        kn_core::i18n::format("menu.engine_filter.all", &[&count])
                    } else {
                        format!("All ({count})")
                    }
                }
                1 => kn_core::i18n::lookup("menu.engine_filter.shadows")
                    .unwrap_or("Shadows & RT")
                    .to_owned(),
                2 => kn_core::i18n::lookup("menu.engine_filter.lighting")
                    .unwrap_or("Lighting & Fog")
                    .to_owned(),
                3 => kn_core::i18n::lookup("menu.engine_filter.water")
                    .unwrap_or("Water & Reflections")
                    .to_owned(),
                4 => kn_core::i18n::lookup("menu.engine_filter.detail")
                    .unwrap_or("Detail & Foliage")
                    .to_owned(),
                5 => kn_core::i18n::lookup("menu.engine_filter.textures")
                    .unwrap_or("Textures & Streaming")
                    .to_owned(),
                _ => kn_core::i18n::lookup("menu.engine_filter.effects")
                    .unwrap_or("Effects, Hair & GPU")
                    .to_owned(),
            },
            Self::QualityPreset => match idx {
                0 => kn_core::i18n::lookup("menu.engine_preset.custom")
                    .unwrap_or("Custom / Current")
                    .to_owned(),
                1 => kn_core::i18n::lookup("menu.engine_preset.series_x")
                    .unwrap_or("Console (Series X)")
                    .to_owned(),
                2 => kn_core::i18n::lookup("menu.engine_preset.fps_boost")
                    .unwrap_or("FPS Boost")
                    .to_owned(),
                3 => kn_core::i18n::lookup("menu.engine_preset.pc_high")
                    .unwrap_or("PC High")
                    .to_owned(),
                _ => kn_core::i18n::lookup("menu.engine_preset.pc_ultra")
                    .unwrap_or("PC Ultra+")
                    .to_owned(),
            },
        }
    }

    fn apply_index(self, s: &mut State, idx: usize) {
        match self {
            Self::CategoryFilter => {
                s.menu.engine_filter = idx.min(ENGINE_FILTER_COUNT - 1);
                let page = MenuTab::Untested as usize;
                let len = items_on_page(s, page).len();
                keep_cursor_in_view(&mut s.menu, page, len);
            }
            Self::QualityPreset => {
                apply_engine_preset(s, idx.min(ENGINE_PRESET_COUNT - 1));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Menu {
    story: Deck,
    open: bool,
    page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    cursor: [usize; PAGE_COUNT],
    top: [usize; PAGE_COUNT],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default for `Opt`, or choice index for `Control` / `EngineTool`).
    edit: Option<usize>,
    /// Mouse-only slider preview, committed once on release.
    drag: Option<sliders::Drag>,
    /// Active subsystem filter index on [`MenuTab::Untested`] (`0` = All).
    engine_filter: usize,
    /// Last applied preset index on [`MenuTab::Untested`] (`0` = Custom / Current).
    engine_preset: usize,
    /// Accumulated sub-detent mouse wheel units while open.
    wheel_accum: i32,
    /// What was held at the last poll.
    held: u32,
    /// Digital gamepad button bitmask from the current poll (for targeted close swallow).
    last_pad_buttons: u32,
    /// Raw keyboard virtual keys from the current poll (for targeted close swallow).
    last_vks: Vec<u8>,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title ignores everything held at close until released (bounded by `SWALLOW_MAX`).
    swallow: Option<Swallow>,
    /// A line for the next panel (a refused change).
    note: Option<String>,
}

impl Menu {
    fn pages(&self) -> usize {
        if self.story.visible() { PAGE_COUNT } else { PAGE_COUNT - 1 }
    }
}

/// The items of tab `page`.
fn items_on_page(s: &State, page: usize) -> Vec<Item> {
    match TABS[page.min(s.menu.pages() - 1)] {
        MenuTab::Picture => (0..s.opts.len())
            .filter(|&i| s.opts[i].def.page == Page::Picture)
            .map(Item::Opt)
            .collect(),
        MenuTab::Story => s.menu.story.rows().into_iter().map(Item::Story).collect(),
        MenuTab::Controls => CONTROL_ITEMS
            .into_iter()
            .flat_map(|c| {
                let extra = (c == ControlItem::AimSensitivity && s.menu.story.visible())
                    .then_some(Item::Story(Tool::Strength));
                std::iter::once(Item::Control(c)).chain(extra)
            })
            .chain(
                (0..s.opts.len())
                    .filter(|&i| s.opts[i].def.page == Page::Controls)
                    .map(Item::Opt),
            )
            .collect(),
        MenuTab::Untested => {
            let group_filter = filter_group(s.menu.engine_filter);
            ENGINE_TOOLS
                .into_iter()
                .map(Item::EngineTool)
                .chain((0..s.opts.len()).filter_map(|i| {
                    let def = s.opts[i].def;
                    if !is_visible_engine_opt(def) {
                        return None;
                    }
                    if let Some(group) = group_filter
                        && def.group != Some(group)
                    {
                        return None;
                    }
                    Some(Item::Opt(i))
                }))
                .collect()
        }
    }
}

fn item_choice_count(s: &State, item: Item) -> usize {
    match item {
        Item::Opt(o) => s.opts[o].def.choices.len() + 1,
        Item::Control(c) => c.choice_count(s),
        Item::EngineTool(t) => t.choice_count(),
        Item::Story(t) => s.menu.story.count(t),
    }
}

fn item_current_index(s: &State, item: Item) -> usize {
    match item {
        Item::Opt(o) => index(s.opts[o].wanted),
        Item::Control(c) => c.current_index(s),
        Item::EngineTool(t) => t.current_index(s),
        Item::Story(t) => s.menu.story.current(t),
    }
}

fn item_env_lock(s: &State, item: Item) -> Option<(&'static str, String)> {
    match item {
        Item::Opt(o) => {
            let (text, _) = s.opts[o].env.as_ref()?;
            let var = s.opts[o].def.env.unwrap_or(s.opts[o].def.key);
            Some((var, text.clone()))
        }
        Item::Control(c) => c.env_lock(s),
        Item::EngineTool(_) | Item::Story(_) => None,
    }
}

fn apply_item_index(s: &mut State, item: Item, idx: usize) {
    match item {
        Item::Opt(o) => change(s, o, pick(idx)),
        Item::Control(c) => c.apply_index(s, idx),
        Item::EngineTool(t) => t.apply_index(s, idx),
        Item::Story(t) => s.menu.story.apply(t, idx),
    }
}

fn step_item_direct(s: &mut State, item: Item, step: isize) {
    if let Some((var, _)) = item_env_lock(s, item) {
        s.menu.note = Some(kn_core::i18n::format("menu.note.fixed_by_env", &[&var]));
        return;
    }
    if let Item::Story(tool) = item && tool.action() {
        if step > 0 {
            s.menu.story.trigger(tool);
            if tool == Tool::TrainingPage {
                let page = s.menu.page;
                s.menu.cursor[page] = 0;
                s.menu.top[page] = 0;
                s.menu.edit = None;
                s.menu.note = None;
            }
        } else {
            s.menu.story.disarm();
        }
        return;
    }
    let n = item_choice_count(s, item);
    if n == 0 {
        return;
    }
    let cur = item_current_index(s, item);
    let next = if item == Item::EngineTool(EngineTool::QualityPreset) {
        if cur == 0 {
            if step >= 0 { 1 } else { ENGINE_PRESET_COUNT - 1 }
        } else {
            let zero_based = (cur - 1) as isize;
            let count = (ENGINE_PRESET_COUNT - 1) as isize;
            (zero_based + step).rem_euclid(count) as usize + 1
        }
    } else {
        (cur as isize + step).rem_euclid(n as isize) as usize
    };
    s.menu.note = None;
    apply_item_index(s, item, next);
}

fn keep_cursor_in_view(menu: &mut Menu, page: usize, list_len: usize) {
    if list_len == 0 {
        menu.cursor[page] = 0;
        menu.top[page] = 0;
        return;
    }
    let at = menu.cursor[page].min(list_len - 1);
    menu.cursor[page] = at;
    let max_top = list_len.saturating_sub(VISIBLE);
    let top = &mut menu.top[page];
    if *top > max_top {
        *top = max_top;
    }
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

/// Where `pick` stands in an option's picks: the default first.
fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the menu is shown (mouse and keyboard lets the mouse go while it is).
pub fn is_open() -> bool {
    MENU_OPEN.load(Ordering::Acquire)
}

/// Hovering over the F10 settings overlay highlights/selects the hovered row.
pub fn on_mouse_move(nx: f32, ny: f32) {
    on_mouse_motion(nx, ny, false);
}

/// The Win32 button mask also cancels a lost release outside the window.
pub(crate) fn on_mouse_motion(nx: f32, ny: f32, held: bool) {
    if !is_open() {
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    if !s.menu.open {
        return;
    }
    if s.menu.drag.is_some() {
        if sliders::motion(&mut s.menu, nx, held && !CANCEL_DRAG.load(Ordering::Acquire)) {
            show(s);
        }
        return;
    }
    let Some(layout) = overlay::middle_layout() else { return };
    let Some((u, v)) = layout.panel_uv(nx, ny) else {
        return;
    };
    if u >= 1.0 - layout.grid.margin_u * 0.6 {
        return; // The scroll rail is not a setting.
    }
    let Some(row_idx) = layout.grid.row_at(v) else {
        return;
    };
    if !(FIRST_ITEM_ROW..FIRST_ITEM_ROW + VISIBLE).contains(&row_idx) {
        return;
    }
    let slot = row_idx - FIRST_ITEM_ROW;
    if s.menu.edit.is_some() {
        return;
    }
    let page = s.menu.page;
    let list = items_on_page(s, page);
    let target = s.menu.top[page] + slot;
    if target < list.len() && s.menu.cursor[page] != target {
        s.menu.story.disarm();
        s.menu.cursor[page] = target;
        s.menu.note = None;
        show(s);
    }
}

/// None is a lost pointer/focus, never an implicit commit.
pub(crate) fn on_mouse_release(x: Option<f32>) {
    if !is_open() {
        return;
    }
    let Some(nx) = x else {
        CANCEL_DRAG.store(true, Ordering::Release);
        return;
    };
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    if s.menu.open && s.menu.drag.is_some() {
        if CANCEL_DRAG.swap(false, Ordering::AcqRel) {
            s.menu.drag = None;
        } else {
            sliders::release(s, nx);
        }
        show(s);
    }
}

fn handle_mouse_click_in_layout(s: &mut State, layout: &MiddleLayout, nx: f32, ny: f32) -> bool {
    // A new press also abandons any unpaired mouse-down outside the window.
    let cancelled = s.menu.drag.take().is_some();
    handle_press(s, layout, nx, ny) || cancelled
}

fn handle_press(s: &mut State, layout: &MiddleLayout, nx: f32, ny: f32) -> bool {
    let Some((u, v)) = layout.panel_uv(nx, ny) else {
        return false;
    };
    let Some(row_idx) = layout.grid.row_at(v) else {
        return false;
    };

    // Row 0: actual title-bar tab pills, including the optional story profile.
    if row_idx == 0 {
        if let Some(spans) = layout.grid.spans.first() {
            for (tab_idx, tab_span) in spans.iter().skip(1).take(s.menu.pages()).enumerate() {
                if u >= tab_span.u0 && u <= tab_span.u1 {
                    if s.menu.page != tab_idx || s.menu.edit.is_some() {
                        s.menu.story.disarm();
                        s.menu.page = tab_idx;
                        s.menu.edit = None;
                        s.menu.note = None;
                        let len = items_on_page(s, tab_idx).len();
                        keep_cursor_in_view(&mut s.menu, tab_idx, len);
                        return true;
                    }
                    return false;
                }
            }
        }
        return false;
    }

    // Setting rows (`FIRST_ITEM_ROW .. FIRST_ITEM_ROW + VISIBLE`).
    if (FIRST_ITEM_ROW..FIRST_ITEM_ROW + VISIBLE).contains(&row_idx) {
        let page = s.menu.page;
        let list = items_on_page(s, page);
        // The narrow track to the right of the rows only navigates. A
        // click there should never change the option underneath the cursor.
        if u >= 1.0 - layout.grid.margin_u * 0.6 {
            if list.len() <= VISIBLE || s.menu.edit.is_some() {
                return false;
            }
            let start = layout.grid.rows[FIRST_ITEM_ROW].0;
            let Some(&(_, end)) = layout.grid.rows.get(FIRST_ITEM_ROW + VISIBLE - 1) else {
                return false;
            };
            let frac = ((v - start) / (end - start).max(f32::EPSILON)).clamp(0., 1.);
            let index = (frac * list.len() as f32) as usize;
            s.menu.cursor[page] = index.min(list.len() - 1);
            s.menu.top[page] = index.saturating_sub(VISIBLE / 2).min(list.len() - VISIBLE);
            s.menu.note = None;
            return true;
        }
        let target = s.menu.top[page] + (row_idx - FIRST_ITEM_ROW);
        let Some(&item) = list.get(target) else {
            return false;
        };

        if let Some(changed) = sliders::press(s, layout, row_idx, item, u) {
            return changed;
        }
        if s.menu.edit.is_some() {
            if s.menu.cursor[page] == target {
                if page != MenuTab::Untested as usize && let Some(vspan) = layout
                    .grid
                    .spans
                    .get(row_idx)
                    .and_then(|sp| sp.iter().find(|h| h.tone == Tone::ValueEdit))
                {
                    let w = (vspan.u1 - vspan.u0).max(0.01);
                    if u >= vspan.u0 - 0.006 && u <= vspan.u0 + 0.24 * w {
                        act_on(s, LEFT);
                        return true;
                    }
                    if u >= vspan.u1 - 0.24 * w && u <= vspan.u1 + 0.006 {
                        act_on(s, RIGHT);
                        return true;
                    }
                }
                act_on(s, CONFIRM);
                return true;
            }
            s.menu.edit = None;
        }

        if s.menu.cursor[page] != target {
            s.menu.story.disarm();
        }
        s.menu.cursor[page] = target;
        step_item_direct(s, item, 1);
        return true;
    }

    // Footer bar keycap chips (`Band::Footer`).
    let footer_row = layout.grid.rows.len().saturating_sub(1);
    if row_idx == footer_row
        && let Some(spans) = layout.grid.spans.get(footer_row)
    {
        let actions: &[u32] = if s.menu.edit.is_some() {
            &[RIGHT, CONFIRM, BACK]
        } else {
            &[DOWN, NEXT_PAGE, CONFIRM, BACK]
        };
        for (pair_idx, &act) in actions.iter().enumerate() {
            let Some(k_span) = spans.get(pair_idx * 2) else {
                break;
            };
            let end_u = spans
                .get(pair_idx * 2 + 1)
                .map_or(k_span.u1, |l_span| l_span.u1);
            if u >= (k_span.u0 - 0.006) && u <= (end_u + 0.006) {
                act_on(s, act);
                return true;
            }
        }
    }

    false
}

/// Left-clicking the F10 settings overlay switches tabs, steps/cycles setting rows,
/// or activates footer keycap hints.
pub fn on_mouse_click(nx: f32, ny: f32) {
    if !is_open() {
        return;
    }
    let Some(layout) = overlay::middle_layout() else {
        return;
    };
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return;
    };
    if !s.menu.open {
        return;
    }
    CANCEL_DRAG.store(false, Ordering::Release);
    if handle_mouse_click_in_layout(s, &layout, nx, ny) && s.menu.open {
        show(s);
    }
}

/// Right-clicking the F10 settings overlay cancels an active inline edit, or steps
/// the selected setting backward without accidentally dismissing the menu.
pub fn on_mouse_right_click() {
    if !is_open() {
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return;
    };
    if !s.menu.open {
        return;
    }
    if s.menu.drag.take().is_some() || s.menu.edit.is_some() {
        s.menu.edit = None;
        s.menu.note = None;
        show(s);
        return;
    }
    let page = s.menu.page;
    let list = items_on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    if let Some(&item) = list.get(at) {
        step_item_direct(s, item, -1);
        show(s);
    }
}

fn apply_mouse_wheel_steps(s: &mut State, steps: i32) -> bool {
    if steps == 0 || !s.menu.open || s.menu.drag.is_some() {
        return false;
    }
    if s.menu.edit.is_some() {
        let dir = if steps > 0 { UP } else { DOWN };
        for _ in 0..steps.unsigned_abs().min(5) {
            act_on(s, dir);
        }
        return true;
    }
    let page = s.menu.page;
    let len = items_on_page(s, page).len();
    if len == 0 {
        return false;
    }
    let old_cursor = s.menu.cursor[page];
    let old_top = s.menu.top[page];
    let max_top = len.saturating_sub(VISIBLE);

    // Positive `steps` = wheel up (move toward 0); negative = wheel down (move toward end).
    let delta = (-steps).clamp(-5, 5);
    let new_top = (old_top as i32 + delta).clamp(0, max_top as i32) as usize;
    let new_cursor = (old_cursor as i32 + delta).clamp(0, (len - 1) as i32) as usize;

    s.menu.top[page] = new_top;
    s.menu.cursor[page] = new_cursor;
    keep_cursor_in_view(&mut s.menu, page, len);

    if s.menu.cursor[page] != old_cursor || s.menu.top[page] != old_top {
        s.menu.story.disarm();
        s.menu.note = None;
        true
    } else {
        false
    }
}

/// Mouse wheel scrolling in the F10 settings overlay (accumulates sub-120 smooth detents).
pub fn on_mouse_wheel(delta: i32) {
    if !is_open() || delta == 0 {
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return;
    };
    if !s.menu.open {
        return;
    }
    if (s.menu.wheel_accum > 0 && delta < 0) || (s.menu.wheel_accum < 0 && delta > 0) {
        s.menu.wheel_accum = 0;
    }
    s.menu.wheel_accum = s.menu.wheel_accum.saturating_add(delta);
    let steps = s.menu.wheel_accum / WHEEL_DETENT;
    s.menu.wheel_accum %= WHEEL_DETENT;
    if apply_mouse_wheel_steps(s, steps) && s.menu.open {
        show(s);
    }
}

/// Advances the post-close swallow state when the menu is closed.
/// Returns `(block_title, expired_while_held)` and clears `swallow` once
/// released or past [`SWALLOW_MAX`].
fn post_close_step(
    swallow: &mut Option<Swallow>,
    held: u32,
    pad_buttons: u32,
    raw_vks: &[u8],
    now: Instant,
) -> (bool, bool) {
    let Some(sw) = swallow.as_ref() else {
        return (false, false);
    };
    if sw.active(held, pad_buttons, raw_vks, now) {
        return (true, false);
    }
    let expired_while_held = sw.any_held(held, pad_buttons, raw_vks);
    *swallow = None;
    (false, expired_while_held)
}

/// Legacy signature kept for callers without raw key / pad button lists.
pub fn input(held: u32, anything: bool) -> bool {
    input_with_state(held, u32::from(anything && held == 0), &[])
}

/// The menu's share of a poll of the input: `held` menu actions, `pad_buttons`
/// (OR of digital button bitmasks across connected pads, excluding analog
/// stick/trigger drift), and `raw_vks` (currently held keyboard virtual keys).
/// True if the title is to get no input from this poll.
pub fn input_with_state(held: u32, pad_buttons: u32, raw_vks: &[u8]) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let now = Instant::now();
    s.menu.last_pad_buttons = pad_buttons;
    s.menu.last_vks.clear();
    s.menu.last_vks.extend_from_slice(raw_vks);

    let pressed = held & !s.menu.held;
    s.menu.held = held;
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        // Its choices are off, on.
        change(s, o, Some(usize::from(!crate::firstperson::on())));
        if s.menu.open {
            show(s);
        }
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.wheel_accum = 0;
            super::set_menu_open(true);
            s.menu.swallow = None;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        let snapshot = s.menu.swallow.as_ref().map(|sw| (sw.actions, sw.pad_buttons));
        let (block, expired_while_held) =
            post_close_step(&mut s.menu.swallow, held, pad_buttons, raw_vks, now);
        if expired_while_held && let Some((actions, sw_pad)) = snapshot {
            tracing::warn!(
                actions = held & actions,
                pad_buttons = pad_buttons & sw_pad,
                "settings menu: post-close input swallow expired after {} ms with closing input still held",
                SWALLOW_MAX.as_millis()
            );
        }
        return block;
    }
    if s.menu.drag.is_some() && CANCEL_DRAG.swap(false, Ordering::AcqRel) {
        s.menu.drag = None;
        show(s);
    }
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    } else if s.menu.story.visible()
        && (s.menu.page == MenuTab::Story as usize || s.menu.page == MenuTab::Controls as usize)
        && s.menu.story.refresh_due(now)
    {
        overlay::refresh_menu(build_panel(s));
    }
    true
}

pub(super) fn refresh_if_open(s: &mut State) {
    if s.menu.open {
        show(s);
    }
}

fn close(s: &mut State) {
    s.menu.story.show_story(false);
    s.menu.story.disarm();
    s.menu.open = false;
    s.menu.drag = None;
    s.menu.wheel_accum = 0;
    super::set_menu_open(false);
    s.menu.edit = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = Some(Swallow::start(
        s.menu.held,
        s.menu.last_pad_buttons,
        &s.menu.last_vks,
        Instant::now(),
    ));
    overlay::hide();
}

fn act_on(s: &mut State, act: u32) {
    if s.menu.drag.is_some() {
        if act & BACK != 0 {
            s.menu.drag = None;
        }
        return;
    }
    let page = s.menu.page;
    let list = items_on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&item) = list.get(at) else { return };
    if act != CONFIRM {
        s.menu.story.disarm();
    }
    s.menu.note = None;
    if let Some(e) = s.menu.edit {
        let n = item_choice_count(s, item).max(1);
        if page == MenuTab::Untested as usize && matches!(act & DIRECTIONS, LEFT | RIGHT) {
            s.menu.edit = Some(sliders::nudge(s, item, e, act & RIGHT != 0));
        } else if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            apply_item_index(s, item, e);
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (page + s.menu.pages() - 1) % s.menu.pages();
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (page + 1) % s.menu.pages();
    } else if act & CONFIRM != 0 {
        if let Item::Story(tool) = item && (tool.action() || tool.toggle()) {
            step_item_direct(s, item, 1);
            return;
        }
        match item_env_lock(s, item) {
            Some((var, _)) => {
                s.menu.note = Some(kn_core::i18n::format("menu.note.fixed_by_env", &[&var]));
            }
            None => s.menu.edit = Some(item_current_index(s, item)),
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    let new_page = s.menu.page;
    let new_len = items_on_page(s, new_page).len();
    keep_cursor_in_view(&mut s.menu, new_page, new_len);
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
pub(super) fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now {
                "at once, by the layer"
            } else {
                "at the title's frame reset, which the layer asks for"
            }
            .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, Ordering::Release);
            if w == When::Now {
                "at once"
            } else {
                "at once, by the title's frame reset"
            }
            .to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        opt.text(to)
    );
    if def.key == super::LOD_KEY {
        super::sync_lod_want(s);
    }
    if is_visible_engine_opt(def) {
        s.menu.engine_preset = detect_engine_preset(s);
    }
}

/// Words / characters of `text` in lines of at most `width` display columns.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut col = 0usize;
    let mut is_first_word = true;
    for word in text.split_whitespace() {
        let word_w = kn_core::i18n::display_width(word);
        let need_space = usize::from(!is_first_word && col > 0);
        if col > 0 && col + need_space + word_w <= width {
            let line = lines.last_mut().expect("one line at least");
            if need_space > 0 {
                line.push(' ');
                col += 1;
            }
            line.push_str(word);
            col += word_w;
        } else if word_w <= width {
            if col > 0 {
                lines.push(String::new());
            }
            let line = lines.last_mut().expect("one line at least");
            line.push_str(word);
            col = word_w;
        } else {
            // Long CJK run or unspaced token: break on char boundaries by display width.
            if col > 0 && need_space > 0 {
                let first_cw = word.chars().next().map_or(1, kn_core::i18n::char_width);
                if col + 1 + first_cw <= width {
                    lines.last_mut().expect("one line at least").push(' ');
                    col += 1;
                } else {
                    lines.push(String::new());
                    col = 0;
                }
            }
            for ch in word.chars() {
                let cw = kn_core::i18n::char_width(ch);
                if col > 0 && col + cw > width {
                    lines.push(String::new());
                    col = 0;
                }
                lines.last_mut().expect("one line at least").push(ch);
                col += cw;
            }
        }
        is_first_word = false;
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span {
        column,
        text: text.into(),
        tone,
    }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn when_badge(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => (kn_core::i18n::text("menu.when.now"), Tone::BadgeNow),
        When::Reset => (kn_core::i18n::text("menu.when.reset"), Tone::BadgeNow),
        When::Start(_) => (kn_core::i18n::text("menu.when.start"), Tone::BadgeLater),
    }
}

fn fit_cols(text: &str, max_cols: usize) -> String {
    if kn_core::i18n::display_width(text) <= max_cols {
        return text.to_owned();
    }
    let budget = max_cols.saturating_sub(1);
    let mut out = String::new();
    let mut w = 0usize;
    for ch in text.chars() {
        let cw = kn_core::i18n::char_width(ch);
        if w + cw > budget {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

fn setting_label(def: &kn_game::settings::Setting) -> &str {
    let key = format!("setting.{}.label", def.key);
    kn_core::i18n::lookup(&key).unwrap_or(def.label)
}

fn setting_about(def: &kn_game::settings::Setting) -> &str {
    let key = format!("setting.{}.about", def.key);
    kn_core::i18n::lookup(&key).unwrap_or(def.about)
}

/// Use the option definition, not a translated label. Reflex, frame
/// generation and other multi-choice items also have an "off" value.
fn option_tone(opt: &super::Opt) -> Tone {
    match (opt.def.choices, opt.wanted) {
        ([off, on], Some(i)) if off.text == "off" && on.text == "on" => Tone::Switch(i == 1),
        _ => Tone::Value,
    }
}

/// Builds the panel for the menu as it stands.
fn build_panel(s: &State) -> Panel {
    let page = s.menu.page.min(s.menu.pages() - 1);
    let story = s.menu.story.snapshot();
    let engine = page == MenuTab::Untested as usize;
    let list = items_on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page];
    let mut rows = Vec::new();
    let mut title = vec![span(
        LABEL_AT,
        kn_core::i18n::text("menu.title"),
        Tone::Heading,
    )];
    let page_names = [
        kn_core::i18n::text("menu.page.picture"),
        kn_core::i18n::lookup("menu.page.controls").unwrap_or("Controls"),
        kn_core::i18n::text("menu.page.untested"),
        Deck::page_name(),
    ];
    let page_names = &page_names[..s.menu.pages()];
    let tab_gap: u16 = 3;
    let tabs_width: u16 = page_names
        .iter()
        .map(|name| kn_core::i18n::display_width(name) as u16)
        .sum::<u16>()
        + tab_gap * (page_names.len().saturating_sub(1) as u16);
    let mut column = (COLUMNS - 2).saturating_sub(tabs_width);
    for (i, name) in page_names.iter().enumerate() {
        let tone = if i == page {
            Tone::TabActive
        } else {
            Tone::TabInactive
        };
        let width = kn_core::i18n::display_width(name) as u16;
        title.push(span(column, *name, tone));
        column += width + tab_gap;
    }
    rows.push(row(Band::Title, title));
    let counter = format!("{}/{}", if list.is_empty() { 0 } else { at + 1 }, list.len());
    let counter_w = kn_core::i18n::display_width(&counter) as u16;
    let mut headings = vec![span(LABEL_AT, kn_core::i18n::text("menu.column.item"), Tone::Dim)];
    let value_at = if engine {
        let key = if s.menu.drag.is_some() { "menu.slider.release" } else { "menu.slider.hint" };
        headings.push(span(sliders::TRACK, kn_core::i18n::text(key), Tone::Dim));
        sliders::READOUT
    } else {
        VALUE_AT
    };
    headings.push(span(value_at, kn_core::i18n::text("menu.column.value"), Tone::Dim));
    headings.push(span(WHEN_AT, kn_core::i18n::text("menu.column.when"), Tone::Dim));
    headings.push(span(COLUMNS.saturating_sub(counter_w), counter, Tone::Dim));
    rows.push(row(Band::Subhead { first: top, visible: VISIBLE, total: list.len() }, headings));
    let label_max = (VALUE_AT - LABEL_AT - 2) as usize;
    let value_max = (WHEN_AT - VALUE_AT) as usize;
    for slot in 0..VISIBLE {
        let Some(&item) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        if engine {
            rows.push(sliders::engine_row(s, item, selected));
            continue;
        }
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        match item {
            Item::Opt(o) => {
                let opt = &s.opts[o];
                let mut spans = vec![span(
                    LABEL_AT,
                    fit_cols(setting_label(opt.def), label_max),
                    label_tone,
                )];
                match (&opt.env, s.menu.edit.filter(|_| selected)) {
                    (Some((text, num)), _) => {
                        let raw = if *num < 0.0 && opt.def.target == Target::Language {
                            super::display_choice(opt.def.target, text)
                        } else {
                            super::display_choice(opt.def.target, &opt.number(*num))
                        };
                        spans.push(span(VALUE_AT, fit_cols(&raw, value_max), Tone::Fixed));
                        spans.push(span(
                            WHEN_AT,
                            kn_core::i18n::text("menu.when.env"),
                            Tone::BadgeFixed,
                        ));
                    }
                    (None, Some(e)) => {
                        let val = fit_cols(&opt.display_text(pick(e)), value_max.saturating_sub(4));
                        spans.push(span(VALUE_AT, format!("‹ {val} ›"), Tone::ValueEdit));
                        let (w, t) = when_badge(opt.when(s.live));
                        spans.push(span(WHEN_AT, w, t));
                    }
                    (None, None) => {
                        let val = fit_cols(&opt.display_text(opt.wanted), value_max);
                        spans.push(span(VALUE_AT, val, option_tone(opt)));
                        let (w, t) = when_badge(opt.when(s.live));
                        spans.push(span(WHEN_AT, w, t));
                    }
                }
                rows.push(row(
                    if selected {
                        Band::Selected
                    } else {
                        Band::Plain
                    },
                    spans,
                ));
            }
            Item::Control(ctrl) => {
                let mut spans = vec![span(
                    LABEL_AT,
                    fit_cols(ctrl.label(), label_max),
                    label_tone,
                )];
                match (ctrl.env_lock(s), s.menu.edit.filter(|_| selected)) {
                    (Some((_, text)), _) => {
                        spans.push(span(VALUE_AT, fit_cols(&text, value_max), Tone::Fixed));
                        spans.push(span(
                            WHEN_AT,
                            kn_core::i18n::text("menu.when.env"),
                            Tone::BadgeFixed,
                        ));
                    }
                    (None, Some(e)) => {
                        let val = fit_cols(
                            &ctrl.display_choice_at(s, e),
                            value_max.saturating_sub(4),
                        );
                        spans.push(span(VALUE_AT, format!("‹ {val} ›"), Tone::ValueEdit));
                        let (w, t) = when_badge(When::Now);
                        spans.push(span(WHEN_AT, w, t));
                    }
                    (None, None) => {
                        let cur = ctrl.current_index(s);
                        // Keep a hand-written intermediate value (e.g. 0.62)
                        // visible until the user actually picks a preset.
                        let current = if ctrl == ControlItem::AimSensitivity {
                            format!("{:.2}x", mouse::aim_sensitivity())
                        } else {
                            ctrl.display_choice_at(s, cur)
                        };
                        let val = fit_cols(&current, value_max);
                        let tone = if ctrl == ControlItem::DarnerMouse {
                            s.opts.iter().find(|o| o.def.target == Target::DarnerMouse)
                                .map_or(Tone::Switch(cur != 0), option_tone)
                        } else if ctrl.choice_count(s) == 2 {
                            Tone::Switch(cur != 0)
                        } else {
                            Tone::Value
                        };
                        spans.push(span(VALUE_AT, val, tone));
                        let (w, t) = when_badge(When::Now);
                        spans.push(span(WHEN_AT, w, t));
                    }
                }
                rows.push(row(
                    if selected {
                        Band::Selected
                    } else {
                        Band::Plain
                    },
                    spans,
                ));
            }
            Item::Story(t) => {
                let edit = s.menu.edit.filter(|_| selected);
                let (value, tone, badge, badge_tone) = story.row(t, edit);
                let value = if edit.is_some() {
                    format!("‹ {} ›", fit_cols(&value, value_max.saturating_sub(4)))
                } else {
                    fit_cols(&value, value_max)
                };
                rows.push(row(
                    if selected { Band::Selected } else { Band::Plain },
                    vec![
                        span(LABEL_AT, fit_cols(t.label(), label_max), label_tone),
                        span(VALUE_AT, value, tone),
                        span(WHEN_AT, badge, badge_tone),
                    ],
                ));
            }
            Item::EngineTool(_) => unreachable!("engine tools belong to the engine tab"),
        }
    }
    rows.push(rule());
    let text_width = (COLUMNS - 4) as usize;
    let selected_item = list.get(at).copied();
    let mut about = match selected_item {
        Some(Item::Opt(o)) => wrap(setting_about(s.opts[o].def), text_width),
        Some(Item::Control(c)) => wrap(c.about(), text_width),
        Some(Item::EngineTool(t)) => wrap(t.about(), text_width),
        Some(Item::Story(t)) => wrap(t.about(), text_width),
        None => Vec::new(),
    };
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Help, vec![span(LABEL_AT, line, Tone::Text)]));
    }
    let (status_or_effect, status_tone) = if let Some(note) = &s.menu.note {
        (note.clone(), Tone::Fixed)
    } else {
        match selected_item {
            Some(Item::Opt(idx)) => {
                let o = &s.opts[idx];
                if s.manager.is_none() && o.def.target.in_block() {
                    (
                        kn_core::i18n::text("menu.status.no_hooks").to_owned(),
                        Tone::Fixed,
                    )
                } else {
                    match (&o.env, o.def.env) {
                        (Some((text, _)), Some(var)) => (
                            kn_core::i18n::format("menu.effect.env", &[&var, text]),
                            Tone::Fixed,
                        ),
                        _ => {
                            let when = o.when(s.live);
                            let tone = if matches!(when, When::Now | When::Reset) {
                                Tone::Now
                            } else {
                                Tone::Later
                            };
                            let effect = file::when_localized(when);
                            let running = if o.wanted != o.running
                                && !matches!(when, When::Now | When::Reset)
                            {
                                kn_core::i18n::format(
                                    "menu.status.this_run",
                                    &[&o.display_text(o.running)],
                                )
                            } else {
                                super::ours_status(o.def.target)
                            };
                            let combined = if running.is_empty() {
                                effect
                            } else {
                                format!("{running}  {effect}")
                            };
                            (combined, tone)
                        }
                    }
                }
            }
            Some(Item::Control(ctrl)) => match ctrl.env_lock(s) {
                Some((var, text)) => (
                    kn_core::i18n::format("menu.effect.env", &[&var, &text]),
                    Tone::Fixed,
                ),
                None => (file::when_localized(When::Now), Tone::Now),
            },
            Some(Item::Story(t)) => story.status(t),
            Some(Item::EngineTool(_)) => (file::when_localized(When::Now), Tone::Now),
            None => (String::new(), Tone::Dim),
        }
    };
    rows.push(row(
        Band::Help,
        vec![span(
            LABEL_AT,
            fit_cols(&status_or_effect, text_width),
            status_tone,
        )],
    ));
    let footer = if s.menu.drag.is_some() {
        vec![
            span(2, "Esc", Tone::KeyCap),
            span(8, kn_core::i18n::text("menu.key.cancel"), Tone::Dim),
        ]
    } else if s.menu.edit.is_some() {
        vec![
            span(2, "←/→", Tone::KeyCap),
            span(8, kn_core::i18n::text("menu.key.choose"), Tone::Dim),
            span(20, "Enter", Tone::KeyCap),
            span(27, kn_core::i18n::text("menu.key.confirm"), Tone::Dim),
            span(38, "Esc", Tone::KeyCap),
            span(43, kn_core::i18n::text("menu.key.cancel"), Tone::Dim),
        ]
    } else {
        vec![
            span(2, "↑/↓", Tone::KeyCap),
            span(7, kn_core::i18n::text("menu.key.select"), Tone::Dim),
            span(15, "←/→ · Tab", Tone::KeyCap),
            span(26, kn_core::i18n::text("menu.key.tab"), Tone::Dim),
            span(38, "Enter", Tone::KeyCap),
            span(45, kn_core::i18n::text("menu.key.edit"), Tone::Dim),
            span(55, "Esc / F10", Tone::KeyCap),
            span(66, kn_core::i18n::text("menu.key.close"), Tone::Dim),
        ]
    };
    rows.push(row(Band::Footer, footer));
    Panel {
        columns: COLUMNS,
        rows,
    }
}

/// The panel for the menu as it stands, shown from the next present.
fn show(s: &State) {
    s.menu.story.show_story(s.menu.open && s.menu.page == MenuTab::Story as usize);
    overlay::show(build_panel(s));
}

#[cfg(test)]
mod swallow_tests {
    use super::*;
    use kn_gpu::overlay::{PanelGrid, SpanHit};

    #[test]
    fn post_close_step_clears_swallow_on_release_and_reports_expiry_when_stuck() {
        let t0 = Instant::now();
        let mut sw = Some(Swallow::start(TOGGLE, 0x3, &[0x79], t0));
        // Held immediately after close: blocks title and keeps swallow armed.
        assert_eq!(
            post_close_step(&mut sw, TOGGLE, 0x3, &[0x79], t0 + Duration::from_millis(50)),
            (true, false)
        );
        assert!(sw.is_some());
        // Released cleanly: unblocks title, clears swallow, no expiry warning.
        assert_eq!(
            post_close_step(&mut sw, 0, 0, &[], t0 + Duration::from_millis(80)),
            (false, false)
        );
        assert!(sw.is_none());
        // Subsequent polls with no swallow stay unblocked.
        assert_eq!(
            post_close_step(&mut sw, 0, 0, &[b'W'], t0 + Duration::from_millis(100)),
            (false, false)
        );

        // Stuck key hitting SWALLOW_MAX: unblocks title, clears swallow, signals expiry.
        let mut stuck = Some(Swallow::start(TOGGLE, 0, &[0x79], t0));
        assert_eq!(
            post_close_step(&mut stuck, TOGGLE, 0, &[0x79], t0 + SWALLOW_MAX),
            (false, true)
        );
        assert!(stuck.is_none());
    }

    #[test]
    fn closing_swallow_ignores_unrelated_keys_and_analog_drift() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(20);
        // Closed via Esc (0x1B) or gamepad B (bit 0x8):
        let sw = Swallow::start(BACK, 0x8, &[0x1B], t0);
        assert!(sw.active(BACK, 0x8, &[0x1B], t1));
        assert!(sw.active(0, 0x8, &[], t1));
        assert!(sw.active(0, 0, &[0x1B], t1));
        // Once closing inputs are released, unrelated movement keys, other
        // buttons, or analog stick drift (which does not set pad_buttons)
        // must not keep input blocked (#1254).
        assert!(!sw.active(0, 0, &[b'W'], t1));
        assert!(!sw.active(0, 0x4, &[], t1));
        assert!(!sw.active(0, 0, &[], t1));
    }

    #[test]
    fn closing_swallow_holds_controller_chord_until_both_buttons_release() {
        const VIEW: u32 = 0x2;
        const MENU: u32 = 0x1;
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(20);
        let sw = Swallow::start(TOGGLE, VIEW | MENU, &[], t0);
        // Releasing View while Menu is still held keeps swallowing Menu so Pause does not leak.
        assert!(sw.active(0, MENU, &[], t1));
        // Once both buttons release, input resumes immediately.
        assert!(!sw.active(0, 0, &[], t1));
    }

    #[test]
    fn closing_swallow_keeps_slow_one_second_chord_swallowed_until_release_or_cap() {
        const VIEW: u32 = 0x2;
        const MENU: u32 = 0x1;
        let t0 = Instant::now();
        let sw = Swallow::start(TOGGLE, VIEW | MENU, &[], t0);
        let at_1s = t0 + Duration::from_secs(1);
        // Holding View+Menu for ~1 s (or releasing Menu first while View is
        // still held) must remain swallowed so View does not leak and open the
        // world map right after closing F10.
        assert!(sw.active(TOGGLE, VIEW | MENU, &[], at_1s));
        assert!(sw.active(0, VIEW, &[], at_1s));
        // Releasing the chord resumes title input immediately.
        assert!(!sw.active(0, 0, &[], at_1s + Duration::from_millis(50)));
        // If the chord stays held through the 2 s safety cap, input resumes at the cap.
        assert!(!sw.active(TOGGLE, VIEW | MENU, &[], t0 + SWALLOW_MAX));
    }

    #[test]
    fn closing_swallow_expires_at_deadline_even_if_key_stays_stuck() {
        let t0 = Instant::now();
        let sw = Swallow::start(TOGGLE, 0, &[0x79], t0);
        assert!(sw.active(TOGGLE, 0, &[0x79], t0 + Duration::from_secs(1)));
        assert!(!sw.active(TOGGLE, 0, &[0x79], t0 + SWALLOW_MAX));
    }

    #[test]
    fn mouse_click_switches_tabs_cycles_rows_and_wheel_scrolls_clamped() {
        let vig = kn_game::settings::SETTINGS
            .iter()
            .find(|s| s.key == "vignette")
            .expect("vignette setting");
        let dir = std::env::temp_dir().join(format!(
            "kn-menu-mouse-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.ini");

        let mut s = State {
            path,
            file: file::File::parse(""),
            opts: vec![super::super::Opt {
                def: vig,
                wanted: None,
                running: None,
                queued: None,
                title: None,
                env: None,
            }],
            menu: Menu {
                open: true,
                ..Menu::default()
            },
            manager: None,
            live: false,
            applied: false,
        };

        let panel = build_panel(&s);
        let row_count = panel.rows.len();
        let rows: Vec<(f32, f32)> = (0..row_count)
            .map(|i| (i as f32 / row_count as f32, (i + 1) as f32 / row_count as f32))
            .collect();
        let mut spans = vec![Vec::new(); row_count];
        spans[0] = vec![
            SpanHit { column: 2, tone: Tone::Heading, u0: 0.02, u1: 0.20 },
            SpanHit { column: 48, tone: Tone::TabActive, u0: 0.55, u1: 0.68 },
            SpanHit { column: 58, tone: Tone::TabInactive, u0: 0.70, u1: 0.83 },
            SpanHit { column: 68, tone: Tone::TabInactive, u0: 0.85, u1: 0.98 },
        ];
        let layout = MiddleLayout {
            rect: [0.0, 0.0, 1.0, 1.0],
            grid: PanelGrid {
                columns: COLUMNS,
                base_size: (898, 560),
                margin_u: 0.02,
                col_w_u: 0.012,
                rows,
                spans,
            },
        };

        // Clicking row 2 (`FIRST_ITEM_ROW`) cycles `vignette` from default (None) -> choice 0 ("off").
        let row2_y = (2.5) / (row_count as f32);
        assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.5, row2_y));
        assert_eq!(s.opts[0].wanted, Some(0));

        // Clicking tab 1 (`Controls`) switches `s.menu.page` to 1.
        let title_y = 0.5 / (row_count as f32);
        assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.75, title_y));
        assert_eq!(s.menu.page, 1);

        // Scrolling down on the Controls tab clamps at its last row.
        assert!(apply_mouse_wheel_steps(&mut s, -3));
        assert_eq!(s.menu.cursor[1], 3);
        assert!(apply_mouse_wheel_steps(&mut s, -5));
        assert_eq!(s.menu.cursor[1], 8);
        assert!(apply_mouse_wheel_steps(&mut s, -5));
        assert_eq!(s.menu.cursor[1], CONTROL_ITEMS.len() - 1);
        assert!(!apply_mouse_wheel_steps(&mut s, -1));

        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(super) fn full_test_state(path: std::path::PathBuf) -> State {
        State {
            path,
            file: file::File::parse(""),
            opts: kn_game::settings::SETTINGS
                .iter()
                .map(|def| super::super::Opt {
                    def,
                    wanted: None,
                    running: None,
                    queued: None,
                    title: None,
                    env: None,
                })
                .collect(),
            menu: Menu {
                open: true,
                page: MenuTab::Untested as usize,
                ..Menu::default()
            },
            manager: None,
            live: true,
            applied: false,
        }
    }

    // Run on its own: this preview switches the process-wide locale.
    #[cfg(feature = "diagnostics")]
    #[test]
    #[ignore = "offline F10 raster matrix; run with --ignored --test-threads=1"]
    fn story_live_raster_matrix() {
        let out = std::env::var_os("F10_PREVIEW_DIR").map(std::path::PathBuf::from);
        let mut count = 0;
        for (lang, _) in kn_core::i18n::languages() {
            kn_core::i18n::set_language(Some(lang));
            let groups = Deck::mock().count(Tool::Group);
            for group in 0..groups {
                for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
                    let mut s = full_test_state(std::path::PathBuf::new());
                    s.menu.story = Deck::mock();
                    if group == 0 { s.menu.story.preview_before_first_effect(); }
                    s.menu.story.apply(Tool::Group, group);
                    if group == 1 { s.menu.story.apply(Tool::Strength, 6); }
                    let page = MenuTab::Story as usize;
                    s.menu.page = page;
                    s.menu.cursor[page] = 1;
                    let panel = build_panel(&s);
                    let (grid, ppm) = overlay::preview_menu(&panel, w, h);
                    assert_eq!(grid.spans[0].len(), 5);
                    for (idx, row) in panel.rows.iter().enumerate() {
                        let (a, b) = grid.rows[idx];
                        assert_eq!(grid.row_at((a + b) * 0.5), Some(idx));
                        let hits = &grid.spans[idx];
                        assert_eq!(hits.len(), row.spans.iter().filter(|v| !v.text.trim().is_empty()).count());
                        for pair in hits.windows(2) {
                            assert!(pair[0].u1 <= pair[1].u0, "overlap {lang} {group} {h} {idx} {row:?}");
                        }
                        for (i, hit) in hits.iter().enumerate() {
                            assert!(hit.u0 < hit.u1 && hit.u0 >= 0.0 && hit.u1 <= 1.0,
                                "bounds {lang} {group} {h} {idx} {row:?}");
                            assert_eq!(grid.span_at(idx, (hit.u0 + hit.u1) * 0.5).unwrap().0, i);
                        }
                    }
                    if let Some(home) = &out && h == 1080 {
                        std::fs::write(home.join(format!("{lang}-{group}.ppm")), ppm).unwrap();
                    }
                    let layout = MiddleLayout { rect: [0.0, 0.0, 1.0, 1.0], grid };
                    let tab = layout.grid.spans[0][4];
                    let (a, b) = layout.grid.rows[0];
                    s.menu.page = 0;
                    assert!(handle_mouse_click_in_layout(&mut s, &layout, (tab.u0+tab.u1)*0.5, (a+b)*0.5));
                    assert_eq!(s.menu.page, page);
                    let (a, b) = layout.grid.rows[FIRST_ITEM_ROW];
                    assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.45, (a+b)*0.5));
                    assert_eq!(s.menu.story.current(Tool::Group), (group + 1) % groups);
                    count += 1;
                }
            }
        }
        kn_core::i18n::set_language(Some("en"));
        println!("PASS {count} F10 panels, hit maps and category controls");
    }

    #[test]
    fn story_player_training_shortcut_keeps_selectors_inert_and_confirmation_cancelable() {
        let mut s = full_test_state(std::path::PathBuf::new());
        s.menu.story = Deck::mock();
        let page = MenuTab::Story as usize;
        s.menu.page = page;
        s.menu.story.apply(Tool::Group, 2);
        assert_eq!(items_on_page(&s, page)[1], Item::Story(Tool::TrainingPage));
        act_on(&mut s, DOWN);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.cursor[page], 0);
        let rows = items_on_page(&s, page);
        assert_eq!(rows[1], Item::Story(Tool::TrainMax));
        assert_eq!(rows[2], Item::Story(Tool::TrainPower));
        assert_eq!(rows[5], Item::Story(Tool::TrainApply));
        assert!(rows.len() <= VISIBLE);
        act_on(&mut s, DOWN);
        act_on(&mut s, DOWN);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.edit, Some(4));
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.story.current(Tool::TrainPower), 4);
        assert_eq!(s.menu.story.current(Tool::TrainCardio), 0);
        s.menu.cursor[page] = 5;
        let label = |s: &State| {
            build_panel(s).rows[FIRST_ITEM_ROW + 5].spans[1]
                .text
                .clone()
        };
        let plain = label(&s);
        act_on(&mut s, CONFIRM);
        assert_ne!(label(&s), plain);
        act_on(&mut s, UP);
        assert_eq!(label(&s), plain);
        s.menu.story.apply(Tool::Group, 0);
        step_item_direct(&mut s, Item::Story(Tool::Group), -1);
        assert_eq!(items_on_page(&s, page), rows);
        assert_eq!(s.menu.story.current(Tool::TrainPower), 0);
    }

    #[test]
    fn story_tab_is_opt_in_and_shares_aim_with_controls() {
        let mut s = full_test_state(std::path::PathBuf::new());
        assert_eq!(s.menu.pages(), 3);
        assert_eq!(build_panel(&s).rows[0].spans.len(), 4);
        act_on(&mut s, NEXT_PAGE);
        assert_eq!(s.menu.page, 0);
        s.menu.story = Deck::mock();
        act_on(&mut s, PREV_PAGE);
        assert_eq!(s.menu.page, MenuTab::Story as usize);
        let page = s.menu.page;
        let rows = items_on_page(&s, page);
        assert_eq!(rows.len(), VISIBLE);
        assert_eq!(rows[0], Item::Story(Tool::Group));
        assert_eq!(rows[1], Item::Story(Tool::Strength));
        assert_eq!(build_panel(&s).rows[0].spans.len(), 5);
        let sens = mouse::aim_sensitivity();
        act_on(&mut s, DOWN);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.edit, Some(12));
        let preview = build_panel(&s);
        assert!(preview.rows[FIRST_ITEM_ROW + 1].spans[1].text.contains("+300%"));
        assert_eq!(s.menu.story.current(Tool::Strength), 0);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.story.current(Tool::Strength), 12);
        act_on(&mut s, DOWN);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.story.current(Tool::God), 1);
        s.menu.page = MenuTab::Controls as usize;
        let controls = items_on_page(&s, s.menu.page);
        assert_eq!(controls[2], Item::Control(ControlItem::AimSensitivity));
        assert_eq!(controls[3], Item::Story(Tool::Strength));
        step_item_direct(&mut s, controls[3], 1);
        assert_eq!(s.menu.story.current(Tool::Strength), 0);
        assert_eq!(mouse::aim_sensitivity(), sens);
        assert!(s.opts.iter().all(|o| o.wanted.is_none()));
    }

    #[test]
    fn story_mouse_tab_groups_and_confirmation_are_bounded() {
        let mut s = full_test_state(std::path::PathBuf::new());
        s.menu.story = Deck::mock();
        let n = build_panel(&s).rows.len();
        let rows = (0..n).map(|i| (i as f32 / n as f32, (i+1) as f32 / n as f32)).collect();
        let mut spans = vec![Vec::new(); n];
        for i in 0..5 {
            spans[0].push(SpanHit {
                column: 2 + i * 15,
                tone: if i == 0 { Tone::Heading } else { Tone::TabInactive },
                u0: i as f32 * 0.2,
                u1: (i + 1) as f32 * 0.2,
            });
        }
        let layout = MiddleLayout {
            rect: [0.0, 0.0, 1.0, 1.0],
            grid: PanelGrid { columns: COLUMNS, base_size: (898, 560), margin_u: 0.02,
                col_w_u: 0.012, rows, spans },
        };
        let y = |row: usize| (row as f32 + 0.5) / n as f32;
        assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.9, y(0)));
        assert_eq!(s.menu.page, MenuTab::Story as usize);
        for i in 0..s.menu.story.count(Tool::Group) {
            assert_eq!(s.menu.story.current(Tool::Group), i);
            let rows = items_on_page(&s, s.menu.page);
            assert!(rows.len() <= VISIBLE);
            assert_eq!(rows.last(), Some(&Item::Story(Tool::Reset)));
            assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.45, y(FIRST_ITEM_ROW)));
        }
        assert_eq!(s.menu.story.current(Tool::Group), 0);
        let action = Item::Story(Tool::Cash);
        let rows = items_on_page(&s, s.menu.page);
        let at = rows.iter().position(|item| *item == action).unwrap();
        let value = |s: &State| build_panel(s).rows[FIRST_ITEM_ROW + at].spans[1].text.clone();
        let before = value(&s);
        step_item_direct(&mut s, action, -1);
        assert_eq!(value(&s), before);
        assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.45, y(FIRST_ITEM_ROW + at)));
        assert_ne!(value(&s), before);
        act_on(&mut s, UP);
        assert_eq!(value(&s), before);
    }

    #[test]
    fn aim_row_is_an_independent_live_value_with_fine_steps() {
        let mut s = full_test_state(std::path::PathBuf::new());
        let page = MenuTab::Controls as usize;
        s.menu.page = page;
        let item = ControlItem::AimSensitivity;
        assert_eq!(CONTROL_ITEMS[1], ControlItem::MouseSensitivity);
        assert_eq!(CONTROL_ITEMS[2], item);
        assert_eq!(item.key(), "aim_sensitivity");
        assert!(item.env_lock(&s).is_none());
        assert_eq!(item.choice_count(&s), 19);
        assert_eq!(item.display_choice_at(&s, 0), "0.10x");
        assert_eq!(item.display_choice_at(&s, 10), "0.60x");
        assert_eq!(item.display_choice_at(&s, 18), "1.00x");
        assert_eq!(AIM_SENS_CHOICES[10], mouse::DEFAULT_AIM_SENS);
        assert!(AIM_SENS_CHOICES.windows(2).all(|v| (v[1] - v[0] - 0.05).abs() < 0.0001));
        s.menu.cursor[page] = 2;
        s.menu.edit = Some(10);
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.edit, Some(9));
        let panel = build_panel(&s);
        let row = &panel.rows[FIRST_ITEM_ROW + 2];
        assert!(row.spans.iter().any(|v| v.tone == Tone::ValueEdit && v.text.contains("0.55x")));
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.edit, Some(10));
        act_on(&mut s, BACK);
        assert_eq!(s.menu.edit, None);
    }

    #[test]
    fn switch_visuals_only_describe_binary_options() {
        let mut s = full_test_state(std::path::PathBuf::new());
        for (name, binary) in [
            ("borderless", true),
            ("ray_tracing", true),
            ("reflex", false),
            ("frame_generation", false),
        ] {
            let o = s.opts.iter_mut().find(|o| o.def.key == name).unwrap();
            assert_eq!(option_tone(o), Tone::Value);
            for i in [0, 1] {
                o.wanted = Some(i);
                assert_eq!(option_tone(o), if binary { Tone::Switch(i == 1) } else { Tone::Value });
            }
        }
    }

    #[test]
    fn scroll_rail_navigates_without_applying_a_setting() {
        let mut s = full_test_state(std::path::PathBuf::new());
        let page = s.menu.page;
        let len = items_on_page(&s, page).len();
        let rows = (0..FIRST_ITEM_ROW + VISIBLE)
            .map(|i| (i as f32 / 20., (i + 1) as f32 / 20.))
            .collect();
        let layout = MiddleLayout {
            rect: [0., 0., 1., 1.],
            grid: PanelGrid {
                columns: COLUMNS, base_size: (898, 686), margin_u: 20. / 898., col_w_u: 11. / 898.,
                rows, spans: vec![],
            },
        };
        let values: Vec<_> = s.opts.iter().map(|o| o.wanted).collect();
        assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.994, 0.749));
        assert_eq!((s.menu.top[page], s.menu.cursor[page]), (len - VISIBLE, len - 1));
        s.menu.edit = Some(1);
        assert!(!handle_mouse_click_in_layout(&mut s, &layout, 0.994, 0.101));
        assert_eq!(s.menu.cursor[page], len - 1);
        s.menu.edit = None;
        assert!(handle_mouse_click_in_layout(&mut s, &layout, 0.994, 0.101));
        assert_eq!((s.menu.top[page], s.menu.cursor[page]), (0, 0));
        assert!(s.opts.iter().map(|o| o.wanted).eq(values));
    }

    #[test]
    fn engine_category_filter_covers_all_seven_categories_excludes_hidden_and_clamps_cursor() {
        let dir = std::env::temp_dir().join(format!(
            "kn-engine-filter-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let mut s = full_test_state(dir.join("settings.ini"));
        let page = MenuTab::Untested as usize;

        // Filter 0 (All): 2 EngineTool rows + 77 visible engine settings = 79 rows; 0 Hidden items.
        let all_items = items_on_page(&s, page);
        assert_eq!(all_items.len(), 2 + 77);
        assert_eq!(all_items[0], Item::EngineTool(EngineTool::CategoryFilter));
        assert_eq!(all_items[1], Item::EngineTool(EngineTool::QualityPreset));
        for &item in &all_items[2..] {
            let Item::Opt(idx) = item else {
                panic!("expected Item::Opt after 2 EngineTool rows");
            };
            assert_eq!(s.opts[idx].def.page, Page::Untested);
            assert_ne!(s.opts[idx].def.group, Some(EngineGroup::Hidden));
        }

        // Verify exact counts and group filtering across all 6 subsystem filters (1..=6).
        let expected_groups = [
            (1usize, EngineGroup::Shadows, 16usize),
            (2, EngineGroup::Lighting, 6),
            (3, EngineGroup::WaterReflections, 11),
            (4, EngineGroup::DetailFoliage, 21),
            (5, EngineGroup::Textures, 8),
            (6, EngineGroup::EffectsGpu, 15),
        ];

        // Put cursor & scroll near the end of All (79 items), then switch to Lighting (2 + 6 = 8 items)
        // and verify cursor and top clamp cleanly into bounds.
        s.menu.cursor[page] = 75;
        s.menu.top[page] = 66;

        for (filter_idx, group, expected_count) in expected_groups {
            EngineTool::CategoryFilter.apply_index(&mut s, filter_idx);
            let filtered = items_on_page(&s, page);
            assert_eq!(
                filtered.len(),
                2 + expected_count,
                "unexpected count for {group:?}"
            );
            assert!(s.menu.cursor[page] < filtered.len());
            assert!(s.menu.top[page] <= filtered.len().saturating_sub(VISIBLE));
            for &item in &filtered[2..] {
                let Item::Opt(idx) = item else {
                    panic!("expected Item::Opt");
                };
                assert_eq!(s.opts[idx].def.group, Some(group));
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_quality_presets_batch_apply_persist_once_respect_env_locks_and_queue_live_updates() {
        let _serial = super::super::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "kn-engine-preset-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.ini");
        let mut s = full_test_state(path.clone());

        // Lock `water_quality` via simulated environment override to verify env-lock preservation.
        let water_pos = s
            .opts
            .iter()
            .position(|o| o.def.key == "water_quality")
            .expect("water_quality");
        let low_idx = s.opts[water_pos]
            .def
            .choices
            .iter()
            .position(|c| c.text == "low")
            .expect("low choice");
        s.opts[water_pos].env = Some(("low".to_owned(), 0.0));
        s.opts[water_pos].wanted = Some(low_idx);

        // Fresh un-overridden state matches Preset 1 (Console Series X).
        assert_eq!(EngineTool::QualityPreset.current_index(&s), 1);

        // Apply Preset 2: FPS Boost.
        QUEUED.store(false, Ordering::Release);
        EngineTool::QualityPreset.apply_index(&mut s, 2);
        assert_eq!(EngineTool::QualityPreset.current_index(&s), 2);
        assert!(QUEUED.load(Ordering::Acquire));
        // Env-locked `water_quality` must remain untouched (`Some(low_idx)` instead of `"high"`).
        assert_eq!(s.opts[water_pos].wanted, Some(low_idx));
        assert_eq!(s.opts[water_pos].queued, None);

        let opt_text = |state: &State, key: &str| -> Option<&'static str> {
            let o = state.opts.iter().find(|o| o.def.key == key).expect(key);
            o.wanted.map(|i| o.def.choices[i].text)
        };
        assert_eq!(opt_text(&s, "volumetrics_quality"), Some("medium"));
        assert_eq!(opt_text(&s, "volumetrics_lighting_quality"), Some("low"));
        assert_eq!(opt_text(&s, "water_reflection_res_x"), Some("256"));
        assert_eq!(opt_text(&s, "water_reflection_res_y"), Some("128"));
        assert_eq!(opt_text(&s, "grass_lod"), Some("0.75"));
        assert_eq!(opt_text(&s, "small_cull_threshold"), Some("2"));
        assert_eq!(opt_text(&s, "particle_quality"), Some("low"));

        // Apply Preset 3: PC High (resets previous FPS Boost tweaks to stock first, then applies PC High).
        QUEUED.store(false, Ordering::Release);
        EngineTool::QualityPreset.apply_index(&mut s, 3);
        assert_eq!(EngineTool::QualityPreset.current_index(&s), 3);
        assert!(QUEUED.load(Ordering::Acquire));
        assert_eq!(opt_text(&s, "particle_quality"), None);
        assert_eq!(opt_text(&s, "small_cull_threshold"), None);
        assert_eq!(opt_text(&s, "lighting_quality"), Some("high"));
        assert_eq!(opt_text(&s, "volumetrics_quality"), Some("ultra"));
        assert_eq!(opt_text(&s, "water_reflection_res_x"), Some("1024"));
        assert_eq!(opt_text(&s, "water_reflection_res_y"), Some("512"));
        assert_eq!(opt_text(&s, "vehicle_hd_count"), Some("4"));
        assert_eq!(opt_text(&s, "manual_mip_bias"), Some("-0.5"));

        // Apply Preset 4: PC Ultra+ (keeps volumetrics/water at Series X Custom default, sets safe 1024x512 reflection & 4 HD vehicles, and updates `LOD_WANT` to 1.5f32).
        super::super::LOD_WANT.store(0, Ordering::Relaxed);
        super::super::PRESET_SETTLE_ASKS.store(0, Ordering::Release);
        QUEUED.store(false, Ordering::Release);
        EngineTool::QualityPreset.apply_index(&mut s, 4);
        assert_eq!(EngineTool::QualityPreset.current_index(&s), 4);
        assert!(QUEUED.load(Ordering::Acquire));
        assert_eq!(
            super::super::PRESET_SETTLE_ASKS.load(Ordering::Acquire),
            super::super::PRESET_SETTLE_WINDOW
        );
        assert_eq!(opt_text(&s, "volumetrics_quality"), None);
        assert_eq!(opt_text(&s, "directional_shadow_quality"), Some("ultra"));
        assert_eq!(opt_text(&s, "water_reflection_res_x"), Some("1024"));
        assert_eq!(opt_text(&s, "water_reflection_res_y"), Some("512"));
        assert_eq!(opt_text(&s, "tree_tessellation_enabled"), None);
        assert_eq!(opt_text(&s, "vehicle_hd_count"), Some("4"));
        assert_eq!(opt_text(&s, "lod_scale"), Some("1.5"));
        assert_eq!(
            super::super::LOD_WANT.load(Ordering::Relaxed),
            1.5f32.to_bits()
        );
        assert!(s.menu.note.is_some());
        for opt in &s.opts {
            if opt.queued.is_some() {
                assert_eq!(
                    opt.def.when,
                    When::Now,
                    "bulk preset queued non-When::Now option {}",
                    opt.def.key
                );
            }
        }
        // Env-locked `water_quality` is still untouched!
        assert_eq!(s.opts[water_pos].wanted, Some(low_idx));

        // Saved settings.ini parses cleanly with no stray temp file left behind.
        assert!(!path.with_extension("ini.new").exists());
        let saved_text = std::fs::read_to_string(&path).expect("saved settings.ini");
        let parsed = file::File::parse(&saved_text);
        assert_eq!(parsed.strays().count(), 0);
        assert!(
            parsed
                .entries()
                .any(|e| e.key == "directional_shadow_quality" && e.value == "ultra")
        );
        assert!(
            !parsed.entries().any(|e| e.value.eq_ignore_ascii_case("max")),
            "no legacy `max` value may ever be written"
        );
        assert!(
            !parsed.entries().any(|e| e.key == "water_quality"),
            "env-locked water_quality must not be written by batch preset"
        );

        // Manually tweaking one option switches `QualityPreset` indicator to 0 (`Custom / Current`).
        let tree_pos = s
            .opts
            .iter()
            .position(|o| o.def.key == "tree_quality")
            .expect("tree_quality");
        change(&mut s, tree_pos, Some(0));
        assert_eq!(EngineTool::QualityPreset.current_index(&s), 0);

        // Stepping forward from `Custom / Current` (0) lands on Preset 1 (Console Series X),
        // resetting all non-env-locked options back to None and clearing `LOD_WANT`.
        step_item_direct(&mut s, Item::EngineTool(EngineTool::QualityPreset), 1);
        assert_eq!(EngineTool::QualityPreset.current_index(&s), 1);
        assert_eq!(opt_text(&s, "volumetrics_quality"), None);
        assert_eq!(opt_text(&s, "lod_scale"), None);
        assert_eq!(super::super::LOD_WANT.load(Ordering::Relaxed), 0);
        assert_eq!(s.opts[water_pos].wanted, Some(low_idx));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cycling_engine_presets_25_times_coalesces_live_only_and_round_trips() {
        let _serial = super::super::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "kn-engine-preset-25x-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.ini");
        let mut s = full_test_state(path.clone());
        s.applied = true;

        // No setting in SETTINGS may offer `"max"` as a selectable choice.
        for def in kn_game::settings::SETTINGS {
            assert!(
                !def.choices.iter().any(|c| c.text.eq_ignore_ascii_case("max")),
                "{} still offers `max` choice",
                def.key
            );
        }

        let sequence: [usize; 25] = [
            1, 2, 3, 4, 2, 4, 1, 3, 4, 3, 2, 1, 4, 2, 3, 1, 2, 4, 3, 1, 4, 1, 2, 3, 4,
        ];
        for (step, &preset_idx) in sequence.iter().enumerate() {
            super::super::PRESET_SETTLE_ASKS.store(0, Ordering::Release);
            apply_engine_preset(&mut s, preset_idx);
            assert_eq!(
                detect_engine_preset(&s),
                preset_idx,
                "step {step} preset {preset_idx} failed detect_engine_preset round-trip"
            );
            let overrides = preset_overrides(preset_idx).expect("valid preset");
            let mut saw_queued = false;
            for opt in &s.opts {
                if !is_visible_engine_opt(opt.def) {
                    continue;
                }
                let expected = expected_preset_pick(opt.def, overrides);
                assert_eq!(
                    opt.wanted, expected,
                    "step {step} preset {preset_idx} key {} wanted mismatch",
                    opt.def.key
                );
                if let Some(q) = opt.queued {
                    saw_queued = true;
                    assert_eq!(
                        opt.def.when,
                        When::Now,
                        "step {step} preset {preset_idx} queued non-live option {} ({:?})",
                        opt.def.key,
                        opt.def.when
                    );
                    assert_eq!(
                        q, opt.wanted,
                        "step {step} preset {preset_idx} key {} queued != wanted",
                        opt.def.key
                    );
                }
            }
            if step > 0 {
                assert!(
                    saw_queued,
                    "step {step} transition to preset {preset_idx} should queue When::Now fields"
                );
                assert_eq!(
                    super::super::PRESET_SETTLE_ASKS.load(Ordering::Acquire),
                    super::super::PRESET_SETTLE_WINDOW,
                    "step {step} preset {preset_idx} failed to arm 30-ask debounce"
                );
            }
        }

        let saved_text = std::fs::read_to_string(&path).expect("saved settings.ini");
        let parsed = file::File::parse(&saved_text);
        assert_eq!(parsed.strays().count(), 0);
        assert!(
            !parsed.entries().any(|e| e.value.eq_ignore_ascii_case("max")),
            "saved settings.ini must never contain `max`"
        );

        super::super::PRESET_SETTLE_ASKS.store(0, Ordering::Release);
        QUEUED.store(false, Ordering::Release);
        super::super::LOD_WANT.store(0, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn series_x_custom_default_and_ultra_choice_display_localized_before_first_apply() {
        struct RestoreLang(&'static str);
        impl Drop for RestoreLang {
            fn drop(&mut self) {
                kn_core::i18n::set_language(Some(self.0));
            }
        }
        let _guard = RestoreLang(kn_core::i18n::language());

        let vol_def = kn_game::settings::SETTINGS
            .iter()
            .find(|s| s.key == "volumetrics_quality")
            .expect("volumetrics_quality");
        let opt = super::super::Opt {
            def: vol_def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: None,
        };

        kn_core::i18n::set_language(Some("zh-CN"));
        assert_eq!(opt.display_text(None), "游戏原值 (自定义)");
        assert_eq!(opt.display_text(Some(3)), "超高");

        kn_core::i18n::set_language(Some("zh-TW"));
        assert_eq!(opt.display_text(None), "遊戲原值 (自訂)");
        assert_eq!(opt.display_text(Some(3)), "超高");

        kn_core::i18n::set_language(Some("en"));
        assert_eq!(opt.display_text(None), "title (custom)");
        assert_eq!(opt.display_text(Some(3)), "ultra");
    }
}
