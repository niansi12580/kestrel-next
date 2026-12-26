//! The layer's settings for the title (`kn_game::settings`): the
//! settings file beside the saves, the values it gives put into the
//! title's settings blocks at the title's own points, and the menu over
//! the game that changes them (F10, [`input`]).
//!
//! How a value reaches the title: at the entry of every
//! `frame_settings_mgr_apply` ([`applying`]), the block the title is about
//! to make current gets every value of ours, so the boot apply has them
//! before anything reads them. What this run puts in is fixed at the start
//! for an option that takes effect at the next start. An option that takes
//! effect while the title runs is changed the way the title's menu pages
//! change a setting: at the entry of the condition of the settings
//! manager's update ([`asking`]), which the title asks every frame, a copy
//! of the current block with the new value goes to the manager's set. The set keeps it as
//! pending, which the update then commits through the apply, or, for a
//! field of the title's restart list, as restart-pending with a frame
//! reset asked for, which the render thread commits at its next frame
//! boundary before it makes the renderer's resources again
//! (`kn_game::settings::When::Reset`).

mod file;
mod menu;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use kn_game::hooks::SettingsManager;
use kn_game::settings::{BLOCK_SIZE, Kind, SETTINGS, Setting, Target, When, size, size_of};

pub(crate) use menu::{on_mouse_motion, on_mouse_release};
pub use menu::{
    BACK, CONFIRM, DOWN, FIRST_PERSON, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, TOGGLE, UP, input,
    input_with_state, is_open, on_mouse_click, on_mouse_move, on_mouse_right_click, on_mouse_wheel,
};
#[cfg(test)]
pub(crate) use menu::{SWALLOW_MAX, Swallow};

/// An option's value: one of its choices, or `None`, the title's own (the
/// layer's, for one of the layer's options).
type Pick = Option<usize>;

struct Opt {
    def: &'static Setting,
    /// The file's value.
    wanted: Pick,
    /// What this run puts into the title: the file's value at the start for
    /// an option that takes effect at the next start, the last one given to
    /// the title for one that takes effect at once.
    running: Pick,
    /// A change of an option that takes effect at once, waiting for the
    /// manager's next update.
    queued: Option<Pick>,
    /// The title's own value as its blocks carry it where ours is not in
    /// them (read at its first apply for every option).
    title: Option<f64>,
    /// The environment's value, when a variable fixes the option: its text
    /// and the number.
    env: Option<(String, f64)>,
}

impl Opt {
    /// The number this run writes, if any.
    fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    /// When a change takes effect in this run. One of the layer's own
    /// options does not go through the title's settings manager.
    fn when(&self, live: bool) -> When {
        match self.def.when {
            When::Now | When::Reset if !live && self.def.target.in_block() => {
                When::Start("no hook of the condition of the settings manager's update")
            }
            When::Reset
                if matches!(
                    self.def.target,
                    Target::Upscaler | Target::UpscalerScale | Target::FsrVersion
                ) && !kn_gpu::dlss::live() =>
            {
                When::Start("neither DLSS nor FSR is there, or no hook of the title's frame reset")
            }
            w => w,
        }
    }

    fn text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => self.def.choices[i].text.to_owned(),
            None if let Some(ours) = self.def.target.layer_default() => format!("default ({ours})"),
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    /// Display text for the F10 overlay menu (localised, unlike [`Self::text`]).
    fn display_text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => display_choice(self.def.target, self.def.choices[i].text),
            None if let Some(ours) = self.def.target.layer_default() => {
                let default_word = kn_core::i18n::text("menu.value.default");
                let ours_label = match self.def.target {
                    Target::Upscaler | Target::FrameGenerator => {
                        kn_core::i18n::text("menu.default.dlss_or_fsr").to_owned()
                    }
                    Target::FsrVersion => {
                        kn_core::i18n::text("menu.default.fsr_version").to_owned()
                    }
                    Target::Borderless => kn_core::i18n::text("menu.choice.auto").to_owned(),
                    Target::Fov(_) => kn_core::i18n::text("menu.default.titles_own").to_owned(),
                    _ => display_choice(self.def.target, ours),
                };
                format!("{default_word} ({ours_label})")
            }
            None => {
                let title_word = kn_core::i18n::text("menu.value.title");
                match self.title {
                    Some(v) => {
                        let choice = display_choice(self.def.target, &self.number(v));
                        format!("{title_word} ({choice})")
                    }
                    None if let Some(sx) = self.def.series_x => {
                        let choice = display_choice(self.def.target, sx);
                        format!("{title_word} ({choice})")
                    }
                    None => title_word.to_owned(),
                }
            }
        }
    }

    /// A number as its choice's text if one has it.
    fn number(&self, v: f64) -> String {
        if self.def.target == Target::FsrVersion && v.abs() < 1e-4 {
            return "auto".to_owned();
        }
        if let Some(c) = self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
            return c.text.to_owned();
        }
        if let Some(text) = self.def.title_only_choice(v) {
            return text.to_owned();
        }
        if let Target::OutputSize { .. } = self.def.target {
            let (w, h) = size_of(v);
            return format!("{w}x{h}");
        }
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

struct State {
    path: PathBuf,
    file: file::File,
    opts: Vec<Opt>,
    menu: menu::Menu,
    /// The title's settings manager as the hooks found it, and whether its
    /// update is hooked (changes at once).
    manager: Option<&'static SettingsManager>,
    live: bool,
    /// The title's first apply was seen.
    applied: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// A change waits for the manager's update: the one thing the update's
/// hook reads while none does.
static QUEUED: AtomicBool = AtomicBool::new(false);
/// The title's settings manager update's condition was hooked: a change
/// made while the title runs takes effect at once, and [`asking`] runs
/// every frame (the LOD scale's hold rides on it).
static LIVE: AtomicBool = AtomicBool::new(false);
/// The key of the option the LOD scale's hold follows (`lod_scale` in Kestrel-Next).
const LOD_KEY: &str = "lod_scale";
/// The world LOD scale the `lod_scale` option asked for, as f32 bits (`0` =
/// nothing asked): the title's LOD start-up stores 1.0 over it and a
/// subsystem init 0.0, and its per-frame consumer divides by it, so
/// [`lod_scale_once`] puts the asked value back.
static LOD_WANT: AtomicU32 = AtomicU32::new(0);
/// Where the title keeps that scale in the image (the table's global; `0`
/// until `apps/kestrel-next` `hooks.rs` `lod_scale` installed it).
static LOD_SCALE_AT: AtomicUsize = AtomicUsize::new(0);
/// Where the title keeps the LOD metres global (`+0x6b520b0`) derived from
/// `lod_scale` (`clamp(scale, 0.0, 1.0) * 950.0 + 50.0` at `+0x5edebc0`).
static LOD_METRES_AT: AtomicUsize = AtomicUsize::new(0);
/// Corrections said so far, to the log's sixteen lines a run.
static LOD_SAID: AtomicU8 = AtomicU8::new(0);
/// The base governor owns tiers 0..=6. Only sustained frame pressure at tier 6
/// can engage the optional object-distance tiers 7 and 8.
static ADAPTIVE_WANT_TIER: AtomicU8 = AtomicU8::new(0);
static ADAPTIVE_TARGET_FPS: AtomicU32 = AtomicU32::new(0);
static ADAPTIVE_DISTANCE_ON: AtomicBool = AtomicBool::new(false);
/// The explicit Engine setting wins even when distance adaptation is on.
static LOD_OVERRIDE: AtomicBool = AtomicBool::new(false);
static ADAPTIVE_DISTANCE_PRESSURE: AtomicI8 = AtomicI8::new(0);
/// Tier committed into the title's settings block (0..=8).
static ADAPTIVE_APPLIED_TIER: AtomicU8 = AtomicU8::new(0);
/// True when `adaptive_lod` was turned `off` (`dist_scale == 1.0`), bypassing
/// the inter-tier cooldown so stock `1.0` restores on the very next frame.
static ADAPTIVE_SNAP_OFF: AtomicBool = AtomicBool::new(false);
/// Per-frame `asking()` cooldown (`0..=45`, ~1.5 s at 30 FPS) preventing rapid
/// settings-block commits across tier boundaries.
static ADAPTIVE_COOLDOWN_ASKS: AtomicU8 = AtomicU8::new(0);
/// Where the title keeps `g_frame_reset_request` in the image (`0` until
/// `apps/kestrel-next` `hooks.rs` `upscaler_mode` installed it), so live `F10`
/// changes to `fsr_version` trigger the same frame reset as `upscaler` /
/// `upscaler_mode`.
static RESET_REQUEST_AT: AtomicUsize = AtomicUsize::new(0);
/// Lock-free mirror of `State::applied` (true once the title's boot settings
/// apply has run).
static APPLIED: AtomicBool = AtomicBool::new(false);
/// Last FSR version override code (`0` = default/auto, `1` = `"4"`,
/// `2` = `"3.1"`, `u8::MAX` = uninitialised).
static LAST_FSR_OVERRIDE: AtomicU8 = AtomicU8::new(u8::MAX);
/// Lock-free mirror of `State::menu.open` so window-message handlers do not
/// contend on `STATE` every mouse move.
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
/// Per-frame `asking()` settle window armed by `apply_engine_preset()` so rapid
/// preset cycling in F10 coalesces into one clean settings-block commit.
pub(super) const PRESET_SETTLE_WINDOW: u8 = 30;
pub(super) static PRESET_SETTLE_ASKS: AtomicU8 = AtomicU8::new(0);
#[cfg(test)]
pub(super) static TEST_GLOBAL_LOCK: Mutex<()> = Mutex::new(());

pub(super) fn set_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Release);
}

#[cfg(test)]
pub(crate) fn set_menu_open_for_test(open: bool) {
    set_menu_open(open);
}

/// Holds [`asking`] commits while a renderer frame-reset is pending or while an
/// F10 engine-preset switch is still settling (30 asks, held at `>= 1` while the
/// F10 menu remains open so rapid cycling coalesces into a single commit).
fn should_hold_settings_commit(menu_open: bool, reset_pending: bool, settle: &AtomicU8) -> bool {
    if reset_pending {
        return true;
    }
    let rem = settle.load(Ordering::Acquire);
    if rem == 0 {
        return false;
    }
    let next = if menu_open {
        rem.saturating_sub(1).max(1)
    } else {
        rem - 1
    };
    settle.store(next, Ordering::Release);
    true
}

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn parse_fsr_version_value(text: &str) -> Option<f64> {
    match text.trim() {
        t if t.eq_ignore_ascii_case("default") || t.eq_ignore_ascii_case("auto") => Some(0.0),
        t if t == "4" || t == "4.1" || t == "4.1.2" || t.eq_ignore_ascii_case("fsr4") => {
            Some(4.0)
        }
        t if t == "3.1"
            || t == "3.1.6"
            || t == "3"
            || t.eq_ignore_ascii_case("fsr3")
            || t.eq_ignore_ascii_case("fsr3.1") =>
        {
            Some(3.1)
        }
        _ => None,
    }
}

fn sync_frame_rate_pacing(val: Option<f64>, update_clock: bool) {
    use kn_core::pacing::Rate;
    let rate = match val {
        None => None,
        Some(v) if v < 0.5 => Some(Rate::Uncut),
        Some(v) => {
            let fps = v.round() as u32;
            (1..=1000).contains(&fps).then_some(Rate::Fps(fps))
        }
    };
    kn_core::pacing::set_configured_rate(rate);
    if update_clock {
        kn_gpu::frame::apply_asked_rate();
    }
}

