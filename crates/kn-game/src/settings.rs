//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game, `kn_hle::settings`):
//! where each lies in the title's settings block, its type, the values
//! offered, and when a change reaches the picture.
//!
//! The block (0x6F8 bytes) is the one `frame_settings_mgr_apply` takes
//! and makes current: a profile part at +0x10 and the system part at
//! +0x450, whose graphics part is at +0x460, its advanced graphics part
//! at +0x4E0 and its video part at +0x628. Offsets here are of the
//! block, as read in the title's code.

/// The size of a settings block.
pub const BLOCK_SIZE: usize = 0x6F8;

/// How a field is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One byte, 0 or 1.
    Bool,
    U32,
    I32,
    F32,
}

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A field of the title's settings block, at this offset.
    Field { at: usize, kind: Kind },
    /// The render size while an upscaler of ours answers the title's, as
    /// a part of the output size (`apps/kestrel-next` `fsr_render_size`).
    UpscalerScale,
    /// The driver's low latency mode (`kn_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// AMD Radeon Anti-Lag 2 (`kn_gpu::antilag`): 0 off, 1 on.
    AntiLag2,
    /// What answers the title's upscaler (`kn_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// AMD FSR upscaler version override (`kn_gpu::fsr::set_version_override`):
    /// `None` / `0` auto (FSR 4.1.2 on supported GPUs, else 3.1.6), `4.0` FSR 4,
    /// `3.1` FSR 3.1.
    FsrVersion,
    /// The upscaled picture's sharpening (`kn_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// Live exposure brightness offset in EV (`kn_gpu::planes`): -2.0 to +2.0.
    Exposure,
    /// The window as a borderless one over its monitor (`kn_gpu::host::ask_borderless`):
    /// 0 off, 1 on.
    Borderless,
    /// Live hardware ray tracing (`DXR 1.1`) traversal and per-frame BVH builds
    /// (`kn_gpu::ask_ray_tracing`): 0 off (empty-TLAS standby), 1 on.
    RayTracing,
    /// The pictures frame generation makes to each of the title's frames
    /// (`kn_gpu::dlssfg`): 0 none, 1 to 3.
    FrameGeneration,
    /// What generates them (`kn_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`kn_gpu::cardmem` `ask_texture_drop_mode`): -1 auto VRAM guard, 0 to 2.
    TextureDetail,
    /// Title streaming pool budget cap (`kn_gpu::pager::ask_stream_budget`):
    /// 0 auto (1600 MB on 8 GB GPUs, 1280 MB on 6 GB GPUs, full on >= 10 GB GPUs),
    /// -1 full console budget, or explicit MB (1280..=2048).
    StreamBudget,
    /// Dynamic distant-LOD CPU frame-rate governor (`kn_recomp::lod`): 0 off,
    /// or target native FPS (20, 25, 30, 45).
    AdaptiveLod,
    /// Optional distance reduction once clutter and grass have reached tier 6.
    AdaptiveLodDistance,
    /// Shader translation wave lane width (`kn_gpu::ask_wave_mode`): 0 auto
    /// (Wave32 on NVIDIA and AMD RDNA 3/4, Wave64 on RDNA 2), 32 Wave32, 64 Wave64.
    WaveMode,
    /// The title's first-person view (`kn_hle::firstperson`): 0 off,
    /// 1 on.
    FirstPerson,
    /// The gameplay camera's horizontal field of view at 16:9 in one view,
    /// degrees (`kn_hle::fov`).
    Fov(FovView),
    /// The title's vignette (`kn_hle::screenfx`): 0 left out, 1 as the
    /// title draws it.
    Vignette,
    /// The title's depth of field (`kn_gpu::dof`): 0 off, 1 on.
    DepthOfField,
    /// Mouse and keyboard as in Darner (`kn_hle` `gameinput::mnk`): 0 off, 1 on.
    DarnerMouse,
    /// Controller vibration intensity multiplier (`kn_hle` `gameinput::set_rumble_scale`):
    /// 0.0 off to 1.0 (100%).
    RumbleStrength,
    /// Display language for the layer's menu, overlay and advisor
    /// (`kn_core::i18n`): index into `LANGUAGE_TAGS`, or `None` for auto.
    Language,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
    /// Composite draw distance scale (`lod_scale`, `grass_lod`, and inverse
    /// `small_cull_threshold` for `< 100%`) applied dynamically to un-overridden fields.
    DrawScale,
    /// Live ambient & scenario pedestrian crowd density multiplier (`kn_hle::population`).
    CrowdDensity,
    /// Live road & parked vehicle traffic density multiplier (`kn_hle::population`).
    TrafficDensity,
    /// OpenXR headset presentation mode (`kn_gpu::vr::set_live_mode_immersive`):
    /// 1 immersive 6DoF, 0 curved 3D cinema screen.
    VrMode,
    /// OpenXR immersive 6DoF hands and right-controller aiming (`kn_gpu::vr::set_live_hands`):
    /// 0 off, 1 on.
    VrHands,
    /// OpenXR immersive 1:1 head-look camera tracking (`kn_gpu::vr::set_live_head_look`):
    /// 0 off, 1 on.
    VrHeadLook,
    /// OpenXR immersive 3D HUD placement (`kn_gpu::vr::set_live_hud_panel`):
    /// 1 floating panel, 0 in-world.
    VrHud,
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => Some("quality"),
            Target::FsrVersion => Some("FSR 4.1.2 on RDNA 4, else FSR 3.1.6"),
            Target::Sharpening => Some("off"),
            Target::Exposure => Some("0.0 EV"),
            Target::Borderless => Some("as the window is (Alt+Enter switches)"),
            Target::RayTracing => Some("on"),
            Target::Reflex => Some("on"),
            Target::AntiLag2 => Some("off"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::TextureDetail => Some("auto (dynamic VRAM watermark governor)"),
            Target::StreamBudget => Some("auto (1600 MB on 8 GB GPUs, full on >= 10 GB GPUs)"),
            Target::AdaptiveLod | Target::AdaptiveLodDistance => Some("off"),
            Target::WaveMode => Some("auto (Wave32 on NVIDIA / RDNA 3-4, Wave64 on RDNA 2)"),
            Target::Language => Some("English"),
            Target::FirstPerson => Some("off"),
            Target::Fov(_) => Some("the title's own"),
            Target::Vignette => Some("on"),
            Target::DepthOfField => Some("on"),
            Target::DarnerMouse => Some("off"),
            Target::RumbleStrength => Some("100%"),
            Target::DrawScale | Target::CrowdDensity | Target::TrafficDensity => Some("100%"),
            Target::VrMode => Some("immersive"),
            Target::VrHands | Target::VrHeadLook => Some("on"),
            Target::VrHud => Some("panel"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } | Target::DrawScale => true,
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
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::VrMode
            | Target::VrHands
            | Target::VrHeadLook
            | Target::VrHud => false,
        }
    }
}