/// The choice of `s` whose text is `value` (any case) or whose number it
/// is; `Some(None)` for `default`, `None` if it is neither.
fn parse(s: &Setting, value: &str) -> Option<Pick> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    if s.target == Target::FsrVersion {
        return match parse_fsr_version_value(trimmed)? {
            v if v.abs() < 1e-4 => Some(None),
            v => s
                .choices
                .iter()
                .position(|c| (c.value - v).abs() < 1e-4)
                .map(Some),
        };
    }
    if let Some(i) = s
        .choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(trimmed))
    {
        return Some(Some(i));
    }
    let n = trimmed.parse::<f64>().ok()?;
    s.choices
        .iter()
        .position(|c| (c.value - n).abs() < 1e-4)
        .map(Some)
}

fn parse_scale_env(text: &str, min: f64, max: f64) -> Option<f64> {
    let t = text.trim();
    let v = if let Some(pct) = t.strip_suffix('%') {
        pct.trim().parse::<f64>().ok()? / 100.0
    } else {
        t.parse::<f64>().ok()?
    };
    (v.is_finite() && (min..=max).contains(&v)).then_some(v)
}

/// The environment's value for `s`, if a variable fixes it.
fn env(s: &Setting) -> Option<(String, f64)> {
    let var = s.env?;
    let text = kn_core::env_var(var).ok()?;
    let value = match s.target {
        Target::UpscalerScale => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (0.33..=1.0).contains(v)),
        // The title's cap takes 0 as its own "no limit" (1,000 frames a
        // second, a 1 ms frame time) and the frame clock reads the same
        // variable (`kn_core::pacing`). Every other field keeps 1..=1000.
        Target::Field { .. } if s.key == "frame_rate" => {
            kn_core::pacing::parse_rate(text.trim()).map(|rate| f64::from(rate.title()))
        }
        Target::Field { .. } => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=1000).contains(r))
            .map(f64::from),
        Target::FsrVersion => parse_fsr_version_value(text.trim()),
        // One of the option's own values, by its text, or its number; off
        // also leaves the title's upscaler unhooked
        // (`kn_gpu::dlss::wanted`).
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A strength from 0 to 1, or off.
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        Target::Borderless | Target::RayTracing => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t if s.target == Target::RayTracing && t.eq_ignore_ascii_case("standby") => Some(0.0),
            t if s.target == Target::RayTracing && t.eq_ignore_ascii_case("false") => Some(0.0),
            t if s.target == Target::RayTracing && t.eq_ignore_ascii_case("true") => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::Exposure => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (-2.0..=2.0).contains(v)),
        },
        // One of the option's own values, by its text.
        Target::Reflex => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        // Also the switch's old numbers, which the documented variable
        // takes: 0 off, 1 on.
        Target::AntiLag2 => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // The same, or the variable's numbers: 0 none, 1 or 2 one picture
        // to each frame, 3 two, 4 three.
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // One of the title's sizes, by its text (`2560x1440`).
        Target::OutputSize { .. } => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        // The levels down, 0 to 2 (0 or 1 for a switch), or one of the
        // option's own values.
        Target::TextureDetail => match text.trim() {
            "-1" => Some(-1.0),
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t if t.eq_ignore_ascii_case("auto") => Some(-1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::StreamBudget => match text.trim() {
            "0" => Some(0.0),
            t if t.eq_ignore_ascii_case("auto") => Some(0.0),
            t if t.eq_ignore_ascii_case("full") || t.eq_ignore_ascii_case("unlimited") => Some(-1.0),
            t => t
                .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c.is_ascii_whitespace())
                .parse::<u32>()
                .ok()
                .filter(|&mb| (512..=8192).contains(&mb))
                .map(f64::from),
        },
        Target::FirstPerson | Target::Vignette | Target::DarnerMouse => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::DepthOfField | Target::AdaptiveLodDistance => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => Some(0.0),
            "1" | "on" | "true" | "yes" => Some(1.0),
            _ => None,
        },
        Target::VrMode => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "screen" => Some(0.0),
            "1" | "immersive" => Some(1.0),
            _ => None,
        },
        Target::VrHud => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "world" => Some(0.0),
            "1" | "panel" => Some(1.0),
            _ => None,
        },
        Target::VrHands | Target::VrHeadLook => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => Some(0.0),
            "1" | "on" | "true" | "yes" => Some(1.0),
            _ => None,
        },
        Target::DrawScale => parse_scale_env(&text, 0.20, 1.50),
        Target::CrowdDensity | Target::TrafficDensity => parse_scale_env(&text, 0.0, 1.50),
        Target::RumbleStrength => match text.trim() {
            t if t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") => Some(0.0),
            t if t.eq_ignore_ascii_case("on") || t.eq_ignore_ascii_case("true") => Some(1.0),
            t => parse_scale_env(t, 0.0, 1.0).or_else(|| {
                let pct = t.parse::<f64>().ok()?;
                (pct.is_finite() && (1.0..=100.0).contains(&pct)).then_some(pct / 100.0)
            }),
        },
        Target::Fov(_) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (60.0..=150.0).contains(v)),
        Target::AdaptiveLod => {
            let t = text.trim();
            if t == "0" || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") {
                Some(0.0)
            } else {
                let num = t
                    .strip_suffix("fps")
                    .or_else(|| t.strip_suffix("FPS"))
                    .unwrap_or(t)
                    .trim();
                num.parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && (15.0..=120.0).contains(v))
            }
        }
        Target::WaveMode => match text.trim() {
            "0" => Some(0.0),
            "32" => Some(32.0),
            "64" => Some(64.0),
            t if t.eq_ignore_ascii_case("auto") => Some(0.0),
            t if t.eq_ignore_ascii_case("wave32") => Some(32.0),
            t if t.eq_ignore_ascii_case("wave64") => Some(64.0),
            _ => None,
        },
        Target::Language => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("system") {
                Some(-1.0)
            } else {
                kn_core::i18n::language_tag(trimmed)
                    .and_then(|tag| s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(tag)))
                    .map(|c| c.value)
            }
        }
    };
    match value {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!("settings: {var}={text} is not a value this option takes, not used");
            None
        }
    }
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default); nothing for the others.
fn ours(target: Target, value: Option<f64>) {
    use kn_gpu::reflex::{self, Mode};
    match target {
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::AntiLag2 => kn_gpu::antilag::set(value == Some(1.0)),
        Target::FrameGeneration => {
            kn_gpu::dlssfg::ask(value.unwrap_or(0.0) as u32);
        }
        Target::Upscaler => kn_gpu::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => kn_gpu::dlss::ask_scale(value.unwrap_or(2.0 / 3.0)),
        Target::FsrVersion => {
            let (choice, code) = match value {
                Some(v) if (v - 4.0).abs() < 1e-4 => (Some("4"), 1u8),
                Some(v) if (v - 3.1).abs() < 1e-4 => (Some("3.1"), 2u8),
                _ => (None, 0u8),
            };
            kn_gpu::fsr::set_version_override(choice);
            kn_gpu::fsrfg::set_version_override(choice);
            let prev = LAST_FSR_OVERRIDE.swap(code, Ordering::AcqRel);
            let at = RESET_REQUEST_AT.load(Ordering::Acquire);
            if prev != u8::MAX && prev != code && at != 0 && APPLIED.load(Ordering::Acquire) {
                // SAFETY: `g_frame_reset_request` in the mapped title image
                // (`kn_game::hooks::UpscalerMode::reset_request`), a byte set
                // to 1 to ask the render thread for a frame reset at the next
                // frame boundary.
                unsafe { (*(at as *const AtomicU8)).store(1, Ordering::Release) };
            }
        }
        Target::Sharpening => kn_gpu::sharpen::ask(value.unwrap_or(0.0)),
        Target::Exposure => kn_gpu::planes::ask_exposure(value.unwrap_or(0.0)),
        Target::Borderless => kn_gpu::ask_borderless(value.map(|v| v >= 0.5)),
        Target::RayTracing => kn_gpu::ask_ray_tracing(value.map(|v| v >= 0.5)),
        Target::FrameGenerator => kn_gpu::dlssfg::ask_generator(value.map(|v| v as u32)),
        Target::TextureDetail => {
            let mode = match value {
                None => None,
                Some(v) if v < 0.0 => None,
                Some(v) => Some(v as u32),
            };
            kn_gpu::cardmem::ask_texture_drop_mode(mode);
        }
        Target::StreamBudget => {
            let bytes = match value {
                None => None,
                Some(v) if v < 0.0 => Some(kn_gpu::pager::STREAM_BUDGET_UNLIMITED),
                Some(v) if v == 0.0 => None,
                Some(mb) => Some((mb as u64) << 20),
            };
            kn_gpu::pager::ask_stream_budget(bytes);
        }
        Target::AdaptiveLod => {
            let target = value.unwrap_or(0.0) as u32;
            ADAPTIVE_TARGET_FPS.store(target, Ordering::Release);
            ADAPTIVE_DISTANCE_PRESSURE.store(0, Ordering::Relaxed);
            ADAPTIVE_WANT_TIER.fetch_min(6, Ordering::AcqRel);
            kn_gpu::ask_adaptive_lod(target);
        }
        Target::AdaptiveLodDistance => {
            let on = value == Some(1.0);
            ADAPTIVE_DISTANCE_ON.store(on, Ordering::Release);
            ADAPTIVE_DISTANCE_PRESSURE.store(0, Ordering::Relaxed);
            ADAPTIVE_WANT_TIER.fetch_min(6, Ordering::AcqRel);
            if on {
                kn_gpu::set_frame_telemetry_hook(adaptive_distance_frame);
            }
        }
        Target::WaveMode => kn_gpu::ask_wave_mode(value.map(|v| v as u32)),
        Target::FirstPerson => crate::firstperson::set(value == Some(1.0)),
        Target::Fov(view) => crate::fov::set(view, value.map(|v| v as f32)),
        Target::Vignette => crate::screenfx::set(value == Some(0.0)),
        Target::DepthOfField => {
            let on = value.is_none_or(|v| v >= 0.5);
            kn_gpu::dof::set_off(!on);
        }
        Target::DarnerMouse => crate::modules::gameinput::mnk::set_enabled(value == Some(1.0)),
        Target::RumbleStrength => {
            crate::modules::gameinput::set_rumble_scale(value.unwrap_or(1.0) as f32);
        }
        Target::CrowdDensity => crate::population::set_crowd(value.map(|v| v as f32)),
        Target::TrafficDensity => crate::population::set_traffic(value.map(|v| v as f32)),
        Target::VrMode => kn_gpu::vr::set_live_mode_immersive(value.is_none_or(|v| v >= 0.5)),
        Target::VrHands => kn_gpu::vr::set_live_hands(value.is_none_or(|v| v >= 0.5)),
        Target::VrHeadLook => kn_gpu::vr::set_live_head_look(value.is_none_or(|v| v >= 0.5)),
        Target::VrHud => kn_gpu::vr::set_live_hud_panel(value.is_none_or(|v| v >= 0.5)),
        Target::Language => {
            const LANG_TAGS: [&str; 7] = ["en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW"];
            let tag = match value {
                Some(v) if v < 0.0 => Some("auto"),
                Some(v) => LANG_TAGS.get(v as usize).copied(),
                None => None,
            };
            kn_core::i18n::set_language(tag);
        }
        Target::OutputSize { .. } => kn_gpu::ask_output_resolution(value.map(size_of)),
        Target::Field { .. } | Target::DrawScale => {}
    }
}

pub fn display_choice(target: Target, text: &str) -> String {
    if target == Target::Language {
        return kn_core::i18n::language_name(text).unwrap_or(text).to_owned();
    }
    if target == Target::FsrVersion {
        let key = match text {
            "4" => Some("menu.choice.fsr_4"),
            "3.1" => Some("menu.choice.fsr_3_1"),
            "auto" => Some("menu.choice.auto"),
            _ => None,
        };
        if let Some(k) = key {
            return kn_core::i18n::text(k).to_owned();
        }
    }
    if target == Target::VrMode {
        let key = match text {
            "immersive" => Some("menu.choice.vr_immersive"),
            "screen" => Some("menu.choice.vr_screen"),
            _ => None,
        };
        if let Some(k) = key {
            return kn_core::i18n::text(k).to_owned();
        }
    }
    if target == Target::VrHud {
        let key = match text {
            "panel" => Some("menu.choice.vr_hud_panel"),
            "world" => Some("menu.choice.vr_hud_world"),
            _ => None,
        };
        if let Some(k) = key {
            return kn_core::i18n::text(k).to_owned();
        }
    }
    if text.eq_ignore_ascii_case("dlss") {
        return "DLSS".to_owned();
    }
    if text.eq_ignore_ascii_case("fsr") {
        return "FSR".to_owned();
    }
    if text.eq_ignore_ascii_case("wave32") {
        return "Wave32".to_owned();
    }
    if text.eq_ignore_ascii_case("wave64") {
        return "Wave64".to_owned();
    }
    let key = match text {
        "off" => Some("menu.choice.off"),
        "on" => Some("menu.choice.on"),
        "low" => Some("menu.choice.low"),
        "medium" => Some("menu.choice.medium"),
        "high" => Some("menu.choice.high"),
        "ultra" => Some("menu.choice.ultra"),
        "custom" => Some("menu.choice.custom"),
        "special" => Some("menu.choice.special"),
        "native" => Some("menu.choice.native"),
        "quality" => Some("menu.choice.quality"),
        "balanced" => Some("menu.choice.balanced"),
        "performance" => Some("menu.choice.performance"),
        "ultra performance" => Some("menu.choice.ultra_performance"),
        "boost" => Some("menu.choice.boost"),
        "full" => Some("menu.choice.full"),
        "1 level down" => Some("menu.choice.1_level_down"),
        "2 levels down" => Some("menu.choice.2_levels_down"),
        "auto" => Some("menu.choice.auto"),
        "uncap" => Some("menu.choice.uncap"),
        _ => None,
    };
    key.map_or_else(|| text.to_owned(), |k| kn_core::i18n::text(k).to_owned())
}

/// How one of the layer's own options stands, where it can say: a line
/// for the menu, empty with nothing to say.
fn ours_status(target: Target) -> String {
    match target {
        Target::Reflex => kn_gpu::reflex::status(),
        // The menu's line for Anti-Lag 2 comes with its status text.
        Target::AntiLag2 => String::new(),
        Target::FrameGeneration => kn_gpu::dlssfg::status(),
        Target::Upscaler | Target::UpscalerScale | Target::FsrVersion => kn_gpu::dlss::status(),
        Target::Sharpening => kn_gpu::sharpen::status(),
        Target::Exposure => kn_gpu::planes::exposure_status(),
        Target::Borderless => kn_gpu::borderless_status(),
        Target::RayTracing => kn_gpu::ray_tracing_status(),
        Target::FrameGenerator => kn_gpu::dlssfg::status(),
        Target::TextureDetail => kn_gpu::cardmem::texture_drop_status(),
        Target::StreamBudget => kn_gpu::pager::stream_budget_status(),
        Target::AdaptiveLod => kn_gpu::adaptive_lod_status(),
        Target::AdaptiveLodDistance => {
            let tier = ADAPTIVE_APPLIED_TIER.load(Ordering::Acquire);
            if tier > 6 {
                format!("LOD {tier}/8 · ×{:.2}", adaptive_distance_factor(tier))
            } else {
                String::new()
            }
        }
        Target::WaveMode => kn_gpu::wave_mode_status(),
        Target::CrowdDensity => crate::population::crowd_status(),
        Target::TrafficDensity => crate::population::traffic_status(),
        Target::Language
        | Target::FirstPerson
        | Target::Fov(_)
        | Target::Vignette
        | Target::DepthOfField
        | Target::DarnerMouse
        | Target::RumbleStrength
        | Target::DrawScale
        | Target::VrMode
        | Target::VrHands
        | Target::VrHeadLook
        | Target::VrHud
        | Target::Field { .. }
        | Target::OutputSize { .. } => String::new(),
    }
}

/// Writes the file's text, through a new file put in its place.
fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("ini.new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

/// Reads the settings file at `path`, writing it with its defaults first
/// if there is none, and says in the log what it changes. Call before the
/// title runs.
/// Returns the explicitly requested output resolution `(width, height)` from
/// `KN_RESOLUTION` or `settings.ini`, or `None` when left at default.
pub fn requested_resolution() -> Option<(u32, u32)> {
    let guard = state();
    let s = guard.as_ref()?;
    for o in &s.opts {
        if matches!(o.def.target, Target::OutputSize { .. }) {
            let val = o
                .env
                .as_ref()
                .map(|(_, v)| *v)
                .or_else(|| o.running.map(|i| o.def.choices[i].value));
            if let Some(v) = val {
                return Some(size_of(v));
            }
        }
    }
    None
}

fn load_entries_into_opts(path: &Path, file: &mut file::File, opts: &mut [Opt]) -> bool {
    for line in file.strays() {
        tracing::warn!(
            "settings: {} line {line}: not a `key = value` line, ignored",
            path.display()
        );
    }
    let mut healed = Vec::new();
    for e in file.entries() {
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        match parse(o.def, e.value) {
            Some(pick) => o.wanted = pick,
            None if o.def.title_only_choice(4.0).is_some()
                && e.value.trim().eq_ignore_ascii_case("max") =>
            {
                o.wanted = None;
                healed.push((o.def.key, o.def.page, e.line));
            }
            None => tracing::warn!(
                "settings: {} line {}: `{}` is not a value of {} ({}), ignored",
                path.display(),
                e.line,
                e.value,
                e.key,
                file::values(o.def)
            ),
        }
    }
    if healed.is_empty() {
        return false;
    }
    for (key, page, line) in healed {
        file.set(key, "default", page);
        tracing::info!(
            "settings: {} line {line}: healed legacy `{key} = max` to `default` (restoring the title's native Custom tier)",
            path.display()
        );
    }
    true
}

pub fn load(path: PathBuf) {
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = file::default_text();
            match save(&path, &text) {
                Ok(()) => println!(
                    "settings       {} written with its defaults",
                    path.display()
                ),
                Err(e) => tracing::warn!(
                    "settings: {} not written ({e}), the defaults are used",
                    path.display()
                ),
            }
            text
        }
        Err(e) => {
            tracing::warn!(
                "settings: {} not read ({e}), the defaults are used",
                path.display()
            );
            String::new()
        }
    };
    let mut file = file::File::parse(&text);
    let mut opts: Vec<Opt> = SETTINGS
        .iter()
        .map(|def| Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: env(def),
        })
        .collect();
    if load_entries_into_opts(&path, &mut file, &mut opts) {
        let _ = save(&path, &file.text());
    }
    APPLIED.store(false, Ordering::Release);
    PRESET_SETTLE_ASKS.store(0, Ordering::Release);
    LAST_FSR_OVERRIDE.store(u8::MAX, Ordering::Release);
    LOD_OVERRIDE.store(false, Ordering::Release);
    ADAPTIVE_WANT_TIER.store(0, Ordering::Release);
    ADAPTIVE_APPLIED_TIER.store(0, Ordering::Release);
    ADAPTIVE_SNAP_OFF.store(false, Ordering::Release);
    ADAPTIVE_COOLDOWN_ASKS.store(0, Ordering::Relaxed);
    for o in &mut opts {
        o.running = o.wanted;
        if o.def.key == "frame_rate" {
            sync_frame_rate_pacing(o.written(), false);
        }
        if !matches!(
            o.def.target,
            Target::Language
                | Target::VrMode
                | Target::VrHands
                | Target::VrHeadLook
                | Target::VrHud
        ) || o.written().is_some()
        {
            ours(o.def.target, o.written());
        }
    }
    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some())
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, o.def.env.unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       {}: {}{}",
        path.display(),
        if set.is_empty() {
            "every option at default (the title's own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.len(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts.iter().filter(|o| matches!(o.def.target, Target::OutputSize { .. })) {
        let given = match (&o.env, o.running) {
            (Some((_, v)), _) => format!("{} from {}", o.number(*v), o.def.env.unwrap_or_default()),
            (None, Some(i)) => format!("{} from {}", o.def.choices[i].text, path.display()),
            (None, None) => "the title's own, its saved setting".to_owned(),
        };
        println!("resolution     the title's output size this run: {given}");
    }
    set_menu_open(false);
    *state() = Some(State {
        path,
        file,
        opts,
        menu: menu::Menu::default(),
        manager: None,
        live: false,
        applied: false,
    });
    kn_gpu::on_alt_enter(alt_enter_switched);
}

fn alt_enter_switched(borderless: bool) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(o) = s.opts.iter().position(|o| o.def.target == Target::Borderless) else {
        return;
    };
    if s.opts[o].env.is_some() {
        return;
    }
    let target_val = f64::from(u8::from(borderless));
    let to = s.opts[o]
        .def
        .choices
        .iter()
        .position(|c| (c.value - target_val).abs() < 1e-4);
    if s.opts[o].wanted == to && s.opts[o].running == to {
        return;
    }
    let def = s.opts[o].def;
    s.opts[o].wanted = to;
    s.opts[o].running = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let _ = save(&s.path, &s.file.text());
    menu::refresh_if_open(s);
}

/// The title's settings manager is hooked: its apply always, its update's
/// condition if `live` (else every change waits for the next start).
pub fn hooked(manager: &'static SettingsManager, live: bool) {
    LIVE.store(live, Ordering::Relaxed);
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        kn_gpu::on_report(count::report);
    }
}

/// Whether the title's update's condition is hooked: a change made while
/// the title runs takes effect at once, and [`asking`] (with the LOD
/// scale's hold in it) runs every frame.
pub fn live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

/// Number of selectable values for `key` (`0` = default, `1..=choices.len()`
/// = explicit choices), or `None` if `key` is unknown.
pub fn setting_choice_count(key: &str) -> Option<usize> {
    let def = SETTINGS.iter().find(|s| s.key == key)?;
    Some(def.choices.len() + 1)
}

/// Current selected choice index for `key` (`0` = default, `1..=len` = explicit
/// choice), or `None` if settings are not loaded or `key` is unknown.
pub fn get_setting_choice(key: &str) -> Option<usize> {
    let guard = state();
    let s = guard.as_ref()?;
    let opt = s.opts.iter().find(|o| o.def.key == key)?;
    Some(match opt.wanted {
        None => 0,
        Some(i) => i + 1,
    })
}

/// Applies and persists a choice index (`0` = default, `1..=len` = explicit
/// choice) for `key` through `settings.ini` persistence and live apply.
/// Returns `false` if `key` is unknown, settings are not loaded, or `idx` is out of range.
pub fn set_setting_choice(key: &str, idx: usize) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let Some(pos) = s.opts.iter().position(|o| o.def.key == key) else {
        return false;
    };
    let max_idx = s.opts[pos].def.choices.len();
    if idx > max_idx {
        return false;
    }
    let pick = if idx == 0 { None } else { Some(idx - 1) };
    menu::change(s, pos, pick);
    menu::refresh_if_open(s);
    true
}