/// The gameplay views that each have a field of view of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FovView {
    ThirdOnFoot,
    ThirdVehicle,
    FirstOnFoot,
    FirstVehicle,
}

/// A size as one number, a [`Choice`]'s value for [`Target::OutputSize`]:
/// width x 65536 + height. Both sides are below 65536, so the number is
/// below 2^32 and an f64 holds it exactly; [`size_of`] gives the two back.
pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

/// The width and the height of a number made by [`size`].
pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

/// When a changed value reaches the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While it runs: the title does not list the field among those
    /// whose change needs a restart (`frame_settings_needs_restart_cmp`),
    /// and the change goes the way the title's own changes go (its
    /// settings manager's set, then its commit at the manager's update).
    Now,
    /// While it runs, by the title's frame reset: the title lists the
    /// field among those whose change it keeps apart
    /// (`frame_settings_needs_restart_cmp`). Its settings manager's set
    /// puts such a change into its restart-pending block and asks for a
    /// frame reset; at the next frame boundary the render thread commits
    /// the block, gives the alias pool back, runs the 48 callbacks that
    /// make the targets, pools and passes again from the current
    /// settings, and builds the pool anew (the frame reset).
    /// The change goes to the same set as one that takes
    /// effect at once.
    Reset,
    /// At the next start, for the reason given: the field's only reader
    /// runs once.
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// Control and VR tracking options shown on the Controls tab.
    Controls,
    /// Engine rendering parameters (`[untested]` in `settings.ini`).
    Untested,
}

/// Graphics subsystem category for [`Page::Untested`] engine options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineGroup {
    Shadows,
    Lighting,
    WaterReflections,
    DetailFoliage,
    Textures,
    EffectsGpu,
    /// Legacy keys with no engine reader (`desired_fps`, `graphics_quality_preset`,
    /// `texture_quality`, `sharpen_intensity`), kept in [`SETTINGS`] for `settings.ini`
    /// compatibility and hidden from the F10 menu.
    Hidden,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option of the file and the menu.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's).
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
    /// An environment variable that sets the same thing and wins over
    /// the file.
    pub env: Option<&'static str>,
    /// Graphics subsystem group for [`Page::Untested`] options.
    pub group: Option<EngineGroup>,
    /// Verified stock Xbox Series X choice text for [`Page::Untested`] options.
    pub series_x: Option<&'static str>,
}

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// The title's quality levels offered in the file and menu. Its enum table
/// (`0x146D70D18`) also has `Custom` (4) and `Special` (5), kept in
/// [`QUALITY_EXTRA`] so they are named when read from the title without
/// being offered as selectable choices.
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
const QUALITY_EXTRA: &[Choice] = &[c("custom", 4.0), c("special", 5.0)];
const POOL_START_REASON: &str =
    "takes effect cleanly at the next start without resizing live simulation or geometry pools";

impl Setting {
    /// Text of a value this setting's field can carry in the title's own
    /// settings block even though it is not offered in [`Self::choices`].
    pub fn title_only_choice(&self, value: f64) -> Option<&'static str> {
        if self.choices == QUALITY {
            QUALITY_EXTRA
                .iter()
                .find(|c| (c.value - value).abs() < 1e-4)
                .map(|c| c.text)
        } else {
            None
        }
    }
}
const DRAW_SCALE: &[Choice] = &[
    c("20%", 0.20),
    c("30%", 0.30),
    c("40%", 0.40),
    c("50%", 0.50),
    c("60%", 0.60),
    c("70%", 0.70),
    c("80%", 0.80),
    c("90%", 0.90),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];
const DENSITY_SCALE: &[Choice] = &[
    c("0%", 0.0),
    c("10%", 0.10),
    c("25%", 0.25),
    c("40%", 0.40),
    c("50%", 0.50),
    c("65%", 0.65),
    c("75%", 0.75),
    c("85%", 0.85),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];

/// Horizontal degrees at 16:9; `default` (the title's own, about 79) is the
/// narrowest.
const FOV: &[Choice] = &[
    c("80", 80.0),
    c("85", 85.0),
    c("90", 90.0),
    c("95", 95.0),
    c("100", 100.0),
    c("105", 105.0),
    c("110", 110.0),
    c("115", 115.0),
    c("120", 120.0),
];