/// Where the title keeps its world LOD scale, in the image
/// (`kn_game::hooks::LodScale`).
pub fn lod_scale_at(at: usize) {
    LOD_SCALE_AT.store(at, Ordering::Relaxed);
}

/// Where the title keeps its world LOD metres global (`+0x6b520b0`), in the
/// image (`kn_game::hooks::LodScale`).
pub fn lod_metres_at(at: usize) {
    LOD_METRES_AT.store(at, Ordering::Relaxed);
}

/// Exact formula of the title's `+0x5edebc0` helper called by
/// `frame_settings_mgr_apply` (`+0x224361f`) right after writing `lod_scale`:
/// `clamp(lod_scale, 0.0, 1.0) * 950.0 + 50.0`.
#[inline]
fn lod_metres_bits(scale_bits: u32) -> u32 {
    if scale_bits == 0 {
        return 0;
    }
    let s = f32::from_bits(scale_bits);
    if !s.is_finite() {
        return 0;
    }
    (s.clamp(0.0, 1.0) * 950.0 + 50.0).to_bits()
}

/// Where the title keeps `g_frame_reset_request`, in the image
/// (`kn_game::hooks::UpscalerMode`).
pub fn reset_request_at(at: usize) {
    RESET_REQUEST_AT.store(at, Ordering::Release);
}

/// The value the `lod_scale` option asks this run for, `None` for the
/// title's own: as much of it as the hold needs (`0` = nothing asked).
fn lod_want(want: Option<f64>) {
    LOD_WANT.store(want.map_or(0, |v| (v as f32).to_bits()), Ordering::Relaxed);
}

/// Synchronizes [`LOD_WANT`] immediately when `lod_scale` changes from the F10
/// menu or an Engine Studio preset before the next settings-manager tick.
fn sync_lod_want(s: &State) {
    let Some(lod_opt) = s.opts.iter().find(|o| o.def.key == LOD_KEY) else {
        return;
    };
    let explicit = lod_opt
        .env
        .as_ref()
        .map(|(_, v)| *v)
        .or_else(|| lod_opt.wanted.map(|i| lod_opt.def.choices[i].value));
    LOD_OVERRIDE.store(explicit.is_some(), Ordering::Release);
    if let Some(v) = explicit {
        ADAPTIVE_WANT_TIER.fetch_min(6, Ordering::AcqRel);
        ADAPTIVE_DISTANCE_PRESSURE.store(0, Ordering::Relaxed);
        lod_want(Some(v).filter(|v| v.is_finite() && *v > 0.0));
        return;
    }
    let tier = ADAPTIVE_APPLIED_TIER.load(Ordering::Acquire);
    lod_want(scaled_lod(lod_opt.title, draw_scale_value(&s.opts), tier));
}

/// Always scale the captured title value rather than the previous tier's
/// output. A direct `lod_scale` override bypasses this path entirely.
fn scaled_lod(base: Option<f64>, scale: Option<f64>, tier: u8) -> Option<f64> {
    if scale.is_none() && tier <= 6 {
        return None;
    }
    let base = base.filter(|v| v.is_finite() && *v > 0.0)?;
    Some((base * scale.unwrap_or(1.0) * adaptive_distance_factor(tier)).clamp(0.15, 4.0))
}

/// One look at the title's world LOD scale and its correction: the value
/// found before the write, when it wrote. Nothing is touched while nothing
/// is asked for, and an equal value is not written again.
fn lod_hold(want: u32, at: usize) -> Option<u32> {
    if want == 0 || at == 0 {
        return None;
    }
    // SAFETY: the global the table names, in the image at `at` (the caller
    // stored the table's RVA plus the base, before the title ran): a f32,
    // read and written here as the u32 the title's own store makes it.
    let was = unsafe { (at as *const u32).read_volatile() };
    if was == want {
        return None;
    }
    // SAFETY: as above; the same width and alignment the title stores it
    // with.
    unsafe { (at as *mut u32).write_volatile(want) };
    Some(was)
}

/// Whether a correction may be said: sixteen lines a run, then silence.
fn lod_say(said: &AtomicU8) -> bool {
    let n = said.load(Ordering::Relaxed);
    if n >= 16 {
        return false;
    }
    said.store(n + 1, Ordering::Relaxed);
    true
}

/// Quantizes `dist_scale` (`1.0..=2.20`) into 7 discrete clutter/grass tiers
/// (`0..=6`, centers `1.00, 1.20, ..., 2.20`) with a `±0.03` deadband around
/// the midpoint (`±0.13` around `prev_tier`'s center) so frame-time jitter
/// never oscillates across a tier boundary. Values `<= 1.01` always snap to `0`.
#[inline]
pub fn adaptive_tier_with_hysteresis(dist_scale: f32, prev_tier: u8) -> u8 {
    if !dist_scale.is_finite() || dist_scale <= 1.01 {
        return 0;
    }
    let d = dist_scale.clamp(1.0, 2.20);
    let prev = prev_tier.min(6);
    let prev_center = 1.0 + 0.20 * f32::from(prev);
    if (d - prev_center).abs() <= 0.13 {
        prev
    } else {
        (((d - 1.0) * 5.0).round() as u8).min(6)
    }
}

#[inline]
fn adaptive_grass_factor(tier: u8) -> f64 {
    (1.0 - f64::from(tier.min(6)) * 0.10).clamp(0.40, 1.0)
}

#[inline]
fn adaptive_small_cull_add(tier: u8) -> f64 {
    f64::from(tier.min(6)) * 0.45
}

fn adaptive_distance_factor(tier: u8) -> f64 {
    match tier {
        7 => 0.8,
        8 => 0.6,
        _ => 1.0,
    }
}

/// Native presents only. The base governor stops sending scale changes when
/// saturated, so count actual over-budget frames, not time spent at tier 6.
/// A 3% dead band and 45 net frames of pressure avoid chasing isolated spikes.
fn adaptive_distance_frame(frame_us: u32, draws: u64) {
    if !ADAPTIVE_DISTANCE_ON.load(Ordering::Acquire) || LOD_OVERRIDE.load(Ordering::Acquire) {
        return;
    }
    let target = ADAPTIVE_TARGET_FPS.load(Ordering::Acquire);
    let tier = ADAPTIVE_WANT_TIER.load(Ordering::Acquire);
    if target == 0 || tier < 6 || tier != ADAPTIVE_APPLIED_TIER.load(Ordering::Acquire)
        || draws < 250 || !(1..500_000).contains(&frame_us)
    {
        ADAPTIVE_DISTANCE_PRESSURE.store(0, Ordering::Relaxed);
        return;
    }
    // A user-imposed cap is not GPU pressure. When the cap is the limit,
    // hitting it is sufficient for recovery: faster frames are impossible.
    let (target, recover_below) = match kn_core::pacing::configured_rate() {
        Some(kn_core::pacing::Rate::Fps(cap)) if cap <= target => (cap, 1_010_000),
        _ => (target, 970_000),
    };
    let budget_ratio = u64::from(frame_us) * u64::from(target);
    let prev = ADAPTIVE_DISTANCE_PRESSURE.load(Ordering::Relaxed);
    let pressure = if budget_ratio > 1_030_000 && tier < 8 {
        prev + 1
    } else if budget_ratio < recover_below && tier > 6 {
        prev - 1
    } else {
        prev - prev.signum()
    };
    if pressure.abs() < 45 {
        ADAPTIVE_DISTANCE_PRESSURE.store(pressure, Ordering::Relaxed);
        return;
    }
    ADAPTIVE_DISTANCE_PRESSURE.store(0, Ordering::Relaxed);
    let next = if pressure > 0 { tier + 1 } else { tier - 1 };
    // Do not overwrite a simultaneous F10 reset.
    let _ = ADAPTIVE_WANT_TIER.compare_exchange(tier, next, Ordering::AcqRel, Ordering::Acquire);
}

fn adaptive_wanted_tier() -> u8 {
    let tier = ADAPTIVE_WANT_TIER.load(Ordering::Acquire);
    if ADAPTIVE_DISTANCE_ON.load(Ordering::Acquire) && !LOD_OVERRIDE.load(Ordering::Acquire) {
        tier
    } else {
        tier.min(6)
    }
}

/// Updates clutter/grass from the base governor; leave tiers 7/8 active while
/// its hysteresis still requests maximum clutter reduction.
pub fn set_adaptive_lod_dist_scale(dist_scale: f32) {
    let prev = ADAPTIVE_WANT_TIER.load(Ordering::Relaxed).min(6);
    let next = adaptive_tier_with_hysteresis(dist_scale, prev);
    if !dist_scale.is_finite() || dist_scale <= 1.001 {
        ADAPTIVE_SNAP_OFF.store(true, Ordering::Release);
    }
    if next != prev {
        ADAPTIVE_DISTANCE_PRESSURE.store(0, Ordering::Relaxed);
        ADAPTIVE_WANT_TIER.store(next, Ordering::Release);
    }
}

/// One hold of the title's world LOD scale: what the `lod_scale` (or
/// `draw_scale`) option explicitly asked for is put back whenever the title
/// has replaced it (its LOD start-up stores 1.0 at +0x1df504d, a subsystem init
/// 0.0 at +0x5c7c855, and the per-frame consumer divides by it). Leaves the
/// title's stock `1.0` (`1000.0 m`) untouched whenever `LOD_WANT == 0`.
pub fn lod_scale_once() {
    let want = LOD_WANT.load(Ordering::Relaxed);
    if want == 0 {
        return;
    }
    let _ = lod_hold(lod_metres_bits(want), LOD_METRES_AT.load(Ordering::Relaxed));
    let Some(was) = lod_hold(want, LOD_SCALE_AT.load(Ordering::Relaxed)) else {
        return;
    };
    if lod_say(&LOD_SAID) {
        tracing::info!(
            "settings: object detail distance put back to {} (the title's LOD start-up stored {})",
            f32::from_bits(want),
            f32::from_bits(was)
        );
    }
}

/// Diagnostics: what the hooks of the manager's update and of its condition
/// saw since the last report, so a run's log says whether a change made in
/// the menu was given, held by a flag of the manager ([`asking`] gives
/// nothing while either is set), and committed by an update.
#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use kn_game::hooks::SettingsManager;

    /// The manager's offsets, read at every entry without the state's lock.
    pub(super) static TABLE: OnceLock<&'static SettingsManager> = OnceLock::new();
    /// Updates entered, and times the update's condition was asked.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    /// Of them, with the pending flag set and with the restart flag set at
    /// entry, whether or not a change of ours waited.
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static RESTART: AtomicU64 = AtomicU64::new(0);
    /// Of them, with a change of ours waiting, and of those held by a flag.
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static HELD: AtomicU64 = AtomicU64::new(0);
    /// Sets of ours given, and of those the title took as no change.
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static UNCHANGED: AtomicU64 = AtomicU64::new(0);

    /// At the update's entry.
    ///
    /// # Safety
    /// As [`super::updating`].
    pub(super) unsafe fn entered(manager: usize) {
        CALLS.fetch_add(1, Relaxed);
        let Some(m) = TABLE.get() else { return };
        // SAFETY: the manager's flag bytes (the caller; offsets of the table).
        let (pending, restart) = unsafe {
            (
                ((manager + m.pending_flag_at) as *const u8).read() != 0,
                ((manager + m.restart_flag_at) as *const u8).read() != 0,
            )
        };
        PENDING.fetch_add(u64::from(pending), Relaxed);
        RESTART.fetch_add(u64::from(restart), Relaxed);
    }

    pub(super) fn asked() {
        ASKED.fetch_add(1, Relaxed);
    }

    pub(super) fn waiting() {
        WAITING.fetch_add(1, Relaxed);
    }

    pub(super) fn held() {
        HELD.fetch_add(1, Relaxed);
    }

    pub(super) fn given(changed: bool) {
        GIVEN.fetch_add(1, Relaxed);
        UNCHANGED.fetch_add(u64::from(!changed), Relaxed);
    }

    /// The report's line: when the update ran or a change of ours waits.
    pub(super) fn report() {
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (calls, asked) = (take(&CALLS), take(&ASKED));
        let (pending, restart) = (take(&PENDING), take(&RESTART));
        let (waiting, held) = (take(&WAITING), take(&HELD));
        let (given, unchanged) = (take(&GIVEN), take(&UNCHANGED));
        let queued = super::QUEUED.load(Relaxed);
        if calls == 0 && given == 0 && !queued {
            return;
        }
        tracing::debug!(
            "settings manager's update since the last report: {calls} calls, at entry the pending flag set in \
             {pending} and the restart flag in {restart}; its condition asked {asked} times, {waiting} with a \
             change of ours waiting, {held} of them held by a flag; {given} sets given ({unchanged} taken as no \
             change); a change of ours waiting now: {}",
            if queued { "yes" } else { "no" }
        );
    }
}

/// Reads a field of a settings block.
///
/// # Safety
/// `block` must be a settings block of [`BLOCK_SIZE`] bytes.
unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

/// Writes a field of a settings block.
///
/// # Safety
/// As [`read`], and the block writable.
unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

/// The value an option has in a settings block; `None` for one of the
/// layer's own options.
///
/// # Safety
/// As [`read`].
unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize { width_at, height_at } => Some(size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::Reflex
            | Target::AntiLag2
            | Target::Upscaler
            | Target::FsrVersion
            | Target::Sharpening
            | Target::Exposure
            | Target::Borderless
            | Target::RayTracing
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::StreamBudget
            | Target::AdaptiveLod
            | Target::AdaptiveLodDistance
            | Target::WaveMode
            | Target::FirstPerson
            | Target::Fov(_)
            | Target::Vignette
            | Target::DepthOfField
            | Target::DarnerMouse
            | Target::RumbleStrength
            | Target::Language
            | Target::DrawScale
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::VrMode
            | Target::VrHands
            | Target::VrHeadLook
            | Target::VrHud => None,
        }
    }
}

/// Puts an option's value into a settings block; nothing for one of the
/// layer's own options.
///
/// # Safety
/// As [`write`].
unsafe fn put(block: *mut u8, target: Target, v: f64) {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize { width_at, height_at } => {
                let (w, h) = size_of(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
                // When rendering below 4K (e.g. 2560x1440 or 1920x1080 on Series X), enable
                // the title's legacy 4K UI layout flag (+0x638) and size (+0x63C/+0x640) so
                // HUD/menus scale properly and match the patched UI memory pool (Issues #7, #14).
                if (w, h) != (3840, 2160) {
                    write(block, 0x638, Kind::Bool, 1.0);
                    write(block, 0x63C, Kind::U32, 3840.0);
                    write(block, 0x640, Kind::U32, 2160.0);
                }
            }
            Target::UpscalerScale
            | Target::Reflex
            | Target::AntiLag2
            | Target::Upscaler
            | Target::FsrVersion
            | Target::Sharpening
            | Target::Exposure
            | Target::Borderless
            | Target::RayTracing
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::StreamBudget
            | Target::AdaptiveLod
            | Target::AdaptiveLodDistance
            | Target::WaveMode
            | Target::FirstPerson
            | Target::Fov(_)
            | Target::Vignette
            | Target::DepthOfField
            | Target::DarnerMouse
            | Target::RumbleStrength
            | Target::Language
            | Target::DrawScale
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::VrMode
            | Target::VrHands
            | Target::VrHeadLook
            | Target::VrHud => {}
        }
    }
}

fn is_draw_scale_controlled(key: &str) -> bool {
    matches!(key, "lod_scale" | "grass_lod" | "small_cull_threshold")
}

fn is_adaptive_lod_controlled(key: &str) -> bool {
    matches!(key, "grass_lod" | "small_cull_threshold")
}

fn draw_scale_value(opts: &[Opt]) -> Option<f64> {
    opts.iter()
        .find(|o| o.def.target == Target::DrawScale)
        .and_then(Opt::written)
}

/// Scales un-overridden draw-distance fields (`lod_scale`, `grass_lod`,
/// and inverse `small_cull_threshold` for `< 1.0`) from their captured base `o.title`,
/// or restores `o.title` when `scale` is `None`.
///
/// # Safety
/// `block` must be a writable settings block of [`BLOCK_SIZE`] bytes.
#[cfg(test)]
unsafe fn apply_draw_scale(block: *mut u8, opts: &[Opt], scale: Option<f64>) {
    // SAFETY: delegated to caller.
    unsafe { apply_draw_scale_with_adaptive(block, opts, scale, 0) };
}

/// Tiers 1..=6 affect only small props and grass, preserving tree cross-fade.
/// Opt-in tiers 7/8 also scale object distance, without compounding reductions
/// or changing the user's saved settings.
///
/// # Safety
/// `block` must be a writable settings block of [`BLOCK_SIZE`] bytes.
unsafe fn apply_draw_scale_with_adaptive(
    block: *mut u8,
    opts: &[Opt],
    scale: Option<f64>,
    adaptive_tier: u8,
) {
    for o in opts {
        if !is_draw_scale_controlled(o.def.key) || o.written().is_some() {
            continue;
        }
        let Some(base) = o.title else {
            continue;
        };
        let val = match o.def.key {
            "lod_scale" => {
                let scaled = scaled_lod(Some(base), scale, adaptive_tier);
                lod_want(scaled);
                scaled.unwrap_or(base)
            }
            "grass_lod" => {
                let factor = scale.unwrap_or(1.0) * adaptive_grass_factor(adaptive_tier);
                if (scale.is_some() || adaptive_tier > 0) && base > 0.0 {
                    (base * factor).clamp(0.10, 4.0)
                } else {
                    base
                }
            }
            "small_cull_threshold" => {
                let from_draw = match scale {
                    Some(s) if s < 1.0 => {
                        if base > 0.0 {
                            (base / s).min(4.0)
                        } else {
                            ((1.0 - s) * 2.5).clamp(0.0, 4.0)
                        }
                    }
                    _ => base,
                };
                if adaptive_tier > 0 {
                    (from_draw + adaptive_small_cull_add(adaptive_tier)).min(4.0)
                } else {
                    from_draw
                }
            }
            _ => base,
        };
        // SAFETY: `o.def.target` is a valid `Target::Field` within `BLOCK_SIZE` bytes of `block`.
        unsafe { put(block, o.def.target, val) };
    }
}