const fn fov(key: &'static str, label: &'static str, about: &'static str, view: FovView) -> Setting {
    Setting {
        key,
        page: Page::Picture,
        label,
        about,
        target: Target::Fov(view),
        choices: FOV,
        when: When::Now,
        env: None,
        group: None,
        series_x: None,
    }
}

const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

#[allow(clippy::too_many_arguments)]
const fn engine(
    group: EngineGroup,
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
    series_x: &'static str,
) -> Setting {
    Setting {
        key,
        page: Page::Untested,
        label,
        about,
        target: field(at, kind),
        choices,
        when,
        env: None,
        group: Some(group),
        series_x: Some(series_x),
    }
}

const fn engine_hidden(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting {
        key,
        page: Page::Untested,
        label,
        about,
        target: field(at, kind),
        choices,
        when,
        env: None,
        group: Some(EngineGroup::Hidden),
        series_x: None,
    }
}

/// Every option, in the order of the file and the menu. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and the HDR
/// fields (the layer's swap chain is not an HDR one).
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "language",
        page: Page::Picture,
        label: "Language",
        about: "Display language for the menu, performance overlay and advisor. Takes effect immediately.",
        target: Target::Language,
        choices: &[
            c("en", 0.0),
            c("de", 1.0),
            c("fr", 2.0),
            c("pl", 3.0),
            c("tr", 4.0),
            c("zh-CN", 5.0),
            c("zh-TW", 6.0),
        ],
        when: When::Now,
        env: Some("KN_LANGUAGE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output (the render size is a part of it).",
        // video.resolutionFullscreen: frame_settings_fill_device_cfg copies
        // it into the device config and takes the mode of that size from
        // the title's own fixed list (these five sizes; one not in it
        // becomes a listed one there, while the frame resets take the
        // setting as it is). rdev_init makes the window and the back
        // buffers at the config's size, once; nothing makes the back
        // buffers again for a changed size.
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &[
            c("3840x2160", size(3840, 2160)),
            c("2560x1440", size(2560, 1440)),
            c("1920x1080", size(1920, 1080)),
            c("1664x936", size(1664, 936)),
            c("1280x720", size(1280, 720)),
        ],
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("KN_RESOLUTION"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. uncap is the title's own no-limit (0).",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply.
        target: field(0x660, Kind::U32),
        choices: &[c("30", 30.0), c("40", 40.0), c("60", 60.0), c("uncap", 0.0)],
        when: When::Now,
        env: Some("KN_FRAME_RATE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "What upscales the picture: NVIDIA DLSS, or AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1), in place of the title's own, which renders at two thirds of the output size (off).",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0)],
        when: When::Reset,
        env: Some("KN_UPSCALER"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size while DLSS or FSR upscales, each side as a part of the output's: native 1 (the upscaler only smooths edges: FSR native AA, DLAA), quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333, to the nearest multiple of 16 pixels.",
        target: Target::UpscalerScale,
        choices: &[
            c("native", 1.0),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("KN_UPSCALER_SCALE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "fsr_version",
        page: Page::Picture,
        label: "FSR Version",
        about: "AMD FSR upscaler version: default automatically prefers FSR 4.1.2 on supported GPUs (else 3.1.6); switching to 3.1 unlocks ~+4-5 FPS higher performance on RDNA 3 GPUs.",
        target: Target::FsrVersion,
        choices: &[c("4", 4.0), c("3.1", 3.1)],
        when: When::Reset,
        env: Some("KN_FSR_VERSION"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's under DLSS, none with the title's own upscaler. The title's own sharpening never runs with an upscaler.",
        target: Target::Sharpening,
        choices: &[
            c("off", 0.0),
            c("0.1", 0.1),
            c("0.2", 0.2),
            c("0.3", 0.3),
            c("0.4", 0.4),
            c("0.5", 0.5),
            c("0.6", 0.6),
            c("0.7", 0.7),
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("1", 1.0),
        ],
        when: When::Now,
        env: Some("KN_SHARPENING"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Live brightness offset in EV for the finished picture (-2.0 to +2.0 EV). Works immediately without restarting.",
        target: Target::Exposure,
        choices: &[
            c("-2.0", -2.0),
            c("-1.5", -1.5),
            c("-1.0", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.25", -0.25),
            c("0.0", 0.0),
            c("+0.25", 0.25),
            c("+0.5", 0.5),
            c("+0.75", 0.75),
            c("+1.0", 1.0),
            c("+1.5", 1.5),
            c("+2.0", 2.0),
        ],
        when: When::Now,
        env: Some("KN_EXPOSURE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "borderless",
        page: Page::Picture,
        label: "Borderless fullscreen",
        about: "The window as a borderless one over its whole monitor (on), or a window with its frame (off). Alt+Enter switches too.",
        target: Target::Borderless,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("KN_BORDERLESS"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "ray_tracing",
        page: Page::Picture,
        label: "Hardware ray tracing (DXR 1.1)",
        about: "Live DXR 1.1 acceleration-structure traversal and per-frame BVH builds. Off drops ray-query dispatches and pauses BVH builds (note: Series X mode relies on hardware RTGI for shadowed bounce lighting; launch with -SeriesS for non-RT GI if turning RT off).",
        target: Target::RayTracing,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_RT"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one, two or three to each (2x to 4x; FSR makes one). Needs DLSS or FSR upscaling.",
        target: Target::FrameGeneration,
        choices: &[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0)],
        when: When::Now,
        env: Some("KN_FRAME_GENERATION"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation, or AMD FSR's. Either works with either upscaler.",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("fsr", 2.0)],
        when: When::Now,
        env: Some("KN_FRAME_GENERATOR"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("KN_REFLEX"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "antilag2",
        page: Page::Picture,
        label: "AMD Anti-Lag 2",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. AMD cards. Off by itself while frame generation runs.",
        target: Target::AntiLag2,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("KN_ANTILAG2"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed texture resolution: auto keeps 100% full detail while VRAM is comfortable and smoothly steps down 1-2 mip levels only if VRAM exceeds 82%/92% of budget (preventing 8 GB GPU PCIe stutter); or fix full / 1-2 levels down manually.",
        target: Target::TextureDetail,
        choices: &[
            c("auto", -1.0),
            c("full", 0.0),
            c("1 level down", 1.0),
            c("2 levels down", 2.0),
        ],
        when: When::Now,
        env: Some("KN_TEXTURE_DETAIL"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "stream_budget",
        page: Page::Picture,
        label: "Stream pool budget",
        about: "Cap on the title's streaming pool and 10 category budgets: auto caps 8 GB GPUs at 1984 MB and 6 GB GPUs at 1536 MB (leaving >= 10 GB GPUs at full console budget) so heavy story missions never starve while 8 GB cards evict old assets cleanly instead of overflowing VRAM. Takes effect at next start.",
        target: Target::StreamBudget,
        choices: &[
            c("auto", 0.0),
            c("1280 MB", 1280.0),
            c("1536 MB", 1536.0),
            c("1792 MB", 1792.0),
            c("1984 MB", 1984.0),
            c("2048 MB", 2048.0),
            c("full", -1.0),
        ],
        when: When::Start("the title's streaming pool and category budgets are sized once at startup"),
        env: Some("KN_STREAM_BUDGET"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "adaptive_lod",
        page: Page::Picture,
        label: "Adaptive CPU LOD",
        about: "Adjusts distant clutter and grass to maintain the target native FPS. Object distance stays unchanged unless Adaptive LOD distance is enabled. 33/36 fps leave headroom for 2x frame generation.",
        target: Target::AdaptiveLod,
        choices: &[
            c("off", 0.0),
            c("20 fps", 20.0),
            c("25 fps", 25.0),
            c("30 fps", 30.0),
            c("33 fps", 33.0),
            c("36 fps", 36.0),
            c("45 fps", 45.0),
            c("60 fps", 60.0),
        ],
        when: When::Now,
        env: Some("KN_ADAPTIVE_LOD"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "adaptive_lod_distance",
        page: Page::Picture,
        label: "Adaptive LOD distance",
        about: "If native FPS stays below target at tier 6, reduce object distance to 80%, then 60% of your draw scale. Trees may pop in. An explicit lod_scale takes priority.",
        target: Target::AdaptiveLodDistance,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_ADAPTIVE_LOD_DISTANCE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "draw_scale",
        page: Page::Picture,
        label: "Draw Distance Scale",
        about: "Scales object and grass detail distances (20% to 150%) and raises small-object culling below 100% to cut CPU draw calls live. Explicit detail overrides still win.",
        target: Target::DrawScale,
        choices: DRAW_SCALE,
        when: When::Now,
        env: Some("KN_DRAW_SCALE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "crowd_density",
        page: Page::Picture,
        label: "Crowd Density",
        about: "Scales ambient pedestrian and scenario spawn density live (0% to 150%) to reduce AI, skinning, and draw CPU load in busy areas. Game build 1.0.2.1 only.",
        target: Target::CrowdDensity,
        choices: DENSITY_SCALE,
        when: When::Now,
        env: Some("KN_CROWD_DENSITY"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "traffic_density",
        page: Page::Picture,
        label: "Traffic Density",
        about: "Scales road and parked vehicle spawn density live (0% to 150%) to reduce simulation and draw CPU load. Game build 1.0.2.1 only.",
        target: Target::TrafficDensity,
        choices: DENSITY_SCALE,
        when: When::Now,
        env: Some("KN_TRAFFIC_DENSITY"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "wave_mode",
        page: Page::Picture,
        label: "Shader wave width",
        about: "SIMD wave lane width shaders are translated for: auto runs hybrid native Wave32/64 on AMD RDNA 3 / RDNA 4 (RX 7000 / RX 9000: PS/VS & Wave32 compute in native Wave32, console Wave64 shadow/hair compute in bit-exact hardware Wave64), Wave64 on RDNA 2 (RX 6000), and Wave32 on NVIDIA. Takes effect at the next start.",
        target: Target::WaveMode,
        choices: &[
            c("auto", 0.0),
            c("wave32", 32.0),
            c("wave64", 64.0),
        ],
        when: When::Start("shaders are translated for the chosen wave width when the GPU device is created"),
        env: Some("KN_HOST_MAX_WAVE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "The view from the character's eyes, on foot and driving (the title has it, no control of its reaches it). F7 switches it too. Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_FIRST_PERSON"),
        group: None,
        series_x: None,
    },
    fov("fov_third_on_foot", "FOV: third person, on foot", "Width of the view behind the character on foot, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.", FovView::ThirdOnFoot),
    fov("fov_third_vehicle", "FOV: third person, vehicle", "Width of the view behind a vehicle you are in, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.", FovView::ThirdVehicle),
    fov("fov_first_on_foot", "FOV: first person, on foot", "Width of the first-person view on foot, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.", FovView::FirstOnFoot),
    fov("fov_first_vehicle", "FOV: first person, vehicle", "Width of the first-person view in a vehicle, in horizontal degrees at 16:9. Default is the title's own. Game build 1.0.2.1 only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.", FovView::FirstVehicle),
    Setting {
        key: "vignette",
        page: Page::Picture,
        label: "Vignette",
        about: "The darkened corners and edges of the picture, also when aiming or moving fast. Off removes them. Game build 1.0.2.1 only.",
        target: Target::Vignette,
        choices: SWITCH,
        when: When::Now,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "depth_of_field",
        page: Page::Picture,
        label: "Depth of Field",
        about: "The title's depth of field blur. Off skips the in-place indirect composite blend immediately without restarting (build 1.0.2.1).",
        target: Target::DepthOfField,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_DOF"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "vr_mode",
        page: Page::Picture,
        label: "VR Display Mode",
        about: "OpenXR headset presentation mode when VR is active (KN_VR=1): Immersive 6DoF full view, or a curved 3D Cinema Screen. Ctrl+F11 toggles live; F11 recenters.",
        target: Target::VrMode,
        choices: &[c("immersive", 1.0), c("screen", 0.0)],
        when: When::Now,
        env: Some("KN_VR_MODE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "vr_hud",
        page: Page::Picture,
        label: "VR Floating 3D HUD",
        about: "In immersive VR, places edge HUD widgets and full-screen menus onto a floating see-through 3D panel while keeping world markers on the scene (Floating Panel), or leaves all UI in-world (In-World).",
        target: Target::VrHud,
        choices: &[c("panel", 1.0), c("world", 0.0)],
        when: When::Now,
        env: Some("KN_VR_HUD"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "darner_mouse",
        page: Page::Picture,
        label: "Mouse and keyboard (Darner)",
        about: "The mouse turns the camera 1:1 and keys come from bindings.ini (Darner's format). Click into the window to capture the mouse; F6 lets it go; [ and ] change the sensitivity. Off: the mouse turns the right stick as before.",
        target: Target::DarnerMouse,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_MNK"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "rumble_strength",
        page: Page::Controls,
        label: "Controller vibration",
        about: "Scales gamepad rumble and DualSense trigger motor intensity live (off to 100%).",
        target: Target::RumbleStrength,
        choices: &[
            c("off", 0.0),
            c("25%", 0.25),
            c("50%", 0.50),
            c("75%", 0.75),
            c("100%", 1.0),
        ],
        when: When::Now,
        env: Some("KN_RUMBLE"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "vr_head_look",
        page: Page::Controls,
        label: "VR Head Look Tracking",
        about: "In immersive VR, turns the gameplay camera 1:1 with headset yaw and pitch. Off leaves camera turning on the controller stick or mouse only. Game build 1.0.2.1 only.",
        target: Target::VrHeadLook,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_VR_HEAD_LOOK"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "vr_hands",
        page: Page::Controls,
        label: "VR 6DoF Hands & Controller Aim",
        about: "In immersive first-person VR with motion controllers, poses the player's arms and weapon onto your 6DoF hands and aims shots along the right controller. Game build 1.0.2.1 only.",
        target: Target::VrHands,
        choices: SWITCH,
        when: When::Now,
        env: Some("KN_VR_HANDS"),
        group: None,
        series_x: None,
    },
    Setting {
        key: "scaling_mode",
        page: Page::Picture,
        label: "Render scale (title's)",
        about: "The title's own render size as a part of the output size; while DLSS or FSR upscales its size is used instead.",
        // advancedGraphics.scalingMode: frame_render_ratio_by_mode_q.
        target: field(0x594, Kind::I32),
        choices: &[
            c("1/1", 0.0),
            c("1/2", 1.0),
            c("2/3", 2.0),
            c("3/4", 3.0),
            c("4/5", 4.0),
            c("5/6", 5.0),
            c("7/8", 6.0),
            c("9/10", 7.0),
            c("11/12", 8.0),
            c("14/15", 9.0),
            c("29/30", 10.0),
        ],
        when: When::Reset,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "taa",
        page: Page::Picture,
        label: "Temporal anti-aliasing",
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on. Under DLSS and FSR the title already runs its FidelityFX upscaler path instead of its own TAA2 pass, so leave it at default (the title's own value).",
        // graphics.taa: frame_settings_apply_sharpen_taa_fsr (> 0, == 1).
        target: field(0x4CC, Kind::I32),
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0)],
        when: When::Reset,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "motion_blur",
        page: Page::Picture,
        label: "Motion blur",
        about: "The title's motion blur.",
        // advancedGraphics.motionBlur: frame_settings_apply_motion_blur.
        target: field(0x56C, Kind::Bool),
        choices: SWITCH,
        when: When::Reset,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "motion_blur_limit",
        page: Page::Picture,
        label: "Motion blur limit",
        about: "Longest blur, the limit of the motion blur's length (the title's default is 16).",
        // advancedGraphics.motionBlurLimit: read every frame by
        // frame_settings_apply_motion_blur.
        target: field(0x570, Kind::F32),
        choices: &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        when: When::Now,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)],
        when: When::Now,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "gamma",
        page: Page::Picture,
        label: "Gamma",
        about: "The picture's gamma, 2.4 at the title's default of 15 (gamma x 0.0533 + 1.6).",
        // graphics.gamma: frame_render_settings_init_q at the renderer's
        // start, and frame_settings_listener_gamma_q, a listener of the
        // settings manager's, at every apply that changes it.
        target: field(0x490, Kind::U32),
        choices: &[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ],
        when: When::Now,
        env: None,
        group: None,
        series_x: None,
    },
    Setting {
        key: "sync_interval",
        page: Page::Picture,
        label: "Sync interval",
        about: "Display refreshes a frame; it sets the frame rate only while the frame-rate cap is 0.",
        // video.vSync: frame_settings_target_fps.
        target: field(0x664, Kind::U32),
        choices: &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Reset,
        env: None,
        group: None,
        series_x: None,
    },
    // --- EngineGroup::Shadows ---
    engine(EngineGroup::Shadows, "directional_shadow_quality", "Sun shadow quality", "Quality of the sun's shadows.", 0x4a0, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::Shadows, "local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::Shadows, "shadow_soft_shadows", "Soft shadows", "Soft shadows.", 0x5ac, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::Shadows, "directional_screen_space_shadow_quality", "Sun screen-space shadows", "Quality of the sun's screen-space shadows.", 0x50c, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now, "0"),
    engine(EngineGroup::Shadows, "world_height_shadow_quality", "Height-map shadow quality", "Quality of the world height-map shadows.", 0x614, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now, "0"),
    engine(EngineGroup::Shadows, "shadow_alpha_shadow_quality", "See-through shadow quality", "Quality of shadows of see-through surfaces.", 0x59c, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::Shadows, "shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::Shadows, "shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::Shadows, "shadow_long_shadows", "Long shadows", "Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now, "off"),
    engine(EngineGroup::Shadows, "shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::Shadows, "rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun.", 0x588, Kind::I32, QUALITY, When::Now, "high"),
    engine(EngineGroup::Shadows, "rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights.", 0x58c, Kind::I32, QUALITY, When::Start("the title takes the value while it runs, but draws with it only once its renderer's resources are made again"), "high"),
    engine(EngineGroup::Shadows, "rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::Shadows, "rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::Shadows, "bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures.", 0x4f8, Kind::I32, QUALITY, When::Now, "high"),
    engine(EngineGroup::Shadows, "global_illumination_quality", "Global illumination quality", "Quality of the global illumination.", 0x4a8, Kind::I32, QUALITY, When::Reset, "high"),
    // --- EngineGroup::Lighting ---
    engine(EngineGroup::Lighting, "lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::Lighting, "volumetrics_quality", "Volumetrics quality", "Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now, "custom"),
    engine(EngineGroup::Lighting, "volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset, "medium"),
    engine(EngineGroup::Lighting, "volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset, "off"),
    engine(EngineGroup::Lighting, "alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, QUALITY, When::Now, "high"),
    engine(EngineGroup::Lighting, "timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now, "medium"),
    // --- EngineGroup::WaterReflections ---
    engine(EngineGroup::WaterReflections, "water_quality", "Water quality", "Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now, "custom"),
    engine(EngineGroup::WaterReflections, "water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::WaterReflections, "water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Start(POOL_START_REASON), "512"),
    engine(EngineGroup::WaterReflections, "water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Start(POOL_START_REASON), "256"),
    engine(EngineGroup::WaterReflections, "water_reflection_ssr", "Water screen-space reflection", "Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::WaterReflections, "water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::WaterReflections, "water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now, "high"),
    engine(EngineGroup::WaterReflections, "water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Start(POOL_START_REASON), "low"),
    engine(EngineGroup::WaterReflections, "mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::WaterReflections, "reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::WaterReflections, "ssro_sample_count", "Screen-space samples", "Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now, "2"),
    // --- EngineGroup::DetailFoliage ---
    engine(EngineGroup::DetailFoliage, "lod_scale", "Object detail distance", "Distance scale of object detail.", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "grass_lod", "Grass detail distance", "Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "small_cull_threshold", "Small object cull size", "Size under which small objects are not drawn.", 0x55c, Kind::F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::DetailFoliage, "tree_tessellation_enabled", "Tree tessellation", "Tessellation of trees.", 0x5cc, Kind::Bool, SWITCH, When::Start(POOL_START_REASON), "off"),
    engine(EngineGroup::DetailFoliage, "imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::DetailFoliage, "vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now, "0"),
    engine(EngineGroup::DetailFoliage, "vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Start(POOL_START_REASON), "2"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_global", "Texture distance, all", "Texture detail distance scale, all textures.", 0x528, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_buildings", "Texture distance, buildings", "Texture detail distance scale, buildings.", 0x538, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_objects", "Texture distance, objects", "Texture detail distance scale, objects.", 0x53c, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_hd", "Texture distance, HD models", "Texture detail distance scale, high-detail models.", 0x540, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_orphan_hd", "Texture distance, lone HD", "Texture detail distance scale, high-detail models without a parent.", 0x544, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_lod", "Texture distance, distant", "Texture detail distance scale, distant models.", 0x548, Kind::F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)], When::Now, "2"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_slod1", "Texture distance, far 1", "Texture detail distance scale, far models, level 1.", 0x54c, Kind::F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)], When::Now, "4"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_slod2", "Texture distance, far 2", "Texture detail distance scale, far models, level 2.", 0x550, Kind::F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)], When::Now, "8"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_slod3", "Texture distance, far 3", "Texture detail distance scale, far models, level 3.", 0x554, Kind::F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)], When::Now, "16"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_slod4", "Texture distance, far 4", "Texture detail distance scale, far models, level 4.", 0x558, Kind::F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)], When::Now, "32"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_mat_high", "Texture distance, high mat.", "Texture detail distance scale, high-detail materials.", 0x52c, Kind::F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)], When::Now, "0.25"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_mat_med", "Texture distance, medium mat.", "Texture detail distance scale, medium-detail materials.", 0x530, Kind::F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)], When::Now, "0.5"),
    engine(EngineGroup::DetailFoliage, "tex_lod_scale_mat_low", "Texture distance, low mat.", "Texture detail distance scale, low-detail materials.", 0x534, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now, "1"),
    // --- EngineGroup::Textures ---
    engine(EngineGroup::Textures, "texture_streaming_quality", "Texture streaming quality", "Quality of texture streaming.", 0x564, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::Textures, "max_tex_upgrades_per_frame", "Texture upgrades a frame", "Texture detail upgrades the streamer makes a frame at most.", 0x560, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)], When::Now, "5"),
    engine(EngineGroup::Textures, "vehicle_max_texture_quality", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now, "ultra"),
    engine(EngineGroup::Textures, "ped_max_texture_quality", "People texture limit", "Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now, "ultra"),
    engine(EngineGroup::Textures, "ped_prop_max_texture_quality", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now, "ultra"),
    engine(EngineGroup::Textures, "weapon_max_texture_quality", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::Textures, "decoration_resolution_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset, "0"),
    engine(EngineGroup::Textures, "manual_mip_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now, "0"),
    // --- EngineGroup::EffectsGpu ---
    engine(EngineGroup::EffectsGpu, "particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::EffectsGpu, "tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now, "high"),
    engine(EngineGroup::EffectsGpu, "decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, QUALITY, When::Now, "high"),
    engine(EngineGroup::EffectsGpu, "deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset, "high"),
    engine(EngineGroup::EffectsGpu, "pom_quality", "Parallax occlusion quality", "Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now, "medium"),
    engine(EngineGroup::EffectsGpu, "damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::EffectsGpu, "lens_flares_screen_res_div_exponent", "Lens flare resolution shift", "Resolution of lens flares, as a power-of-two division of the screen.", 0x568, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)], When::Now, "2"),
    engine(EngineGroup::EffectsGpu, "subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, QUALITY, When::Reset, "medium"),
    engine(EngineGroup::EffectsGpu, "hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Start(POOL_START_REASON), "high"),
    engine(EngineGroup::EffectsGpu, "hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Start(POOL_START_REASON), "high"),
    engine(EngineGroup::EffectsGpu, "fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, QUALITY, When::Start(POOL_START_REASON), "medium"),
    engine(EngineGroup::EffectsGpu, "async_compute_enabled", "Asynchronous compute", "Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::EffectsGpu, "transfer_queues_enabled", "Transfer queues", "Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now, "on"),
    engine(EngineGroup::EffectsGpu, "vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now, "off"),
    engine(EngineGroup::EffectsGpu, "map_msaa", "Map multisampling", "Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now, "off"),
    // --- EngineGroup::Hidden (no-reader legacy keys preserved for settings.ini compatibility) ---
    engine_hidden("desired_fps", "Desired frame rate", "A frame rate the title keeps beside the cap; no reader of it was found.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    engine_hidden("graphics_quality_preset", "Graphics quality preset", "The title's graphics preset number; no reader of it was found.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    engine_hidden("texture_quality", "Texture quality", "Texture quality; no reader of it was found.", 0x4d4, Kind::I32, QUALITY, When::Now),
    engine_hidden("sharpen_intensity", "Sharpening strength (adv.)", "A second sharpening strength, of the advanced part; no reader of it was found.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_of_field_is_a_live_picture_switch_defaulting_to_on() {
        let s = SETTINGS
            .iter()
            .find(|s| s.key == "depth_of_field")
            .expect("depth_of_field option");
        assert_eq!(s.page, Page::Picture);
        assert_eq!(s.target, Target::DepthOfField);
        assert_eq!(s.env, Some("KN_DOF"));
        assert_eq!(s.when, When::Now);
        assert_eq!(s.target.layer_default(), Some("on"));
        assert!(!s.target.in_block());
        assert_eq!(
            s.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(),
            [("off", 0.0), ("on", 1.0)]
        );
    }

    #[test]
    fn population_and_draw_scale_settings_coexist_with_lod_scale() {
        let keys: Vec<&str> = SETTINGS.iter().map(|s| s.key).collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(keys.len(), unique.len(), "every setting key must be unique");

        let distance = SETTINGS.iter().find(|s| s.key == "adaptive_lod_distance").unwrap();
        assert_eq!(distance.page, Page::Picture);
        assert_eq!(distance.target, Target::AdaptiveLodDistance);
        assert_eq!(distance.when, When::Now);
        assert_eq!(distance.env, Some("KN_ADAPTIVE_LOD_DISTANCE"));
        assert_eq!(distance.target.layer_default(), Some("off"));
        assert!(!distance.target.in_block());

        let draw = SETTINGS.iter().find(|s| s.key == "draw_scale").expect("draw_scale");
        assert_eq!(draw.page, Page::Picture);
        assert_eq!(draw.target, Target::DrawScale);
        assert_eq!(draw.when, When::Now);
        assert_eq!(draw.env, Some("KN_DRAW_SCALE"));
        assert_eq!(draw.target.layer_default(), Some("100%"));
        assert!(draw.target.in_block());

        for (key, target, env) in [
            ("crowd_density", Target::CrowdDensity, "KN_CROWD_DENSITY"),
            ("traffic_density", Target::TrafficDensity, "KN_TRAFFIC_DENSITY"),
        ] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(s.page, Page::Picture);
            assert_eq!(s.target, target);
            assert_eq!(s.when, When::Now);
            assert_eq!(s.env, Some(env));
            assert_eq!(s.target.layer_default(), Some("100%"));
            assert!(!s.target.in_block());
            assert_eq!(s.choices.first().map(|c| (c.text, c.value)), Some(("0%", 0.0)));
            assert_eq!(s.choices.last().map(|c| (c.text, c.value)), Some(("150%", 1.50)));
        }

        // Existing `lod_scale` key in `[untested]` must remain intact for settings.ini compatibility.
        let lod = SETTINGS.iter().find(|s| s.key == "lod_scale").expect("lod_scale");
        assert_eq!(lod.target, Target::Field { at: 0x524, kind: Kind::F32 });
    }

    #[test]
    fn vr_live_settings_expose_expected_pages_envs_defaults_and_choices() {
        let mode = SETTINGS.iter().find(|s| s.key == "vr_mode").expect("vr_mode");
        assert_eq!(mode.page, Page::Picture);
        assert_eq!(mode.label, "VR Display Mode");
        assert_eq!(mode.target, Target::VrMode);
        assert_eq!(mode.env, Some("KN_VR_MODE"));
        assert_eq!(mode.when, When::Now);
        assert_eq!(mode.target.layer_default(), Some("immersive"));
        assert!(!mode.target.in_block());
        assert_eq!(
            mode.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(),
            [("immersive", 1.0), ("screen", 0.0)]
        );

        let hud = SETTINGS.iter().find(|s| s.key == "vr_hud").expect("vr_hud");
        assert_eq!(hud.page, Page::Picture);
        assert_eq!(hud.label, "VR Floating 3D HUD");
        assert_eq!(hud.target, Target::VrHud);
        assert_eq!(hud.env, Some("KN_VR_HUD"));
        assert_eq!(hud.when, When::Now);
        assert_eq!(hud.target.layer_default(), Some("panel"));
        assert!(!hud.target.in_block());
        assert_eq!(
            hud.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(),
            [("panel", 1.0), ("world", 0.0)]
        );

        for (key, label, target, env) in [
            ("vr_hands", "VR 6DoF Hands & Controller Aim", Target::VrHands, "KN_VR_HANDS"),
            ("vr_head_look", "VR Head Look Tracking", Target::VrHeadLook, "KN_VR_HEAD_LOOK"),
        ] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(s.page, Page::Controls);
            assert_eq!(s.label, label);
            assert_eq!(s.target, target);
            assert_eq!(s.env, Some(env));
            assert_eq!(s.when, When::Now);
            assert_eq!(s.target.layer_default(), Some("on"));
            assert!(!s.target.in_block());
            assert_eq!(
                s.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(),
                [("off", 0.0), ("on", 1.0)]
            );
        }
    }

    #[test]
    fn quality_settings_name_title_only_custom_and_special() {
        for key in ["volumetrics_quality", "water_quality"] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(s.page, Page::Untested);
            assert_eq!(s.series_x, Some("custom"));
            assert_eq!(
                s.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(),
                [
                    ("low", 0.0),
                    ("medium", 1.0),
                    ("high", 2.0),
                    ("ultra", 3.0),
                ]
            );
            assert_eq!(s.title_only_choice(3.0), None);
            assert_eq!(s.title_only_choice(4.0), Some("custom"));
            assert_eq!(s.title_only_choice(5.0), Some("special"));
            assert_eq!(s.title_only_choice(6.0), None);
        }
        // Numeric settings that also take 4 or 5 must not be mislabelled.
        for key in [
            "ssro_sample_count",
            "gamma",
            "motion_blur_limit",
            "sync_interval",
            "vehicle_hd_count",
        ] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(s.title_only_choice(4.0), None, "{key}");
            assert_eq!(s.title_only_choice(5.0), None, "{key}");
        }
    }

    #[test]
    fn ray_traced_local_shadows_and_pool_sizing_settings_take_effect_at_next_start() {
        for key in [
            "rt_local_shadows",
            "hair_simulation_quality",
            "hair_gpu_memory_budget",
            "fur_display_quality",
            "tree_tessellation_enabled",
            "vehicle_hd_count",
            "water_reflection_res_x",
            "water_reflection_res_y",
            "water_tessellation_quality",
        ] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert!(matches!(s.when, When::Start(_)), "{key} had {:?}", s.when);
        }
    }

    #[test]
    fn every_engine_setting_has_valid_group_ordering_and_series_x_default() {
        let group_rank = |g: EngineGroup| match g {
            EngineGroup::Shadows => 0usize,
            EngineGroup::Lighting => 1,
            EngineGroup::WaterReflections => 2,
            EngineGroup::DetailFoliage => 3,
            EngineGroup::Textures => 4,
            EngineGroup::EffectsGpu => 5,
            EngineGroup::Hidden => 6,
        };

        let mut last_rank = 0usize;
        let mut visible_count = 0usize;
        let mut hidden_keys = Vec::new();

        for s in SETTINGS {
            if s.page != Page::Untested {
                assert_eq!(s.group, None, "{} should not have an EngineGroup", s.key);
                assert_eq!(s.series_x, None, "{} should not have a series_x default", s.key);
                continue;
            }
            let group = s
                .group
                .unwrap_or_else(|| panic!("Page::Untested setting {} missing EngineGroup", s.key));
            let rank = group_rank(group);
            assert!(
                rank >= last_rank,
                "Page::Untested setting {} ({group:?}) is out of EngineGroup order",
                s.key
            );
            last_rank = rank;

            if group == EngineGroup::Hidden {
                assert_eq!(
                    s.series_x, None,
                    "Hidden legacy setting {} should have series_x = None",
                    s.key
                );
                hidden_keys.push(s.key);
            } else {
                visible_count += 1;
                let sx = s.series_x.unwrap_or_else(|| {
                    panic!("Visible engine setting {} missing series_x default", s.key)
                });
                assert!(
                    s.choices.iter().any(|c| c.text == sx)
                        || [4.0, 5.0]
                            .into_iter()
                            .any(|v| s.title_only_choice(v) == Some(sx)),
                    "Engine setting {} series_x={sx:?} is neither a choice nor a title-only choice {:?}",
                    s.key,
                    s.choices.iter().map(|c| c.text).collect::<Vec<_>>()
                );
            }
        }

        assert_eq!(visible_count, 77);
        assert_eq!(
            hidden_keys,
            [
                "desired_fps",
                "graphics_quality_preset",
                "texture_quality",
                "sharpen_intensity",
            ]
        );
    }
}