/// At the entry of `frame_settings_mgr_apply(manager, block, flag)`: our
/// values into `block`, which the title is about to make current; the
/// title's own values read from it first where ours are not in it.
///
/// # Safety
/// `block` must be the title's settings block, [`BLOCK_SIZE`] bytes,
/// writable, and not read by another thread meanwhile.
pub unsafe fn applying(block: *mut u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    APPLIED.store(true, Ordering::Release);
    let draw_scale = draw_scale_value(&s.opts);
    let previous_tier = ADAPTIVE_APPLIED_TIER.load(Ordering::Acquire);
    let adaptive_tier = adaptive_wanted_tier();
    let affected_tier = previous_tier.max(adaptive_tier);
    let mut ours = Vec::new();
    for o in &mut s.opts {
        if o.def.key == LOD_KEY {
            LOD_OVERRIDE.store(o.written().is_some(), Ordering::Release);
            lod_want(o.written());
        }
        if o.def.key == "frame_rate" {
            sync_frame_rate_pacing(o.written(), false);
        }
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        match o.written() {
            None => {
                let preserve_title = (draw_scale.is_some() && is_draw_scale_controlled(o.def.key))
                    || (affected_tier > 0 && is_adaptive_lod_controlled(o.def.key))
                    || (affected_tier > 6 && o.def.key == LOD_KEY);
                if first || o.title.is_none() || !preserve_title {
                    o.title = Some(was);
                }
            }
            Some(v) => {
                if first {
                    o.title = Some(was);
                }
                // SAFETY: as above, and writable (the caller).
                unsafe { put(block, o.def.target, v) };
                if first {
                    ours.push(format!(
                        "{} {} (the title's {})",
                        o.def.key,
                        o.number(v),
                        o.number(was)
                    ));
                }
                if o.def.env == Some("KN_FRAME_RATE") && o.env.is_some() && was != v {
                    println!(
                        "frame rate     the title's settings held a cap of {was} frames a second: made {v} (KN_FRAME_RATE)"
                    );
                }
            }
        }
    }
    ADAPTIVE_APPLIED_TIER.store(adaptive_tier, Ordering::Release);
    if draw_scale.is_some() || affected_tier > 0 {
        // SAFETY: `block` is writable (`BLOCK_SIZE` bytes) per caller contract.
        unsafe { apply_draw_scale_with_adaptive(block, &s.opts, draw_scale, adaptive_tier) };
        if first && let Some(scale) = draw_scale {
            ours.push(format!("draw_scale {}%", (scale * 100.0).round() as u32));
        }
    }
    if first {
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
}

/// At the entry of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted.
///
/// # Safety
/// `manager` must be the title's settings manager.
#[cfg(feature = "diagnostics")]
pub unsafe fn updating(manager: usize) {
    // SAFETY: the caller's.
    unsafe { count::entered(manager) };
}

/// At the entry of `frame_settings_mgr_needs_update(manager)`: a change
/// waiting to take effect in this run goes to the manager's set in a copy
/// of its current block, unless the manager holds a pending or a
/// restart-pending block of its own (then at a later frame).
///
/// The place is the title's: the manager's update is a node of a job
/// graph the title begins every frame, and this function is the node's
/// condition. With the settings file idle and nothing pending it answers
/// no and the update is not entered, which is every frame of the world;
/// the update itself is no place to hand a change over. The condition is
/// asked every frame, after the frame before's run of the graph was waited
/// for and before this one's update can be queued, so the set races with
/// no update, and its answer then has the pending flag the set raised:
/// the update commits the change in the same frame. A change of the
/// restart list needs no update (`kn_game::settings::When::Reset`).
///
/// The frame's ask is also where the world LOD scale is held
/// ([`lod_scale_once`]): before any return, so a frame that hands nothing
/// over still corrects the scale the title's LOD start-up or its
/// subsystem init has replaced.
///
/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
pub unsafe fn asking(manager: usize) {
    lod_scale_once();
    #[cfg(feature = "diagnostics")]
    count::asked();
    let queued = QUEUED.load(Ordering::Acquire);
    let adaptive_due = if APPLIED.load(Ordering::Acquire) {
        let want = adaptive_wanted_tier();
        let applied = ADAPTIVE_APPLIED_TIER.load(Ordering::Acquire);
        if want == applied {
            ADAPTIVE_COOLDOWN_ASKS.store(0, Ordering::Relaxed);
            false
        } else if (want == 0 && ADAPTIVE_SNAP_OFF.load(Ordering::Acquire))
            || (applied > 6 && !ADAPTIVE_DISTANCE_ON.load(Ordering::Acquire))
        {
            ADAPTIVE_COOLDOWN_ASKS.store(0, Ordering::Relaxed);
            true
        } else {
            let rem = ADAPTIVE_COOLDOWN_ASKS.load(Ordering::Relaxed);
            if rem > 0 {
                ADAPTIVE_COOLDOWN_ASKS.store(rem - 1, Ordering::Relaxed);
                false
            } else {
                true
            }
        }
    } else {
        false
    };
    if !queued && !adaptive_due {
        return;
    }
    #[cfg(feature = "diagnostics")]
    count::waiting();
    let reset_at = RESET_REQUEST_AT.load(Ordering::Acquire);
    // SAFETY: `g_frame_reset_request` in the mapped title image when installed.
    let reset_pending = reset_at != 0
        && unsafe { (*(reset_at as *const AtomicU8)).load(Ordering::Acquire) != 0 };
    if should_hold_settings_commit(
        MENU_OPEN.load(Ordering::Acquire),
        reset_pending,
        &PRESET_SETTLE_ASKS,
    ) {
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    // Aligned as the title's own blocks; a copy the title only reads.
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes; written only
    // on this thread (by the apply).
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    let mut given = Vec::new();
    let mut recalc_draw_scale = false;
    for o in &mut s.opts {
        let Some(pick) = o.queued.take() else {
            continue;
        };
        o.running = pick;
        if o.def.key == "frame_rate" {
            sync_frame_rate_pacing(o.written(), true);
        }
        if o.def.target == Target::DrawScale {
            recalc_draw_scale = true;
            given.push(format!(
                "draw_scale={}",
                pick.map_or("default", |i| o.def.choices[i].text)
            ));
        } else if o.def.target.in_block()
            && let Some(v) = pick.map(|i| o.def.choices[i].value).or(o.title)
        {
            // SAFETY: our copy, BLOCK_SIZE bytes.
            unsafe { put(block, o.def.target, v) };
            given.push(format!("{}={}", o.def.key, o.number(v)));
            if o.def.key == LOD_KEY {
                lod_want(pick.map(|_| v).filter(|v| v.is_finite() && *v > 0.0));
            }
            if is_draw_scale_controlled(o.def.key) && pick.is_none() {
                recalc_draw_scale = true;
            }
        }
    }
    let want_tier = adaptive_wanted_tier();
    let prev_tier = ADAPTIVE_APPLIED_TIER.load(Ordering::Acquire);
    let adaptive_changed = if adaptive_due && want_tier != prev_tier {
        recalc_draw_scale = true;
        Some((prev_tier, want_tier))
    } else {
        None
    };
    if recalc_draw_scale {
        let scale = draw_scale_value(&s.opts);
        // SAFETY: our copy, BLOCK_SIZE bytes.
        unsafe { apply_draw_scale_with_adaptive(block, &s.opts, scale, want_tier) };
    }
    QUEUED.store(false, Ordering::Release);
    if adaptive_changed.is_some() {
        ADAPTIVE_APPLIED_TIER.store(want_tier, Ordering::Release);
        ADAPTIVE_SNAP_OFF.store(false, Ordering::Release);
        ADAPTIVE_COOLDOWN_ASKS.store(45, Ordering::Relaxed);
    }
    drop(guard);
    if given.is_empty() && adaptive_changed.is_none() {
        return;
    }
    // SAFETY: the manager's vtable and its set slot (the table); the set
    // reads the copy (frame_settings_copy into its pending block) and does
    // not keep it.
    let changed = unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize)
    };
    #[cfg(feature = "diagnostics")]
    count::given(changed & 1 != 0);
    if !given.is_empty() {
        println!(
            "settings       given at once to the title's settings manager ({}): {}{}",
            thread(),
            given.join(", "),
            if changed & 1 != 0 {
                ""
            } else {
                "; it took no change"
            }
        );
    }
    if let Some((from, to)) = adaptive_changed {
        if from > 6 || to > 6 {
            tracing::info!(
                from_tier = from,
                to_tier = to,
                lod_scale = f32::from_bits(LOD_WANT.load(Ordering::Relaxed)),
                changed = (changed & 1 != 0),
                "adaptive_lod_distance: updated tier (lod_scale 0 = title default)"
            );
        }
        tracing::debug!(
            from_tier = from,
            to_tier = to,
            changed = (changed & 1 != 0),
            "adaptive_lod: updated small_cull_threshold & grass_lod tier"
        );
    }
    drop(copy);
}

/// The calling thread, for the log.
fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt_with_title(key: &str, title: f64) -> Opt {
        let def = SETTINGS.iter().find(|s| s.key == key).expect("setting exists");
        Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: Some(title),
            env: None,
        }
    }

    #[test]
    fn taa_default_preserves_titles_own_value_while_explicit_overrides_write() {
        let _serial = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let taa_def = SETTINGS.iter().find(|s| s.key == "taa").expect("taa setting");
        let dir = std::env::temp_dir().join(format!(
            "kn-settings-taa-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.ini");

        let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = copy.as_mut_ptr().cast::<u8>();
        // Series X default in the title's block is taa = 2 (enables FidelityFX jitter path).
        unsafe { put(block, taa_def.target, 2.0) };

        *state() = Some(State {
            path: path.clone(),
            file: file::File::parse(""),
            opts: vec![Opt {
                def: taa_def,
                wanted: None,
                running: None,
                queued: None,
                title: None,
                env: None,
            }],
            menu: menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        });

        // Default (`None`) leaves the title's `2.0` untouched and records `o.title = Some(2.0)`.
        unsafe { applying(block) };
        assert_eq!(unsafe { get(block, taa_def.target) }, Some(2.0));
        {
            let guard = state();
            let o = &guard.as_ref().unwrap().opts[0];
            assert_eq!(o.written(), None);
            assert_eq!(o.title, Some(2.0));
            assert_eq!(o.text(None), "title (2)");
        }

        // Explicit user overrides (`0`, `1`, `2`) still write `0.0`, `1.0`, `2.0`.
        for (choice_idx, expected) in [(0usize, 0.0f64), (1, 1.0), (2, 2.0)] {
            {
                let mut guard = state();
                let o = &mut guard.as_mut().unwrap().opts[0];
                o.wanted = Some(choice_idx);
                o.running = Some(choice_idx);
                assert_eq!(o.written(), Some(expected));
            }
            unsafe {
                put(block, taa_def.target, 2.0);
                applying(block);
                assert_eq!(get(block, taa_def.target), Some(expected));
            }
        }

        let _ = state().take();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quality_title_values_name_custom_and_special_without_offering_them() {
        let vol_custom = opt_with_title("volumetrics_quality", 4.0);
        let vol_special = opt_with_title("volumetrics_quality", 5.0);
        let ssro = opt_with_title("ssro_sample_count", 4.0);

        assert_eq!(vol_custom.number(4.0), "custom");
        assert_eq!(vol_custom.text(None), "title (custom)");
        assert_eq!(vol_special.number(5.0), "special");
        assert_eq!(vol_special.text(None), "title (special)");
        assert_eq!(ssro.number(4.0), "4");
        assert_eq!(ssro.text(None), "title (4)");

        // Custom (4), Special (5), and legacy "max" stay unoffered as selectable choices.
        assert_eq!(parse(vol_custom.def, "custom"), None);
        assert_eq!(parse(vol_custom.def, "4"), None);
        assert_eq!(parse(vol_custom.def, "max"), None);
        assert_eq!(parse(vol_custom.def, "special"), None);
        assert_eq!(parse(vol_custom.def, "5"), None);
    }

    #[test]
    fn display_text_localizes_title_defaults() {
        struct RestoreLang(&'static str);
        impl Drop for RestoreLang {
            fn drop(&mut self) {
                kn_core::i18n::set_language(Some(self.0));
            }
        }
        let _guard = RestoreLang(kn_core::i18n::language());

        let vol_custom = opt_with_title("volumetrics_quality", 4.0);
        let vol_special = opt_with_title("volumetrics_quality", 5.0);
        let shadow_med = opt_with_title("directional_shadow_quality", 1.0);
        let blur_on = opt_with_title("motion_blur", 1.0);
        let ssro_four = opt_with_title("ssro_sample_count", 4.0);

        kn_core::i18n::set_language(Some("en"));
        assert_eq!(vol_custom.display_text(None), "title (custom)");
        assert_eq!(vol_special.display_text(None), "title (special)");
        assert_eq!(shadow_med.display_text(None), "title (medium)");
        assert_eq!(blur_on.display_text(None), "title (on)");
        assert_eq!(ssro_four.display_text(None), "title (4)");

        kn_core::i18n::set_language(Some("zh-CN"));
        assert_eq!(vol_custom.display_text(None), "游戏原值 (自定义)");
        assert_eq!(vol_special.display_text(None), "游戏原值 (特殊)");
        assert_eq!(shadow_med.display_text(None), "游戏原值 (中)");
        assert_eq!(blur_on.display_text(None), "游戏原值 (开)");
        assert_eq!(ssro_four.display_text(None), "游戏原值 (4)");
    }

    #[test]
    fn legacy_v0_17_max_quality_entries_auto_heal_to_default_on_load() {
        let mut file = file::File::parse(
            "[untested]\nvolumetrics_quality = max\nwater_quality = MAX\nlighting_quality = high\n",
        );
        let mut opts: Vec<Opt> = SETTINGS
            .iter()
            .map(|def| Opt {
                def,
                wanted: None,
                running: None,
                queued: None,
                title: None,
                env: None,
            })
            .collect();
        let dummy_path = Path::new("settings.ini");
        assert!(load_entries_into_opts(dummy_path, &mut file, &mut opts));

        let opt_wanted = |key: &str| opts.iter().find(|o| o.def.key == key).unwrap().wanted;
        assert_eq!(opt_wanted("volumetrics_quality"), None);
        assert_eq!(opt_wanted("water_quality"), None);
        assert_eq!(opt_wanted("lighting_quality"), Some(2));

        let healed = file::File::parse(&file.text());
        let entries: Vec<(&str, &str)> = healed.entries().map(|e| (e.key, e.value)).collect();
        assert_eq!(
            entries,
            [
                ("volumetrics_quality", "default"),
                ("water_quality", "default"),
                ("lighting_quality", "high"),
            ]
        );
        assert!(!load_entries_into_opts(dummy_path, &mut file, &mut opts));
    }

    #[test]
    fn preset_settle_debounce_coalesces_while_menu_open_reset_pending_or_settling() {
        let settle = AtomicU8::new(0);
        assert!(!should_hold_settings_commit(false, false, &settle));
        assert!(!should_hold_settings_commit(true, false, &settle));
        assert!(should_hold_settings_commit(false, true, &settle));

        settle.store(PRESET_SETTLE_WINDOW, Ordering::Release);
        // While F10 remains open, even 50 consecutive asks hold without dropping to 0.
        for _ in 0..50 {
            assert!(should_hold_settings_commit(true, false, &settle));
        }
        assert_eq!(settle.load(Ordering::Acquire), 1);

        // Re-arming to 30 and closing F10 counts down all 30 asks before committing once.
        settle.store(PRESET_SETTLE_WINDOW, Ordering::Release);
        for expected_rem in (0..PRESET_SETTLE_WINDOW).rev() {
            assert!(should_hold_settings_commit(false, false, &settle));
            assert_eq!(settle.load(Ordering::Acquire), expected_rem);
        }
        assert!(!should_hold_settings_commit(false, false, &settle));
    }

    #[test]
    fn antilag2_takes_its_two_values_by_text_or_number() {
        let s = SETTINGS.iter().find(|s| s.key == "antilag2").expect("the anti-lag option");
        assert_eq!(parse(s, "off"), Some(Some(0)));
        assert_eq!(parse(s, "on"), Some(Some(1)));
        assert_eq!(parse(s, "0"), Some(Some(0)));
        assert_eq!(parse(s, "1"), Some(Some(1)));
        assert_eq!(parse(s, "boost"), None);
    }

    #[test]
    fn ray_tracing_live_switch_parses_off_on_and_default() {
        let s = SETTINGS.iter().find(|s| s.key == "ray_tracing").expect("the ray_tracing option");
        assert_eq!(s.when, When::Now);
        assert_eq!(s.env, Some("KN_RT"));
        assert_eq!(parse(s, "default"), Some(None));
        assert_eq!(parse(s, "off"), Some(Some(0)));
        assert_eq!(parse(s, "on"), Some(Some(1)));
        assert_eq!(parse(s, "0"), Some(Some(0)));
        assert_eq!(parse(s, "1"), Some(Some(1)));
    }

    /// The hold writes only when the title's value differs from what was
    /// asked for: a correction says its line once, an equal value and a run
    /// with nothing asked for are silent, and the log stops at sixteen.
    #[test]
    fn the_lod_hold_corrects_only_a_differing_value_and_says_it_sixteen_times() {
        let mut cell = 1.0f32.to_bits();
        let at = std::ptr::addr_of_mut!(cell) as usize;
        let read = || unsafe { (at as *const u32).read_volatile() };
        // The title's LOD start-up stored 1.0: the asked 2.0 goes back, once.
        assert_eq!(lod_hold(2.0f32.to_bits(), at), Some(1.0f32.to_bits()));
        assert_eq!(f32::from_bits(read()), 2.0);
        // Already the asked value: nothing written, nothing said.
        assert_eq!(lod_hold(2.0f32.to_bits(), at), None);
        // Nothing asked for: the title's own value stays as it is.
        assert_eq!(lod_hold(0, at), None);
        assert_eq!(f32::from_bits(read()), 2.0);
        // No global installed yet: nothing.
        assert_eq!(lod_hold(2.0f32.to_bits(), 0), None);
        let said = std::sync::atomic::AtomicU8::new(0);
        for i in 0..16 {
            assert!(lod_say(&said), "line {i}");
        }
        assert_eq!(said.load(Ordering::Relaxed), 16);
        assert!(!lod_say(&said), "sixteen lines a run");
        assert_eq!(said.load(Ordering::Relaxed), 16);
    }

    #[test]
    fn frame_rate_and_fsr_version_parse_choices_and_aliases() {
        let fr = SETTINGS.iter().find(|s| s.key == "frame_rate").expect("frame_rate setting");
        assert_eq!(parse(fr, "default"), Some(None));
        assert_eq!(parse(fr, "30"), Some(Some(0)));
        assert_eq!(parse(fr, "60"), Some(Some(2)));
        assert_eq!(parse(fr, "uncap"), Some(Some(3)));
        assert_eq!(parse(fr, "0"), Some(Some(3)));

        let fsr = SETTINGS.iter().find(|s| s.key == "fsr_version").expect("fsr_version setting");
        assert_eq!(fsr.when, When::Reset);
        assert_eq!(fsr.env, Some("KN_FSR_VERSION"));
        assert_eq!(parse(fsr, "default"), Some(None));
        assert_eq!(parse(fsr, "auto"), Some(None));
        assert_eq!(parse(fsr, "4"), Some(Some(0)));
        assert_eq!(parse(fsr, "4.1.2"), Some(Some(0)));
        assert_eq!(parse(fsr, "fsr4"), Some(Some(0)));
        assert_eq!(parse(fsr, "3.1"), Some(Some(1)));
        assert_eq!(parse(fsr, "3.1.6"), Some(Some(1)));
        assert_eq!(parse(fsr, "fsr3"), Some(Some(1)));
        assert_eq!(parse(fsr, "2.2"), None);
    }

    #[test]
    fn fov_vignette_and_setting_choice_helpers_round_trip() {
        let _serial = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for key in [
            "fov_third_on_foot",
            "fov_third_vehicle",
            "fov_first_on_foot",
            "fov_first_vehicle",
        ] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(parse(s, "default"), Some(None));
            assert_eq!(parse(s, "80"), Some(Some(0)));
            assert_eq!(parse(s, "120"), Some(Some(8)));
        }
        let vig = SETTINGS.iter().find(|s| s.key == "vignette").expect("vignette");
        assert_eq!(parse(vig, "default"), Some(None));
        assert_eq!(parse(vig, "off"), Some(Some(0)));
        assert_eq!(parse(vig, "on"), Some(Some(1)));

        let dir = std::env::temp_dir().join(format!(
            "kn-settings-choice-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.ini");
        let _ = std::fs::remove_file(&path);

        assert_eq!(setting_choice_count("vignette"), Some(vig.choices.len() + 1));
        assert_eq!(setting_choice_count("no_such_setting"), None);

        *state() = Some(State {
            path: path.clone(),
            file: file::File::parse(""),
            opts: vec![Opt {
                def: vig,
                wanted: None,
                running: None,
                queued: None,
                title: None,
                env: None,
            }],
            menu: menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        });
        assert_eq!(get_setting_choice("vignette"), Some(0));
        assert!(set_setting_choice("vignette", 1));
        assert_eq!(get_setting_choice("vignette"), Some(1));
        assert!(!set_setting_choice("vignette", vig.choices.len() + 1));
        assert!(set_setting_choice("vignette", 0));
        assert_eq!(get_setting_choice("vignette"), Some(0));

        let _ = state().take();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_scale_env_accepts_percent_and_float_and_rejects_out_of_range() {
        assert_eq!(parse_scale_env("50%", 0.20, 1.50), Some(0.5));
        assert_eq!(parse_scale_env(" 125 % ", 0.20, 1.50), Some(1.25));
        assert_eq!(parse_scale_env("0.75", 0.20, 1.50), Some(0.75));
        assert_eq!(parse_scale_env("0%", 0.20, 1.50), None);
        assert_eq!(parse_scale_env("0%", 0.0, 1.50), Some(0.0));
        assert_eq!(parse_scale_env("1.5", 0.0, 1.50), Some(1.5));
        assert_eq!(parse_scale_env("200%", 0.0, 1.50), None);
        assert_eq!(parse_scale_env("2", 0.20, 1.50), None);
        assert_eq!(parse_scale_env("-0.5", 0.0, 1.50), None);
        assert_eq!(parse_scale_env("NaN", 0.0, 1.50), None);
        assert_eq!(parse_scale_env("abc", 0.0, 1.50), None);
    }

    #[test]
    fn draw_scale_scales_restores_and_respects_lod_scale_overrides() {
        let _serial = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let find = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect(key);
        let draw_def = find("draw_scale");
        let lod_def = find("lod_scale");
        let grass_def = find("grass_lod");
        let cull_def = find("small_cull_threshold");

        let half_pick = draw_def.choices.iter().position(|c| c.text == "50%");
        let boost_pick = draw_def.choices.iter().position(|c| c.text == "125%");
        assert!(half_pick.is_some() && boost_pick.is_some());

        let mut opts = vec![
            Opt { def: draw_def, wanted: half_pick, running: half_pick, queued: None, title: None, env: None },
            Opt { def: lod_def, wanted: None, running: None, queued: None, title: Some(1.0), env: None },
            Opt { def: grass_def, wanted: None, running: None, queued: None, title: Some(1.0), env: None },
            Opt { def: cull_def, wanted: None, running: None, queued: None, title: Some(0.0), env: None },
        ];

        let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = copy.as_mut_ptr().cast::<u8>();

        // 50% draw scale with base cull=0.0 raises small_cull_threshold, halves lod/grass, and sets LOD_WANT.
        unsafe {
            apply_draw_scale(block, &opts, Some(0.5));
            assert!((get(block, lod_def.target).unwrap() - 0.5).abs() < 1e-6);
            assert!((get(block, grass_def.target).unwrap() - 0.5).abs() < 1e-6);
            assert!((get(block, cull_def.target).unwrap() - 1.25).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 0.5f32.to_bits());
            // Re-applying is idempotent and leaves o.title untouched.
            apply_draw_scale(block, &opts, Some(0.5));
            assert_eq!(opts[1].title, Some(1.0));
            assert!((get(block, lod_def.target).unwrap() - 0.5).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 0.5f32.to_bits());
        }

        // Non-positive base leaves lod_scale unscaled and clears LOD_WANT.
        opts[1].title = Some(0.0);
        unsafe {
            apply_draw_scale(block, &opts, Some(0.5));
            assert!((get(block, lod_def.target).unwrap() - 0.0).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 0);
        }
        opts[1].title = Some(1.0);

        // Base cull > 0 scales inversely for < 1.0, and stays at base for >= 1.0.
        opts[3].title = Some(1.0);
        unsafe {
            apply_draw_scale(block, &opts, Some(0.5));
            assert!((get(block, cull_def.target).unwrap() - 2.0).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 0.5f32.to_bits());
            apply_draw_scale(block, &opts, Some(1.25));
            assert!((get(block, lod_def.target).unwrap() - 1.25).abs() < 1e-6);
            assert!((get(block, cull_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 1.25f32.to_bits());
        }

        // Explicit lod_scale override wins over draw_scale and keeps explicit LOD_WANT.
        let lod_2x = lod_def.choices.iter().position(|c| (c.value - 2.0).abs() < 1e-6);
        opts[1].wanted = lod_2x;
        opts[1].running = lod_2x;
        super::lod_want(Some(2.0));
        unsafe {
            put(block, lod_def.target, 2.0);
            apply_draw_scale(block, &opts, Some(0.5));
            assert!((get(block, lod_def.target).unwrap() - 2.0).abs() < 1e-6);
            assert!((get(block, grass_def.target).unwrap() - 0.5).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 2.0f32.to_bits());
        }

        // Restoring draw_scale to None restores un-overridden fields back to base o.title and clears LOD_WANT.
        opts[1].wanted = None;
        opts[1].running = None;
        unsafe {
            apply_draw_scale(block, &opts, None);
            assert!((get(block, lod_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert!((get(block, grass_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert!((get(block, cull_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert_eq!(super::LOD_WANT.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn depth_of_field_and_population_live_targets_update_runtime_switches() {
        let prev_dof = kn_gpu::dof::is_off();
        super::ours(Target::DepthOfField, Some(0.0));
        assert!(kn_gpu::dof::is_off());
        super::ours(Target::DepthOfField, Some(1.0));
        assert!(!kn_gpu::dof::is_off());
        super::ours(Target::DepthOfField, None);
        assert!(!kn_gpu::dof::is_off());
        kn_gpu::dof::set_off(prev_dof);

        super::ours(Target::CrowdDensity, Some(0.4));
        assert!((crate::population::crowd() - 0.4).abs() < 1e-6);
        super::ours(Target::CrowdDensity, None);
        assert_eq!(crate::population::crowd(), 1.0);

        super::ours(Target::TrafficDensity, Some(0.75));
        assert!((crate::population::traffic() - 0.75).abs() < 1e-6);
        super::ours(Target::TrafficDensity, None);
        assert_eq!(crate::population::traffic(), 1.0);
    }

    #[test]
    fn vr_settings_parse_and_localize_choices() {
        let mode = SETTINGS.iter().find(|s| s.key == "vr_mode").expect("vr_mode");
        assert_eq!(parse(mode, "default"), Some(None));
        assert_eq!(parse(mode, "immersive"), Some(Some(0)));
        assert_eq!(parse(mode, "screen"), Some(Some(1)));
        assert_eq!(parse(mode, "1"), Some(Some(0)));
        assert_eq!(parse(mode, "0"), Some(Some(1)));

        let hud = SETTINGS.iter().find(|s| s.key == "vr_hud").expect("vr_hud");
        assert_eq!(parse(hud, "default"), Some(None));
        assert_eq!(parse(hud, "panel"), Some(Some(0)));
        assert_eq!(parse(hud, "world"), Some(Some(1)));
        assert_eq!(parse(hud, "1"), Some(Some(0)));
        assert_eq!(parse(hud, "0"), Some(Some(1)));

        for key in ["vr_hands", "vr_head_look"] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(parse(s, "default"), Some(None));
            assert_eq!(parse(s, "off"), Some(Some(0)));
            assert_eq!(parse(s, "on"), Some(Some(1)));
        }

        let prev_lang = kn_core::i18n::language();
        kn_core::i18n::set_language(Some("zh-CN"));
        assert_eq!(display_choice(Target::VrMode, "immersive"), "沉浸 6DoF");
        assert_eq!(display_choice(Target::VrMode, "screen"), "3D 巨幕");
        assert_eq!(display_choice(Target::VrHud, "panel"), "悬浮面板");
        assert_eq!(display_choice(Target::VrHud, "world"), "贴合画面");

        kn_core::i18n::set_language(Some("en"));
        assert_eq!(display_choice(Target::VrMode, "immersive"), "Immersive 6DoF");
        assert_eq!(display_choice(Target::VrMode, "screen"), "3D Cinema Screen");
        assert_eq!(display_choice(Target::VrHud, "panel"), "Floating Panel");
        assert_eq!(display_choice(Target::VrHud, "world"), "In-World");
        kn_core::i18n::set_language(Some(prev_lang));
    }

    #[test]
    fn adaptive_lod_distance_requires_opt_in_and_sustained_pressure_after_tier_six() {
        let _serial = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut distance = opt_with_title("adaptive_lod_distance", 0.0);
        distance.title = None;
        let dir = std::env::temp_dir().join(format!("kn-distance-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = State {
            path: dir.join("settings.ini"),
            file: file::File::parse("[picture]\nadaptive_lod = 33 fps\n"),
            opts: vec![distance, opt_with_title(LOD_KEY, 1.0)],
            menu: menu::Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        let frames = |n, us, draws| {
            for _ in 0..n {
                adaptive_distance_frame(us, draws);
            }
            adaptive_wanted_tier()
        };
        let saved_rate = kn_core::pacing::configured_rate();
        kn_core::pacing::set_configured_rate(Some(kn_core::pacing::Rate::Uncut));
        LOD_OVERRIDE.store(false, Ordering::Release);
        ours(Target::AdaptiveLod, Some(33.0));
        ours(Target::AdaptiveLodDistance, None);
        set_adaptive_lod_dist_scale(2.2);
        ADAPTIVE_APPLIED_TIER.store(6, Ordering::Release);
        assert_eq!(frames(100, 35_000, 9000), 6); // Off by default.
        menu::change(&mut s, 0, Some(1));
        let saved = std::fs::read_to_string(&s.path).unwrap();
        assert!(saved.contains("adaptive_lod_distance = on"));
        assert!(saved.contains("adaptive_lod = 33 fps"));
        assert_eq!(parse(s.opts[0].def, "on"), Some(Some(1)));

        ADAPTIVE_APPLIED_TIER.store(5, Ordering::Release);
        assert_eq!(frames(100, 35_000, 9000), 6); // Tier 6 not yet committed.
        ADAPTIVE_APPLIED_TIER.store(6, Ordering::Release);
        assert_eq!(frames(100, 35_000, 100), 6); // Menus and loading.
        assert_eq!(frames(100, 500_000, 9000), 6);
        assert_eq!(frames(100, 30_303, 9000), 6); // At target.
        kn_core::pacing::set_configured_rate(Some(kn_core::pacing::Rate::Fps(30)));
        assert_eq!(frames(100, 33_333, 9000), 6); // Capped at 30, not a missed 33.
        assert_eq!(frames(45, 38_000, 9000), 7); // Truly below the cap.
        ADAPTIVE_APPLIED_TIER.store(7, Ordering::Release);
        assert_eq!(frames(45, 33_333, 9000), 6); // Back at the cap.
        ADAPTIVE_APPLIED_TIER.store(6, Ordering::Release);
        kn_core::pacing::set_configured_rate(Some(kn_core::pacing::Rate::Uncut));
        assert_eq!(frames(44, 35_000, 9000), 6);
        assert_eq!(frames(1, 35_000, 9000), 7);
        set_adaptive_lod_dist_scale(2.18);
        assert_eq!(frames(100, 35_000, 9000), 7); // Wait for the tier-7 commit.
        ADAPTIVE_APPLIED_TIER.store(7, Ordering::Release);
        assert_eq!(frames(45, 35_000, 9000), 8);
        ADAPTIVE_APPLIED_TIER.store(8, Ordering::Release);
        assert_eq!(frames(100, 35_000, 9000), 8);
        assert_eq!(frames(45, 29_000, 9000), 7); // Headroom restores distance.
        ADAPTIVE_APPLIED_TIER.store(7, Ordering::Release);
        menu::change(&mut s, 0, Some(0));
        assert_eq!(adaptive_wanted_tier(), 6);
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("adaptive_lod_distance = off"));

        menu::change(&mut s, 0, Some(1));
        ADAPTIVE_APPLIED_TIER.store(6, Ordering::Release);
        s.opts[1].wanted = Some(1);
        sync_lod_want(&s);
        assert_eq!(frames(100, 35_000, 9000), 6); // Explicit lod_scale wins.
        s.opts[1].wanted = None;
        sync_lod_want(&s);
        assert_eq!(frames(45, 35_000, 9000), 7);
        set_adaptive_lod_dist_scale(1.0);
        assert_eq!(frames(100, 35_000, 9000), 0); // Base governor off.
        ours(Target::AdaptiveLodDistance, None);
        ours(Target::AdaptiveLod, None);
        kn_core::pacing::set_configured_rate(saved_rate);
        ADAPTIVE_APPLIED_TIER.store(0, Ordering::Release);
        ADAPTIVE_SNAP_OFF.store(false, Ordering::Release);
        std::fs::remove_file(&s.path).unwrap();
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn adaptive_lod_distance_restores_the_original_scale_without_compounding() {
        let _serial = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut opts = [opt_with_title(LOD_KEY, 0.589), opt_with_title("grass_lod", 1.0)];
        let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = copy.as_mut_ptr().cast::<u8>();
        let lod = opts[0].def.target;
        let grass = opts[1].def.target;
        // SAFETY: the aligned test allocation covers every field of the settings block.
        unsafe {
            for (tier, factor) in [(6, 1.0), (7, 0.8), (8, 0.6), (8, 0.6), (7, 0.8), (6, 1.0)] {
                apply_draw_scale_with_adaptive(block, &opts, Some(0.75), tier);
                let expected = 0.589 * 0.75 * factor;
                assert!((get(block, lod).unwrap() - expected).abs() < 1e-6);
                assert!((get(block, grass).unwrap() - 0.3).abs() < 1e-6);
                assert_eq!(LOD_WANT.load(Ordering::Relaxed), (expected as f32).to_bits());
            }
            apply_draw_scale_with_adaptive(block, &opts, None, 8);
            assert!((get(block, lod).unwrap() - 0.589 * 0.6).abs() < 1e-6);
            apply_draw_scale_with_adaptive(block, &opts, None, 0);
            assert!((get(block, lod).unwrap() - 0.589).abs() < 1e-6);
            assert_eq!(LOD_WANT.load(Ordering::Relaxed), 0);
            opts[0].running = Some(1);
            put(block, lod, 0.5);
            apply_draw_scale_with_adaptive(block, &opts, Some(0.75), 8);
            assert_eq!(get(block, lod), Some(0.5));
        }
    }

    #[test]
    fn adaptive_lod_scales_clutter_and_grass_without_touching_tree_lod_scale() {
        let _serial = TEST_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Hysteresis holds steady across ±0.12 jitter and snaps cleanly to 0 at <= 1.01.
        assert_eq!(adaptive_tier_with_hysteresis(1.00, 0), 0);
        assert_eq!(adaptive_tier_with_hysteresis(1.12, 0), 0);
        assert_eq!(adaptive_tier_with_hysteresis(1.15, 0), 1);
        assert_eq!(adaptive_tier_with_hysteresis(1.32, 1), 1);
        assert_eq!(adaptive_tier_with_hysteresis(1.34, 1), 2);
        assert_eq!(adaptive_tier_with_hysteresis(1.28, 2), 2);
        assert_eq!(adaptive_tier_with_hysteresis(2.20, 2), 6);
        assert_eq!(adaptive_tier_with_hysteresis(1.00, 6), 0);

        // LOD metres helper matches title +0x5edebc0: clamp(scale, 0.0, 1.0) * 950.0 + 50.0.
        assert_eq!(f32::from_bits(lod_metres_bits(1.0f32.to_bits())), 1000.0);
        assert_eq!(f32::from_bits(lod_metres_bits(0.5f32.to_bits())), 525.0);
        assert_eq!(f32::from_bits(lod_metres_bits(2.0f32.to_bits())), 1000.0);

        let find = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect(key);
        let lod_def = find("lod_scale");
        let grass_def = find("grass_lod");
        let cull_def = find("small_cull_threshold");

        let opts = vec![
            Opt { def: lod_def, wanted: None, running: None, queued: None, title: Some(1.0), env: None },
            Opt { def: grass_def, wanted: None, running: None, queued: None, title: Some(1.0), env: None },
            Opt { def: cull_def, wanted: None, running: None, queued: None, title: Some(1.0), env: None },
        ];

        let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = copy.as_mut_ptr().cast::<u8>();

        unsafe {
            put(block, lod_def.target, 1.0);
            put(block, grass_def.target, 1.0);
            put(block, cull_def.target, 1.0);

            // Max adaptive tier (6): small_cull_threshold rises 1.0 -> 3.7, grass_lod drops 1.0 -> 0.4,
            // while lod_scale stays strictly 1.0 so tree 3D-to-impostor overlap is 100% preserved.
            apply_draw_scale_with_adaptive(block, &opts, None, 6);
            assert!((get(block, lod_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert!((get(block, grass_def.target).unwrap() - 0.4).abs() < 1e-6);
            assert!((get(block, cull_def.target).unwrap() - 3.7).abs() < 1e-6);
            assert_eq!(opts[0].title, Some(1.0));
            assert_eq!(opts[1].title, Some(1.0));
            assert_eq!(opts[2].title, Some(1.0));

            // Returning to tier 0 restores grass_lod and small_cull_threshold to 1.0.
            apply_draw_scale_with_adaptive(block, &opts, None, 0);
            assert!((get(block, lod_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert!((get(block, grass_def.target).unwrap() - 1.0).abs() < 1e-6);
            assert!((get(block, cull_def.target).unwrap() - 1.0).abs() < 1e-6);
        }
    }
}
