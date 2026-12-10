//! `kestrel-next doctor`: fast, 100% read-only, bilingual hardware, D3D12 GPU,
//! display topology, upscaler/OpenXR runtime, game manifest, and cache health suite.
//!
//! Architecture:
//! 1. [`probe`] collects an immutable [`Facts`] snapshot without writing a single byte.
//! 2. [`build_report`] deterministically evaluates [`Facts`] into localized [`Report`]
//!    blocks (`zh-CN`, `zh-TW`, `en`) for unit-testable branch verification.
//! 3. [`render_box`], [`render_plain`], and [`render_json`] format the report with
//!    CJK display-width-aware column alignment (`kn_core::i18n::display_width`),
//!    optional ANSI SGR styling, and `%USERNAME%` path scrubbing.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use kn_core::i18n::display_width;

use crate::Console;

const GIB_F64: f64 = (1u64 << 30) as f64;
const VENDOR_AMD: u32 = 0x1002;
const VENDOR_NVIDIA: u32 = 0x10DE;
const VENDOR_INTEL: u32 = 0x8086;

/// Maximum age in days before a GPU driver is flagged as outdated (`> 180` days).
pub const DRIVER_OLD_DAYS: i64 = 180;

#[cfg(windows)]
const DISPLAY_CLASS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// Parses a GPU `DriverDate` string in either Windows Display Class registry format
/// (`M-D-YYYY`, e.g. `"11-26-2026"`, `"2-3-2026"`) or ISO / slash format
/// (`YYYY-MM-DD` / `YYYY/MM/DD`, e.g. `"2026-11-26"`), returning `(year, month, day)`.
pub fn parse_driver_date(text: &str) -> Option<(u32, u32, u32)> {
    let s = text.trim();
    let sep = if s.contains('-') && !s.contains('/') {
        '-'
    } else if s.contains('/') && !s.contains('-') {
        '/'
    } else {
        return None;
    };
    let mut parts = s.split(sep);
    let (p0, p1, p2) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (a, b, c) = (
        p0.parse::<u32>().ok()?,
        p1.parse::<u32>().ok()?,
        p2.parse::<u32>().ok()?,
    );
    let (y, m, d) = if p0.len() == 4 && p2.len() <= 2 {
        (a, b, c)
    } else if p2.len() == 4 && p0.len() <= 2 {
        (c, a, b)
    } else if a >= 2000 {
        (a, b, c)
    } else {
        (c, a, b)
    };
    ((2000..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d))
        .then_some((y, m, d))
}

/// Exact proleptic Gregorian days since `1970-01-01` (`days_since_epoch(1970, 1, 1) == 0`).
pub fn days_since_epoch(y: u32, m: u32, d: u32) -> i64 {
    let (y, m, d) = (
        i64::from(y) - i64::from(m <= 2),
        i64::from(m),
        i64::from(d),
    );
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Returns the official graphics driver download URL for NVIDIA, AMD, or Intel GPUs.
pub fn driver_download_url(vendor_id: u32, adapter_name: &str) -> Option<&'static str> {
    match vendor_id {
        VENDOR_NVIDIA => return Some("https://www.nvidia.com/Download/index.aspx"),
        VENDOR_AMD => return Some("https://www.amd.com/en/support/download/drivers.html"),
        VENDOR_INTEL => {
            return Some(
                "https://www.intel.com/content/www/us/en/download/785597/intel-arc-iris-xe-graphics-windows.html",
            );
        }
        _ => {}
    }
    let upper = adapter_name.to_ascii_uppercase();
    if upper.contains("NVIDIA") || upper.contains("GEFORCE") {
        Some("https://www.nvidia.com/Download/index.aspx")
    } else if upper.contains("AMD")
        || upper.contains("RADEON")
        || upper.contains("ADVANCED MICRO")
    {
        Some("https://www.amd.com/en/support/download/drivers.html")
    } else if upper.contains("INTEL") {
        Some(
            "https://www.intel.com/content/www/us/en/download/785597/intel-arc-iris-xe-graphics-windows.html",
        )
    } else {
        None
    }
}

/// Display language family selected for `kestrel-next doctor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    ZhCn,
    ZhTw,
    En,
}

impl Lang {
    pub fn from_tag(tag: &str) -> Self {
        let t = tag.trim();
        if t.eq_ignore_ascii_case("zh-TW")
            || t.eq_ignore_ascii_case("zh-HK")
            || t.eq_ignore_ascii_case("zh-Hant")
        {
            Self::ZhTw
        } else if t.len() >= 2 && t[..2].eq_ignore_ascii_case("zh") {
            Self::ZhCn
        } else {
            Self::En
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::En => "en",
        }
    }
}

/// Diagnostic outcome of one check row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Check passed (`√`).
    Pass,
    /// Informational / neutral note (`»`).
    Info,
    /// Non-fatal performance or stability warning (`!`).
    Warn,
    /// Critical missing requirement (`✗`).
    Fail,
}

impl Status {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Pass => "√",
            Self::Info => "»",
            Self::Warn => "!",
            Self::Fail => "✗",
        }
    }

    pub fn plain_badge(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::Pass, Lang::ZhCn | Lang::ZhTw) => "[通过]",
            (Self::Info, Lang::ZhCn) => "[提示]",
            (Self::Info, Lang::ZhTw) => "[提示]",
            (Self::Warn, Lang::ZhCn | Lang::ZhTw) => "[警告]",
            (Self::Fail, Lang::ZhCn) => "[错误]",
            (Self::Fail, Lang::ZhTw) => "[錯誤]",
            (Self::Pass, Lang::En) => "[OK]  ",
            (Self::Info, Lang::En) => "[INFO]",
            (Self::Warn, Lang::En) => "[WARN]",
            (Self::Fail, Lang::En) => "[FAIL]",
        }
    }

    pub fn json_name(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// Kestrel-Next CPU thread scheduler topology classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuTopology {
    /// Symmetric Dual-CCD desktop CPU (e.g. 12C/16C across >= 2 equal >= 16 MiB L3 domains).
    DualCcd3Zone {
        domains: usize,
        l3_per_domain_mb: u64,
        ccd0_cores: usize,
        submit_cores: usize,
        bg_cores: usize,
    },
    /// Asymmetric multi-CCD CPU (e.g. 3D V-Cache + standard CCD).
    AsymmetricVcache {
        domains: usize,
        max_l3_mb: u64,
        min_l3_mb: u64,
    },
    /// Single-CCD large L3 cache CPU (>= 64 MiB L3).
    SingleLargeL3 { l3_mb: u64 },
    /// Hybrid P-Core + E-Core CPU (multiple `EfficiencyClass` tiers).
    HybridPE { p_cores: usize, e_cores: usize },
    /// Homogeneous many-core CPU (>= 16 physical cores).
    ManyCorePartition {
        total_cores: usize,
        title_cores: usize,
        submit_cores: usize,
        bg_cores: usize,
    },
    /// Standard homogeneous CPU (< 16 physical cores).
    Standard { l3_total_mb: u64 },
}

/// AMD RDNA architecture classification by PCI device ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmdArch {
    Rdna1,
    Rdna2,
    Rdna3,
    Rdna4,
}

impl AmdArch {
    pub fn from_device_id(device_id: u32) -> Option<Self> {
        match device_id {
            0x7310..=0x737F => Some(Self::Rdna1),
            0x73A0..=0x73FF | 0x7420..=0x743F => Some(Self::Rdna2),
            0x7440..=0x749F => Some(Self::Rdna3),
            0x7500..=0x75FF => Some(Self::Rdna4),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rdna1 => "RDNA 1 (RX 5000)",
            Self::Rdna2 => "RDNA 2 (RX 6000)",
            Self::Rdna3 => "RDNA 3 (RX 7000)",
            Self::Rdna4 => "RDNA 4 (RX 9000)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct OsFacts {
    pub product_name: String,
    pub display_version: String,
    pub build: u32,
    pub ubr: u32,
}

#[derive(Clone, Debug)]
pub struct CpuFacts {
    pub brand: String,
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub l3_domains: usize,
    pub l3_sizes_mb: Vec<u64>,
    pub topology: CpuTopology,
    pub missing_v3: Vec<&'static str>,
    pub avx512: bool,
    pub clzero: bool,
    pub mwaitx: bool,
    pub sse4a: bool,
}

#[derive(Clone, Debug)]
pub struct MemoryFacts {
    pub total_phys_bytes: u64,
    pub avail_phys_bytes: u64,
    pub total_commit_bytes: u64,
    pub avail_commit_bytes: u64,
    pub populated_dimms: usize,
    pub total_dimm_slots: usize,
    pub configured_mts: Option<u16>,
    pub rated_mts: Option<u16>,
    pub below_rated: Option<(u16, u16)>,
}

#[derive(Clone, Debug)]
pub struct PowerAudioFacts {
    pub on_battery: bool,
    pub has_battery: bool,
    pub audio_device_count: u32,
    pub primary_audio_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SecondaryGpuFacts {
    pub name: String,
    pub vendor_id: u32,
    pub dedicated_vram_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct GpuFacts {
    pub found: bool,
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_vram_bytes: u64,
    pub local_budget_bytes: u64,
    pub local_usage_bytes: u64,
    pub driver_version: Option<String>,
    pub driver_date: Option<(u32, u32, u32)>,
    pub driver_age_days: Option<i64>,
    pub d3d12_device_ok: bool,
    pub d3d12_error: Option<String>,
    pub shader_model: u32,
    pub mesh_shader_tier: i32,
    pub resource_binding_tier: i32,
    pub enhanced_barriers: bool,
    pub raytracing_tier: i32,
    pub wave_ops: bool,
    pub wave_min: u32,
    pub wave_max: u32,
    pub byte_offset_views: bool,
    /// For NVIDIA primary GPUs: `Some(Some(mb))` if configured, `Some(None)` if default 512 MiB.
    pub nv_heap_mb: Option<Option<u32>>,
    /// `HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers\HwSchMode` (`2` = on, `1` = off).
    pub hw_sch_mode: Option<u32>,
    pub other_gpus: Vec<SecondaryGpuFacts>,
}

#[derive(Clone, Debug)]
pub struct DisplayFacts {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub adapter_name: String,
    pub on_primary_gpu: bool,
}

#[derive(Clone, Debug)]
pub struct RuntimeFacts {
    pub agility_core_present: bool,
    pub agility_sdk_layers_present: bool,
    pub shader_replace_dir: Option<String>,
    pub shader_replace_dxil_count: usize,
    pub fsr_upscaler: bool,
    pub fsr_fg: bool,
    pub amd_antilag: bool,
    pub dlss_upscaler: bool,
    pub dlss_fg: bool,
    pub xess_upscaler: bool,
    pub openxr_loader_present: bool,
    pub openxr_active_runtime_name: Option<String>,
    pub openxr_active_runtime_json: Option<String>,
}

#[derive(Clone, Debug)]
pub struct GameFacts {
    pub explicit_cli_path: bool,
    pub resolved_dir: Option<String>,
    pub dir_exists: bool,
    pub manifest_found: bool,
    pub title_id: Option<String>,
    pub version: Option<String>,
    pub exe_found: bool,
    pub exe_pe64_valid: bool,
    pub exe_size_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct CacheFacts {
    pub cache_dir: String,
    pub data_dir: String,
    pub outside_repo: bool,
    pub outside_game_dir: bool,
    pub data_separate_from_cache: bool,
    pub writable_check_ok: bool,
    pub drawn_pipelines_count: usize,
    pub dispatched_pipelines_count: usize,
    pub shader_blob_count: usize,
    pub bcpack_tables_ok: bool,
}

/// Complete immutable snapshot of host hardware, OS, GPU, displays, runtime, game, and cache.
#[derive(Clone, Debug)]
pub struct Facts {
    pub version: String,
    pub console_series_s: bool,
    pub elapsed_ms: u64,
    pub os: OsFacts,
    pub cpu: CpuFacts,
    pub memory: MemoryFacts,
    pub power_audio: PowerAudioFacts,
    pub gpu: GpuFacts,
    pub displays: Vec<DisplayFacts>,
    pub runtime: RuntimeFacts,
    pub game: GameFacts,
    pub cache: CacheFacts,
}

#[derive(Clone, Debug)]
pub struct ReportItem {
    pub key: &'static str,
    pub label: String,
    pub status: Status,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ReportBlock {
    pub index: usize,
    pub title: String,
    pub items: Vec<ReportItem>,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub header: String,
    pub blocks: Vec<ReportBlock>,
    pub failures: usize,
    pub warnings: usize,
    pub summary_status: Status,
    pub summary_line: String,
}

/// Entry point for `kestrel-next doctor`.
pub fn run(path: Option<&Path>, console: Console, plain: bool, json: bool) -> Result<()> {
    let lang = Lang::from_tag(kn_core::i18n::language());
    let facts = probe(path, console);
    let report = build_report(&facts, lang);

    let mut out = io::BufWriter::new(io::stdout().lock());
    if json {
        let text = render_json(&facts, &report, lang);
        writeln!(out, "{text}")?;
    } else if plain {
        let text = render_plain(&report, lang);
        write!(out, "{text}")?;
    } else {
        let use_color = should_use_ansi_color();
        let text = render_box(&report, use_color);
        write!(out, "{text}")?;
    }
    out.flush()?;
    Ok(())
}

/// Scrubs the Windows `%USERNAME%` (and `%USERPROFILE%`) from displayed paths so
/// users can share `kestrel-next doctor` screenshots or logs safely.
pub fn scrub_path(input: &str, username: Option<&str>) -> String {
    let Some(user) = username.map(str::trim).filter(|u| u.len() >= 2) else {
        return input.to_owned();
    };
    scrub_user_segments(input, user)
}

fn current_username() -> Option<String> {
    std::env::var("USERNAME")
        .ok()
        .filter(|u| u.trim().len() >= 2)
        .or_else(|| {
            std::env::var("USER")
                .ok()
                .filter(|u| u.trim().len() >= 2)
        })
}

fn scrub_live_path(path: &Path) -> String {
    let raw = path.display().to_string();
    scrub_path(&raw, current_username().as_deref())
}

fn scrub_user_segments(input: &str, user: &str) -> String {
    // Match `Users\<user>` or `Users/<user>` case-insensitively on segment boundaries
    // so `Alice` matches `C:\Users\Alice\Games` and `C:\Users\Alice` without corrupting
    // `C:\Users\AliceSmith\Games`.
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let found = find_users_prefix_ci(rest);
        let Some((before_len, sep_char, after_users_offset)) = found else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..after_users_offset]);
        let candidate = &rest[after_users_offset..];
        if let Some(matched_byte_len) = starts_with_ci_segment(candidate, user) {
            out.push_str("<user>");
            rest = &candidate[matched_byte_len..];
        } else {
            let _ = (before_len, sep_char);
            rest = candidate;
        }
    }
    out
}

/// Finds `Users\` or `Users/` (preceded by start-of-string, `\`, `/`, or `:`) case-insensitively.
/// Returns `(prefix_start, separator_char, offset_after_separator)`.
fn find_users_prefix_ci(s: &str) -> Option<(usize, char, usize)> {
    let bytes = s.as_bytes();
    let needle = b"users";
    if bytes.len() < 6 {
        return None;
    }
    for i in 0..=bytes.len() - 6 {
        if !s.is_char_boundary(i) {
            continue;
        }
        let boundary_before = i == 0 || matches!(bytes[i - 1], b'\\' | b'/' | b':');
        if !boundary_before {
            continue;
        }
        if bytes[i..i + 5].eq_ignore_ascii_case(needle)
            && matches!(bytes[i + 5], b'\\' | b'/')
        {
            return Some((i, bytes[i + 5] as char, i + 6));
        }
    }
    None
}

/// Checks if `candidate` starts with `user` (case-insensitively for ASCII/Unicode lowercase)
/// followed immediately by end-of-string or a path/quote delimiter (`\`, `/`, `"`, `'`, ` `).
fn starts_with_ci_segment(candidate: &str, user: &str) -> Option<usize> {
    let mut cand_chars = candidate.chars();
    for u_ch in user.chars() {
        let c_ch = cand_chars.next()?;
        if c_ch != u_ch && !c_ch.to_lowercase().eq(u_ch.to_lowercase()) {
            return None;
        }
    }
    let consumed = candidate.len() - cand_chars.as_str().len();
    let next = cand_chars.next();
    if next.is_none_or(|ch| matches!(ch, '\\' | '/' | '"' | '\'' | ' ' | ';')) {
        Some(consumed)
    } else {
        None
    }
}

/// Renders a fixed-width Unicode progress gauge (`━━━━━━──────`).
pub fn gauge_bar(used: u64, total: u64, slots: usize) -> String {
    if slots == 0 {
        return String::new();
    }
    let filled = if total == 0 {
        0
    } else {
        let ratio = (used as f64 / total as f64).clamp(0.0, 1.0);
        ((ratio * slots as f64).round() as usize).min(slots)
    };
    let mut bar = String::with_capacity(slots * 3);
    for _ in 0..filled {
        bar.push('━');
    }
    for _ in filled..slots {
        bar.push('─');
    }
    bar
}

/// Collects a 100% read-only [`Facts`] snapshot of the current host.
pub fn probe(cli_path: Option<&Path>, console: Console) -> Facts {
    let started = Instant::now();
    let os = probe_os();
    let cpu = probe_cpu();
    let memory = probe_memory();
    let power_audio = probe_power_and_audio();
    let (gpu, displays) = probe_gpu_and_displays();
    let runtime = probe_runtime();
    let game = probe_game(cli_path);
    let cache = probe_cache(game.resolved_dir.as_deref());
    let elapsed_ms = started.elapsed().as_millis() as u64;

    Facts {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        console_series_s: matches!(console, Console::SeriesS),
        elapsed_ms,
        os,
        cpu,
        memory,
        power_audio,
        gpu,
        displays,
        runtime,
        game,
        cache,
    }
}

#[cfg(windows)]
fn probe_os() -> OsFacts {
    #[repr(C)]
    struct OsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    let mut build = 0u32;
    // SAFETY: `ntdll.dll` is loaded in every Windows process; `RtlGetVersion` fills the sized struct.
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if !ntdll.is_null()
            && let Some(proc) = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast())
        {
            let rtl_get_version: unsafe extern "system" fn(*mut OsVersionInfoW) -> i32 =
                std::mem::transmute(proc);
            let mut info: OsVersionInfoW = std::mem::zeroed();
            info.dw_os_version_info_size = size_of::<OsVersionInfoW>() as u32;
            if rtl_get_version(&mut info) == 0 {
                build = info.dw_build_number;
            }
        }
    }

    let reg_key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let mut product_name = reg_read_string_hklm(reg_key, "ProductName")
        .unwrap_or_else(|| "Windows".to_owned());
    let display_version = reg_read_string_hklm(reg_key, "DisplayVersion")
        .or_else(|| reg_read_string_hklm(reg_key, "ReleaseId"))
        .unwrap_or_default();
    if build == 0 {
        build = reg_read_string_hklm(reg_key, "CurrentBuild")
            .or_else(|| reg_read_string_hklm(reg_key, "CurrentBuildNumber"))
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
    }
    let ubr = reg_read_dword_hklm(reg_key, "UBR").unwrap_or(0);

    // Windows 11 keeps "Windows 10" in `ProductName` for legacy compatibility on builds >= 22000.
    if build >= 22000 && product_name.contains("Windows 10") {
        product_name = product_name.replace("Windows 10", "Windows 11");
    }

    OsFacts {
        product_name,
        display_version,
        build,
        ubr,
    }
}

#[cfg(not(windows))]
fn probe_os() -> OsFacts {
    OsFacts {
        product_name: std::env::consts::OS.to_owned(),
        display_version: String::new(),
        build: 0,
        ubr: 0,
    }
}

fn probe_cpu() -> CpuFacts {
    let brand = probe_cpu_brand();
    let (clzero, mwaitx, sse4a) = probe_amd_console_isa();
    let missing_v3 = probe_missing_x86_64_v3();
    let avx512 = probe_avx512();
    let (physical_cores, logical_threads, l3_sizes_mb, topology) = probe_cpu_topology();

    CpuFacts {
        brand,
        physical_cores,
        logical_threads,
        l3_domains: l3_sizes_mb.len(),
        l3_sizes_mb,
        topology,
        missing_v3,
        avx512,
        clzero,
        mwaitx,
        sse4a,
    }
}

#[cfg(target_arch = "x86_64")]
fn probe_cpu_brand() -> String {
    use core::arch::x86_64::__cpuid;
    let max_ext = __cpuid(0x8000_0000).eax;
    if max_ext < 0x8000_0004 {
        return "x86_64 Processor".to_owned();
    }
    let mut bytes = [0u8; 48];
    for (i, leaf) in (0x8000_0002u32..=0x8000_0004u32).enumerate() {
        let r = __cpuid(leaf);
        let base = i * 16;
        bytes[base..base + 4].copy_from_slice(&r.eax.to_le_bytes());
        bytes[base + 4..base + 8].copy_from_slice(&r.ebx.to_le_bytes());
        bytes[base + 8..base + 12].copy_from_slice(&r.ecx.to_le_bytes());
        bytes[base + 12..base + 16].copy_from_slice(&r.edx.to_le_bytes());
    }
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let raw = String::from_utf8_lossy(&bytes[..end]);
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "x86_64 Processor".to_owned()
    } else {
        collapsed
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn probe_cpu_brand() -> String {
    std::env::consts::ARCH.to_owned()
}

#[cfg(target_arch = "x86_64")]
fn probe_amd_console_isa() -> (bool, bool, bool) {
    use core::arch::x86_64::__cpuid;
    let max_ext = __cpuid(0x8000_0000).eax;
    let (mut sse4a, mut mwaitx, mut clzero) = (false, false, false);
    if max_ext >= 0x8000_0001 {
        let ext1 = __cpuid(0x8000_0001);
        sse4a = (ext1.ecx & (1 << 6)) != 0;
        mwaitx = (ext1.ecx & (1 << 29)) != 0;
    }
    if max_ext >= 0x8000_0008 {
        let ext8 = __cpuid(0x8000_0008);
        clzero = (ext8.ebx & 1) != 0;
    }
    (clzero, mwaitx, sse4a)
}

#[cfg(not(target_arch = "x86_64"))]
fn probe_amd_console_isa() -> (bool, bool, bool) {
    (false, false, false)
}

#[cfg(target_arch = "x86_64")]
fn probe_missing_x86_64_v3() -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !std::arch::is_x86_feature_detected!("avx2") {
        missing.push("AVX2");
    }
    if !std::arch::is_x86_feature_detected!("bmi1") {
        missing.push("BMI1");
    }
    if !std::arch::is_x86_feature_detected!("bmi2") {
        missing.push("BMI2");
    }
    if !std::arch::is_x86_feature_detected!("fma") {
        missing.push("FMA");
    }
    if !std::arch::is_x86_feature_detected!("f16c") {
        missing.push("F16C");
    }
    if !std::arch::is_x86_feature_detected!("lzcnt") {
        missing.push("LZCNT");
    }
    if !std::arch::is_x86_feature_detected!("popcnt") {
        missing.push("POPCNT");
    }
    if !std::arch::is_x86_feature_detected!("movbe") {
        missing.push("MOVBE");
    }
    missing
}

#[cfg(not(target_arch = "x86_64"))]
fn probe_missing_x86_64_v3() -> Vec<&'static str> {
    vec!["x86-64-v3"]
}

#[cfg(target_arch = "x86_64")]
fn probe_avx512() -> bool {
    std::arch::is_x86_feature_detected!("avx512f")
        && std::arch::is_x86_feature_detected!("avx512bw")
        && std::arch::is_x86_feature_detected!("avx512vl")
}

#[cfg(not(target_arch = "x86_64"))]
fn probe_avx512() -> bool {
    false
}

fn le_word(bytes: &[u8], at: usize, len: usize) -> u64 {
    bytes[at..at + len]
        .iter()
        .rev()
        .fold(0u64, |acc, &b| (acc << 8) | u64::from(b))
}

#[cfg(windows)]
fn query_logical_processor_ex(relation: u32) -> Option<Vec<Vec<u8>>> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    type FnGetInfoEx = unsafe extern "system" fn(u32, *mut u8, *mut u32) -> i32;

    // SAFETY: `kernel32.dll` is permanently loaded; two-call size+fill pattern on 8-byte aligned buffer.
    unsafe {
        let k32 = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
        if k32.is_null() {
            return None;
        }
        let proc = GetProcAddress(k32, c"GetLogicalProcessorInformationEx".as_ptr().cast())?;
        let get_info: FnGetInfoEx = std::mem::transmute(proc);
        let mut len = 0u32;
        let _ = get_info(relation, std::ptr::null_mut(), &mut len);
        if len == 0 || len > 4 * 1024 * 1024 {
            return None;
        }
        let mut words = vec![0u64; (len as usize).div_ceil(8)];
        if get_info(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
            return None;
        }
        let bytes: Vec<u8> = words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .take(len as usize)
            .collect();
        let mut out = Vec::new();
        let mut at = 0usize;
        while at + 8 <= bytes.len() {
            let size = le_word(&bytes, at + 4, 4) as usize;
            if size < 8 || at + size > bytes.len() {
                return None;
            }
            if le_word(&bytes, at, 4) as u32 == relation {
                out.push(bytes[at..at + size].to_vec());
            }
            at += size;
        }
        Some(out)
    }
}

#[cfg(windows)]
fn probe_cpu_topology() -> (usize, usize, Vec<u64>, CpuTopology) {
    const RELATION_CORE: u32 = 0;
    const RELATION_CACHE: u32 = 2;

    let mut cores: Vec<(u8, u16, u64)> = Vec::new();
    let mut logical_threads = 0usize;
    if let Some(entries) = query_logical_processor_ex(RELATION_CORE) {
        for entry in entries {
            if entry.len() >= 48 {
                let eff_class = entry[9];
                let group_count = le_word(&entry, 30, 2) as usize;
                let mut threads_in_core = 0usize;
                let mut g0_mask = 0u64;
                let mut g0_id = 0u16;
                for g in 0..group_count {
                    let off = 32 + g * 16;
                    if off + 10 <= entry.len() {
                        let mask = le_word(&entry, off, 8);
                        let grp = le_word(&entry, off + 8, 2) as u16;
                        threads_in_core += mask.count_ones() as usize;
                        if g == 0 {
                            g0_mask = mask;
                            g0_id = grp;
                        }
                    }
                }
                logical_threads += threads_in_core;
                cores.push((eff_class, g0_id, g0_mask));
            }
        }
    }

    let mut l3_domains_raw: Vec<(u64, u16, u64)> = Vec::new();
    if let Some(entries) = query_logical_processor_ex(RELATION_CACHE) {
        for entry in entries {
            // Cache level at +8, size (u32) at +12, group mask at +40, group at +48.
            if entry.len() >= 56 && entry[8] == 3 {
                let size_bytes = le_word(&entry, 12, 4);
                let mask = le_word(&entry, 40, 8);
                let grp = le_word(&entry, 48, 2) as u16;
                l3_domains_raw.push((size_bytes, grp, mask));
            }
        }
    }
    l3_domains_raw.sort_by_key(|&(_, grp, mask)| (grp, mask.trailing_zeros()));

    if cores.is_empty() {
        let fallback_threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        return (
            fallback_threads,
            fallback_threads,
            Vec::new(),
            CpuTopology::Standard { l3_total_mb: 0 },
        );
    }

    let physical_cores = cores.len();
    let l3_sizes_mb: Vec<u64> = l3_domains_raw.iter().map(|&(b, ..)| b >> 20).collect();
    let topology = classify_cpu_topology(&cores, &l3_domains_raw);
    (physical_cores, logical_threads, l3_sizes_mb, topology)
}

#[cfg(not(windows))]
fn probe_cpu_topology() -> (usize, usize, Vec<u64>, CpuTopology) {
    let n = std::thread::available_parallelism().map_or(1, |p| p.get());
    (n, n, Vec::new(), CpuTopology::Standard { l3_total_mb: 0 })
}

/// Pure classifier matching `kn-hle::modules::placement` thread scheduling rules.
pub fn classify_cpu_topology(
    cores: &[(u8, u16, u64)],
    l3_domains: &[(u64, u16, u64)],
) -> CpuTopology {
    let physical_cores = cores.len();
    let min_eff = cores.iter().map(|&(e, ..)| e).min().unwrap_or(0);
    let max_eff = cores.iter().map(|&(e, ..)| e).max().unwrap_or(0);
    if min_eff != max_eff {
        let p_cores = cores.iter().filter(|&&(e, ..)| e == max_eff).count();
        let e_cores = physical_cores.saturating_sub(p_cores);
        return CpuTopology::HybridPE { p_cores, e_cores };
    }

    if l3_domains.len() >= 2 {
        let min_l3 = l3_domains.iter().map(|&(b, ..)| b).min().unwrap_or(0);
        let max_l3 = l3_domains.iter().map(|&(b, ..)| b).max().unwrap_or(0);
        if min_l3 != max_l3 && max_l3 >= (32 << 20) {
            return CpuTopology::AsymmetricVcache {
                domains: l3_domains.len(),
                max_l3_mb: max_l3 >> 20,
                min_l3_mb: min_l3 >> 20,
            };
        }
        // Symmetric Dual-CCD desktop check (12..=16 cores, >= 16 MiB per CCD, >= 6 cores on CCD0).
        if l3_domains[0].0 >= (16 << 20) && (12..=16).contains(&physical_cores) {
            let (ccd0_grp, ccd0_mask) = (l3_domains[0].1, l3_domains[0].2);
            let ccd0_cores = cores
                .iter()
                .filter(|&&(_, g, m)| g == ccd0_grp && (m & ccd0_mask) != 0)
                .count();
            let other_cores = physical_cores.saturating_sub(ccd0_cores);
            if ccd0_cores >= 6 && other_cores >= 4 {
                return CpuTopology::DualCcd3Zone {
                    domains: l3_domains.len(),
                    l3_per_domain_mb: l3_domains[0].0 >> 20,
                    ccd0_cores,
                    submit_cores: 2,
                    bg_cores: other_cores - 2,
                };
            }
        }
    }

    if physical_cores >= 16 {
        let title_cores = 14usize;
        let rem = physical_cores - title_cores;
        let submit_cores = if rem >= 4 { 2 } else { 1 };
        let bg_cores = rem.saturating_sub(submit_cores);
        return CpuTopology::ManyCorePartition {
            total_cores: physical_cores,
            title_cores,
            submit_cores,
            bg_cores,
        };
    }

    if l3_domains.len() == 1 && (l3_domains[0].0 >> 20) >= 64 {
        return CpuTopology::SingleLargeL3 {
            l3_mb: l3_domains[0].0 >> 20,
        };
    }

    let l3_total_mb = l3_domains.iter().map(|&(b, ..)| b >> 20).sum();
    CpuTopology::Standard { l3_total_mb }
}

#[cfg(windows)]
fn probe_memory() -> MemoryFacts {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    // SAFETY: POD Win32 struct with `dwLength` initialized before `GlobalMemoryStatusEx`.
    let mut st: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    st.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut st) } != 0;

    let (mut populated_dimms, mut total_dimm_slots) = (0, 0);
    let mut configured_mts = None;
    let mut rated_mts = None;
    let mut below_rated = None;

    if let Some(smbios) = crate::advisor::read_raw_smbios_table() {
        (populated_dimms, total_dimm_slots) = crate::advisor::parse_smbios_populated_dimms(&smbios);
        if let Some((cfg, rated)) = crate::advisor::parse_smbios_ram_speeds(&smbios) {
            configured_mts = Some(cfg);
            rated_mts = Some(rated);
        }
        below_rated = crate::advisor::parse_smbios_ram_below_rated(&smbios);
    }

    MemoryFacts {
        total_phys_bytes: if ok { st.ullTotalPhys } else { 0 },
        avail_phys_bytes: if ok { st.ullAvailPhys } else { 0 },
        total_commit_bytes: if ok { st.ullTotalPageFile } else { 0 },
        avail_commit_bytes: if ok { st.ullAvailPageFile } else { 0 },
        populated_dimms,
        total_dimm_slots,
        configured_mts,
        rated_mts,
        below_rated,
    }
}

#[cfg(not(windows))]
fn probe_memory() -> MemoryFacts {
    MemoryFacts {
        total_phys_bytes: 0,
        avail_phys_bytes: 0,
        total_commit_bytes: 0,
        avail_commit_bytes: 0,
        populated_dimms: 0,
        total_dimm_slots: 0,
        configured_mts: None,
        rated_mts: None,
        below_rated: None,
    }
}

#[cfg(windows)]
fn probe_power_and_audio() -> PowerAudioFacts {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    // SAFETY: `GetSystemPowerStatus` writes into a plain POD structure.
    let mut ps: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    let power_ok = unsafe { GetSystemPowerStatus(&mut ps) } != 0;
    // BatteryFlag bit 128 = No system battery; 255 = Unknown.
    let has_battery = power_ok && (ps.BatteryFlag & 128) == 0 && ps.BatteryFlag != 255;
    let on_battery = power_ok && ps.ACLineStatus == 0 && has_battery;

    let (audio_device_count, primary_audio_name) = probe_winmm_audio();
    PowerAudioFacts {
        on_battery,
        has_battery,
        audio_device_count,
        primary_audio_name,
    }
}

#[cfg(not(windows))]
fn probe_power_and_audio() -> PowerAudioFacts {
    PowerAudioFacts {
        on_battery: false,
        has_battery: false,
        audio_device_count: 0,
        primary_audio_name: None,
    }
}

#[cfg(windows)]
fn probe_winmm_audio() -> (u32, Option<String>) {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };

    #[repr(C)]
    struct WaveOutCapsW {
        w_mid: u16,
        w_pid: u16,
        v_driver_version: u32,
        sz_pname: [u16; 32],
        dw_formats: u32,
        w_channels: u16,
        w_reserved1: u16,
        dw_support: u32,
    }

    const _: () = assert!(size_of::<WaveOutCapsW>() == 84);

    let dll: Vec<u16> = "winmm.dll\0".encode_utf16().collect();
    // SAFETY: Loads system32 `winmm.dll`, calls read-only `waveOutGetNumDevs` + `waveOutGetDevCapsW`, and frees.
    unsafe {
        let module = LoadLibraryExW(
            dll.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if module.is_null() {
            return (0, None);
        }
        let mut count = 0u32;
        let mut dev_name = None;
        if let Some(num_proc) = GetProcAddress(module, c"waveOutGetNumDevs".as_ptr().cast()) {
            let get_num: unsafe extern "system" fn() -> u32 = std::mem::transmute(num_proc);
            count = get_num();
            if count > 0
                && let Some(caps_proc) =
                    GetProcAddress(module, c"waveOutGetDevCapsW".as_ptr().cast())
            {
                let get_caps: unsafe extern "system" fn(
                    usize,
                    *mut WaveOutCapsW,
                    u32,
                ) -> u32 = std::mem::transmute(caps_proc);
                let mut caps: WaveOutCapsW = std::mem::zeroed();
                if get_caps(0, &mut caps, size_of::<WaveOutCapsW>() as u32) == 0 {
                    let end = caps
                        .sz_pname
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(caps.sz_pname.len());
                    let mut s = String::from_utf16_lossy(&caps.sz_pname[..end])
                        .trim()
                        .to_owned();
                    if !s.is_empty() {
                        // WinMM `WAVEOUTCAPSW::szPname` caps device names at 31 UTF-16 code units;
                        // close any truncated parenthetical suffix cleanly.
                        let opens = s.chars().filter(|&c| c == '(').count();
                        let closes = s.chars().filter(|&c| c == ')').count();
                        if opens > closes {
                            s.push_str("...)");
                        }
                        dev_name = Some(s);
                    }
                }
            }
        }
        let _ = FreeLibrary(module);
        (count, dev_name)
    }
}

#[cfg(windows)]
fn probe_gpu_and_displays() -> (GpuFacts, Vec<DisplayFacts>) {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    use windows::core::{Interface, PCWSTR};

    struct CandidateAdapter {
        adapter: IDXGIAdapter1,
        name: String,
        vendor_id: u32,
        device_id: u32,
        dedicated_vram: u64,
        luid: (i32, u32),
        wddm_version: Option<String>,
        local_budget: u64,
        local_usage: u64,
    }

    let hw_sch_mode = reg_read_dword_hklm(
        r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
        "HwSchMode",
    );

    let mut candidates: Vec<CandidateAdapter> = Vec::new();
    let mut raw_outputs: Vec<(String, u32, u32, u32, String, (i32, u32))> = Vec::new();

    // SAFETY: Standard read-only DXGI adapter and output enumeration.
    unsafe {
        if let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) {
            let mut idx = 0u32;
            while let Ok(adapter) =
                factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(idx, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
            {
                idx += 1;
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
                    continue;
                }
                let luid = (desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
                if candidates.iter().any(|c| c.luid == luid) {
                    continue;
                }
                let end = desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..end])
                    .trim()
                    .to_owned();
                let wddm_version = adapter
                    .CheckInterfaceSupport(&IDXGIDevice::IID)
                    .ok()
                    .map(format_wddm_quad);

                let (mut local_budget, mut local_usage) = (0u64, 0u64);
                if let Ok(a3) = adapter.cast::<IDXGIAdapter3>() {
                    let mut mem_info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                    if a3
                        .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut mem_info)
                        .is_ok()
                    {
                        local_budget = mem_info.Budget;
                        local_usage = mem_info.CurrentUsage;
                    }
                }

                // Enumerate attached desktop monitors on this adapter.
                let mut out_idx = 0u32;
                while let Ok(output) = adapter.EnumOutputs(out_idx) {
                    out_idx += 1;
                    if let Ok(odesc) = output.GetDesc()
                        && odesc.AttachedToDesktop.as_bool()
                    {
                        let dend = odesc
                            .DeviceName
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(odesc.DeviceName.len());
                        let raw_dev_name = String::from_utf16_lossy(&odesc.DeviceName[..dend]);
                        let short_name = raw_dev_name
                            .strip_prefix(r"\\.\")
                            .unwrap_or(&raw_dev_name)
                            .to_owned();
                        let rect = odesc.DesktopCoordinates;
                        let mut width = rect.right.saturating_sub(rect.left).max(0) as u32;
                        let mut height = rect.bottom.saturating_sub(rect.top).max(0) as u32;
                        let mut refresh_hz = 0u32;

                        let mut dm: DEVMODEW = std::mem::zeroed();
                        dm.dmSize = size_of::<DEVMODEW>() as u16;
                        if EnumDisplaySettingsW(
                            PCWSTR(odesc.DeviceName.as_ptr()),
                            ENUM_CURRENT_SETTINGS,
                            &mut dm,
                        )
                        .as_bool()
                        {
                            if dm.dmPelsWidth > 0 && dm.dmPelsHeight > 0 {
                                width = dm.dmPelsWidth;
                                height = dm.dmPelsHeight;
                            }
                            refresh_hz = dm.dmDisplayFrequency;
                        }
                        raw_outputs.push((short_name, width, height, refresh_hz, name.clone(), luid));
                    }
                }

                candidates.push(CandidateAdapter {
                    adapter,
                    name,
                    vendor_id: desc.VendorId,
                    device_id: desc.DeviceId,
                    dedicated_vram: desc.DedicatedVideoMemory as u64,
                    luid,
                    wddm_version,
                    local_budget,
                    local_usage,
                });
            }
        }
    }

    if candidates.is_empty() {
        return (
            GpuFacts {
                found: false,
                name: String::new(),
                vendor_id: 0,
                device_id: 0,
                dedicated_vram_bytes: 0,
                local_budget_bytes: 0,
                local_usage_bytes: 0,
                driver_version: None,
                driver_date: None,
                driver_age_days: None,
                d3d12_device_ok: false,
                d3d12_error: Some("No hardware DXGI adapter found".to_owned()),
                shader_model: 0,
                mesh_shader_tier: 0,
                resource_binding_tier: 0,
                enhanced_barriers: false,
                raytracing_tier: 0,
                wave_ops: false,
                wave_min: 0,
                wave_max: 0,
                byte_offset_views: false,
                nv_heap_mb: None,
                hw_sch_mode,
                other_gpus: Vec::new(),
            },
            Vec::new(),
        );
    }

    // Mirror `kn-gpu::host::create_host_device`: prefer the first high-performance hardware
    // adapter that creates a D3D12 device with Enhanced Barriers, falling back to the first
    // D3D12-capable adapter, else index 0.
    // If an external `D3D12\D3D12Core.dll` Agility SDK 1.620+ folder is available (e.g. via
    // `KN_FSR_PATH` / `KN_SHADER_REPLACE` when invoked from a build directory or test runner),
    // try `ID3D12SDKConfiguration1::CreateDeviceFactory` as well so Agility 1.620 features
    // (SM 6.8, Enhanced Barriers, ByteOffsetViews) are accurately probed.
    let agility_factory = try_open_agility_device_factory();

    let mut chosen_idx = 0usize;
    let mut chosen_dev: Option<ID3D12Device> = None;
    let mut first_d3d12: Option<(usize, ID3D12Device)> = None;
    let mut last_err: Option<String> = None;
    let mut probed_signatures: Vec<(u32, u32, u64)> = Vec::new();

    for (idx, cand) in candidates.iter().enumerate() {
        let sig = (cand.vendor_id, cand.device_id, cand.dedicated_vram);
        if probed_signatures.contains(&sig) {
            // Skip duplicate IddCx virtual-display proxy clones of an already-probed physical GPU.
            continue;
        }
        probed_signatures.push(sig);

        let created_res = create_d3d12_probe_device(&cand.adapter, agility_factory.as_ref());
        match created_res {
            Ok(dev) => {
                let mut o12 = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
                // SAFETY: `o12` matches `D3D12_FEATURE_D3D12_OPTIONS12`.
                let eb = unsafe {
                    dev.CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS12,
                        (&raw mut o12).cast(),
                        size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>() as u32,
                    )
                    .is_ok()
                        && o12.EnhancedBarriersSupported.as_bool()
                };
                if eb {
                    chosen_idx = idx;
                    chosen_dev = Some(dev);
                    break;
                }
                if first_d3d12.is_none() {
                    first_d3d12 = Some((idx, dev));
                }
            }
            Err(code) => {
                if last_err.is_none() {
                    last_err = Some(format!("{code:#010X}"));
                }
            }
        }
    }

    if chosen_dev.is_none()
        && let Some((idx, dev)) = first_d3d12
    {
        chosen_idx = idx;
        chosen_dev = Some(dev);
    }

    let primary = &candidates[chosen_idx];
    let mut other_gpus: Vec<SecondaryGpuFacts> = Vec::new();
    for (i, c) in candidates.iter().enumerate() {
        if i == chosen_idx {
            continue;
        }
        // Filter out Indirect Display (`IddCx`) virtual mirror clones that duplicate the primary GPU
        // or another already-listed secondary adapter.
        if c.vendor_id == primary.vendor_id
            && c.device_id == primary.device_id
            && c.dedicated_vram == primary.dedicated_vram
            && c.name == primary.name
        {
            continue;
        }
        if other_gpus.iter().any(|g| {
            g.vendor_id == c.vendor_id
                && g.dedicated_vram_bytes == c.dedicated_vram
                && g.name == c.name
        }) {
            continue;
        }
        other_gpus.push(SecondaryGpuFacts {
            name: c.name.clone(),
            vendor_id: c.vendor_id,
            dedicated_vram_bytes: c.dedicated_vram,
        });
    }

    let displays: Vec<DisplayFacts> = raw_outputs
        .into_iter()
        .map(|(name, width, height, refresh_hz, adapter_name, luid)| DisplayFacts {
            name,
            width,
            height,
            refresh_hz,
            adapter_name,
            on_primary_gpu: luid == primary.luid,
        })
        .collect();

    let mut shader_model = 0u32;
    let mut mesh_shader_tier = 0i32;
    let mut resource_binding_tier = 0i32;
    let mut enhanced_barriers = false;
    let mut raytracing_tier = 0i32;
    let mut wave_ops = false;
    let mut wave_min = 0u32;
    let mut wave_max = 0u32;
    let mut byte_offset_views = false;

    if let Some(ref dev) = chosen_dev {
        // SAFETY: Each `CheckFeatureSupport` buffer matches its corresponding `D3D12_FEATURE_*` struct.
        unsafe {
            for sm in [0x69u32, 0x68, 0x67, 0x66, 0x65, 0x64, 0x63, 0x62, 0x61, 0x60] {
                let mut sm_data = D3D12_FEATURE_DATA_SHADER_MODEL {
                    HighestShaderModel: D3D_SHADER_MODEL(sm as i32),
                };
                if dev
                    .CheckFeatureSupport(
                        D3D12_FEATURE_SHADER_MODEL,
                        (&raw mut sm_data).cast(),
                        size_of::<D3D12_FEATURE_DATA_SHADER_MODEL>() as u32,
                    )
                    .is_ok()
                {
                    shader_model = sm_data.HighestShaderModel.0 as u32;
                    break;
                }
            }

            let mut opt0 = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
            if dev
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS,
                    (&raw mut opt0).cast(),
                    size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
                )
                .is_ok()
            {
                resource_binding_tier = opt0.ResourceBindingTier.0;
            }

            let mut opt1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
            if dev
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS1,
                    (&raw mut opt1).cast(),
                    size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS1>() as u32,
                )
                .is_ok()
            {
                wave_ops = opt1.WaveOps.as_bool();
                wave_min = opt1.WaveLaneCountMin;
                wave_max = opt1.WaveLaneCountMax;
            }

            let mut opt5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
            if dev
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS5,
                    (&raw mut opt5).cast(),
                    size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>() as u32,
                )
                .is_ok()
            {
                raytracing_tier = opt5.RaytracingTier.0;
            }

            let mut opt7 = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
            if dev
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS7,
                    (&raw mut opt7).cast(),
                    size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS7>() as u32,
                )
                .is_ok()
            {
                mesh_shader_tier = opt7.MeshShaderTier.0;
            }

            let mut opt12 = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
            if dev
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS12,
                    (&raw mut opt12).cast(),
                    size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>() as u32,
                )
                .is_ok()
            {
                enhanced_barriers = opt12.EnhancedBarriersSupported.as_bool();
            }

            let mut opt22 = [0i32; 4];
            if dev
                .CheckFeatureSupport(
                    D3D12_FEATURE(65),
                    opt22.as_mut_ptr().cast(),
                    size_of_val(&opt22) as u32,
                )
                .is_ok()
            {
                byte_offset_views = opt22[1] != 0;
            }
        }
    }

    let nv_heap_mb = if primary.vendor_id == VENDOR_NVIDIA {
        let own_exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .filter(|n| n.to_ascii_lowercase().starts_with("kestrel-next"))
            .unwrap_or_else(|| "kestrel-next.exe".to_owned());
        Some(crate::nvprofile::query_heap_mb(&own_exe).flatten())
    } else {
        None
    };

    let (reg_driver_ver, driver_date) = probe_display_class_driver(
        primary.vendor_id,
        primary.device_id,
        &primary.name,
        primary.wddm_version.as_deref(),
    );
    let driver_version = reg_driver_ver
        .or_else(|| primary.wddm_version.clone())
        .map(|v| decorate_driver_version(&v, primary.vendor_id));
    let driver_age_days = driver_date.and_then(|(y, m, d)| {
        let now_days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|dur| (dur.as_secs() / 86_400) as i64)?;
        Some((now_days - days_since_epoch(y, m, d)).max(0))
    });

    (
        GpuFacts {
            found: true,
            name: primary.name.clone(),
            vendor_id: primary.vendor_id,
            device_id: primary.device_id,
            dedicated_vram_bytes: primary.dedicated_vram,
            local_budget_bytes: primary.local_budget,
            local_usage_bytes: primary.local_usage,
            driver_version,
            driver_date,
            driver_age_days,
            d3d12_device_ok: chosen_dev.is_some(),
            d3d12_error: if chosen_dev.is_some() { None } else { last_err },
            shader_model,
            mesh_shader_tier,
            resource_binding_tier,
            enhanced_barriers,
            raytracing_tier,
            wave_ops,
            wave_min,
            wave_max,
            byte_offset_views,
            nv_heap_mb,
            hw_sch_mode,
            other_gpus,
        },
        displays,
    )
}

#[cfg(windows)]
fn try_open_agility_device_factory()
-> Option<windows::Win32::Graphics::Direct3D12::ID3D12DeviceFactory> {
    use std::ffi::CString;
    use windows::Win32::Graphics::Direct3D12::{
        CLSID_D3D12SDKConfiguration, D3D12GetInterface, ID3D12SDKConfiguration1,
    };
    use windows::core::PCSTR;

    let (exe_dir, bin_dir) = locate_exe_and_bin_dirs();
    let d3d12_dir = [exe_dir.join("D3D12"), bin_dir.join("D3D12")]
        .into_iter()
        .find(|d| d.join("D3D12Core.dll").is_file())?;

    // `ID3D12SDKConfiguration1::CreateDeviceFactory` requires a path relative to the host `.exe`
    // or any path accepted by the OS Agility loader; try direct path first.
    let path_str = d3d12_dir.to_str()?;
    let c_path = CString::new(path_str).ok()?;

    // SAFETY: Queries read-only `ID3D12SDKConfiguration1` and creates an isolated `ID3D12DeviceFactory`.
    unsafe {
        let mut cfg: Option<ID3D12SDKConfiguration1> = None;
        if D3D12GetInterface(&CLSID_D3D12SDKConfiguration, &mut cfg).is_err() {
            return None;
        }
        let cfg = cfg?;
        cfg.CreateDeviceFactory(620, PCSTR(c_path.as_ptr().cast()))
            .ok()
    }
}

#[cfg(windows)]
fn create_d3d12_probe_device(
    adapter: &windows::Win32::Graphics::Dxgi::IDXGIAdapter1,
    factory: Option<&windows::Win32::Graphics::Direct3D12::ID3D12DeviceFactory>,
) -> std::result::Result<windows::Win32::Graphics::Direct3D12::ID3D12Device, u32> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_FEATURE_D3D12_OPTIONS12, D3D12_FEATURE_DATA_D3D12_OPTIONS12, D3D12CreateDevice,
        ID3D12Device,
    };

    // 1. Try process-default `D3D12CreateDevice` first (uses `agility.rs` exports when running from `bin\`).
    let mut default_dev: Option<ID3D12Device> = None;
    // SAFETY: Standard read-only `D3D12CreateDevice` on a hardware DXGI adapter.
    let default_res =
        unsafe { D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut default_dev) };

    if let (Ok(()), Some(dev)) = (&default_res, default_dev) {
        // If `EnhancedBarriersSupported` is already true (or no external Agility factory is available), use it.
        let mut o12 = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
        // SAFETY: `o12` matches `D3D12_FEATURE_D3D12_OPTIONS12`.
        let eb = unsafe {
            dev.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS12,
                (&raw mut o12).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>() as u32,
            )
            .is_ok()
                && o12.EnhancedBarriersSupported.as_bool()
        };
        if eb || factory.is_none() {
            return Ok(dev);
        }
        if let Some(fac) = factory {
            let mut fac_dev: Option<ID3D12Device> = None;
            // SAFETY: `ID3D12DeviceFactory::CreateDevice` on the same hardware adapter.
            if unsafe { fac.CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut fac_dev) }.is_ok()
                && let Some(fdev) = fac_dev
            {
                return Ok(fdev);
            }
        }
        return Ok(dev);
    }

    // 2. If process-default `D3D12CreateDevice` failed (e.g. `kestrel-next.exe` run outside `bin\`),
    // try the external Agility `ID3D12DeviceFactory`.
    if let Some(fac) = factory {
        let mut fac_dev: Option<ID3D12Device> = None;
        // SAFETY: `ID3D12DeviceFactory::CreateDevice` on a live DXGI hardware adapter.
        if unsafe { fac.CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut fac_dev) }.is_ok()
            && let Some(fdev) = fac_dev
        {
            return Ok(fdev);
        }
    }

    Err(default_res
        .err()
        .map_or(0x8000_4005, |e| e.code().0 as u32))
}

#[cfg(not(windows))]
fn probe_gpu_and_displays() -> (GpuFacts, Vec<DisplayFacts>) {
    (
        GpuFacts {
            found: false,
            name: String::new(),
            vendor_id: 0,
            device_id: 0,
            dedicated_vram_bytes: 0,
            local_budget_bytes: 0,
            local_usage_bytes: 0,
            driver_version: None,
            driver_date: None,
            driver_age_days: None,
            d3d12_device_ok: false,
            d3d12_error: None,
            shader_model: 0,
            mesh_shader_tier: 0,
            resource_binding_tier: 0,
            enhanced_barriers: false,
            raytracing_tier: 0,
            wave_ops: false,
            wave_min: 0,
            wave_max: 0,
            byte_offset_views: false,
            nv_heap_mb: None,
            hw_sch_mode: None,
            other_gpus: Vec::new(),
        },
        Vec::new(),
    )
}

#[cfg(windows)]
fn format_wddm_quad(umd: i64) -> String {
    let v = umd as u64;
    format!(
        "{}.{}.{}.{}",
        v >> 48,
        (v >> 32) & 0xFFFF,
        (v >> 16) & 0xFFFF,
        v & 0xFFFF
    )
}

#[cfg(any(windows, test))]
fn decorate_driver_version(raw: &str, vendor_id: u32) -> String {
    let trimmed = raw.trim();
    if vendor_id == VENDOR_NVIDIA && !trimmed.contains('(') {
        let mut parts = trimmed.split('.');
        if let (Some(_a), Some(_b), Some(c), Some(d), None) = (
            parts.next().and_then(|p| p.parse::<u64>().ok()),
            parts.next().and_then(|p| p.parse::<u64>().ok()),
            parts.next().and_then(|p| p.parse::<u64>().ok()),
            parts.next().and_then(|p| p.parse::<u64>().ok()),
            parts.next(),
        ) && c >= 10
            && d < 10000
        {
            let branch = (c % 10) * 10000 + d;
            if (40000..=99999).contains(&branch) {
                return format!("{trimmed} ({}.{:02})", branch / 100, branch % 100);
            }
        }
    }
    trimmed.to_owned()
}

#[cfg(any(windows, test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct DisplayClassEntry {
    index: u32,
    matching_device_id: String,
    driver_desc: String,
    driver_version: Option<String>,
    driver_date: Option<(u32, u32, u32)>,
    vram_bytes: u64,
}

#[cfg(any(windows, test))]
fn select_display_class_driver<'a>(
    entries: &'a [DisplayClassEntry],
    vendor_id: u32,
    device_id: u32,
    adapter_name: &str,
    active_wddm: Option<&str>,
) -> Option<&'a DisplayClassEntry> {
    if entries.is_empty() {
        return None;
    }
    let pci_tag = (vendor_id != 0 && device_id != 0)
        .then(|| format!("VEN_{vendor_id:04X}&DEV_{device_id:04X}"));
    let want_name = adapter_name.trim().to_ascii_uppercase();

    let date_rank = |e: &DisplayClassEntry| {
        e.driver_date
            .map_or(i64::MIN, |(y, m, d)| days_since_epoch(y, m, d))
    };
    let wddm_match = |e: &DisplayClassEntry| {
        active_wddm.is_some_and(|w| e.driver_version.as_deref() == Some(w))
    };
    let desc_match = |e: &DisplayClassEntry| {
        !want_name.is_empty() && e.driver_desc.to_ascii_uppercase() == want_name
    };

    // 1. Match by PCI `VEN_xxxx&DEV_yyyy` (`MatchingDeviceId`).
    if let Some(ref tag) = pci_tag
        && let Some(best) = entries
            .iter()
            .filter(|e| e.matching_device_id.to_ascii_uppercase().contains(tag))
            .max_by_key(|e| (wddm_match(*e), desc_match(*e), date_rank(*e), e.index))
    {
        return Some(best);
    }

    // 2. Match by `DriverDesc` against the selected DXGI adapter description.
    if !want_name.is_empty()
        && let Some(best) = entries
            .iter()
            .filter(|e| desc_match(*e))
            .max_by_key(|e| (wddm_match(*e), date_rank(*e), e.vram_bytes, e.index))
    {
        return Some(best);
    }

    // 3. Fall back to the adapter with the largest `HardwareInformation.qwMemorySize`.
    entries
        .iter()
        .max_by_key(|e| (e.vram_bytes, date_rank(*e), e.index))
}

#[cfg(windows)]
fn probe_display_class_driver(
    vendor_id: u32,
    device_id: u32,
    adapter_name: &str,
    active_wddm: Option<&str>,
) -> (Option<String>, Option<(u32, u32, u32)>) {
    let mut entries = Vec::new();
    for index in 0..64u32 {
        let subkey = format!(r"{DISPLAY_CLASS_KEY}\{index:04}");
        let driver_desc = reg_read_string_hklm(&subkey, "DriverDesc").unwrap_or_default();
        let matching_device_id =
            reg_read_string_hklm(&subkey, "MatchingDeviceId").unwrap_or_default();
        if driver_desc.is_empty() && matching_device_id.is_empty() {
            continue;
        }
        let driver_version =
            reg_read_string_hklm(&subkey, "DriverVersion").filter(|s| !s.is_empty());
        let driver_date =
            reg_read_string_hklm(&subkey, "DriverDate").and_then(|s| parse_driver_date(&s));
        if driver_version.is_none() && driver_date.is_none() {
            continue;
        }
        let vram_bytes = reg_read_u64_hklm(&subkey, "HardwareInformation.qwMemorySize")
            .or_else(|| reg_read_u64_hklm(&subkey, "HardwareInformation.MemorySize"))
            .unwrap_or(0);
        entries.push(DisplayClassEntry {
            index,
            matching_device_id,
            driver_desc,
            driver_version,
            driver_date,
            vram_bytes,
        });
    }
    let Some(chosen) = select_display_class_driver(
        &entries,
        vendor_id,
        device_id,
        adapter_name,
        active_wddm,
    ) else {
        return (None, None);
    };
    (chosen.driver_version.clone(), chosen.driver_date)
}

fn locate_exe_and_bin_dirs() -> (PathBuf, PathBuf) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));

    // If `KN_FSR_PATH` or `KN_SHADER_REPLACE` points into `<root>\bin\<sub-dir>`, also know `<root>\bin`.
    let hinted_bin = kn_core::env_os("FSR_PATH")
        .or_else(|| kn_core::env_os("SHADER_REPLACE"))
        .or_else(|| kn_core::env_os("DLSS_PATH"))
        .map(PathBuf::from)
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|p| p.join("D3D12").is_dir() || p.join("kestrel-next.exe").is_file());

    let bin_dir = hinted_bin.unwrap_or_else(|| exe_dir.clone());
    (exe_dir, bin_dir)
}

fn probe_runtime() -> RuntimeFacts {
    let (exe_dir, bin_dir) = locate_exe_and_bin_dirs();

    let agility_core_present = exe_dir.join("D3D12").join("D3D12Core.dll").is_file()
        || bin_dir.join("D3D12").join("D3D12Core.dll").is_file();
    let agility_sdk_layers_present = exe_dir.join("D3D12").join("d3d12SDKLayers.dll").is_file()
        || bin_dir.join("D3D12").join("d3d12SDKLayers.dll").is_file();

    // Resolve `shader-replace` directory in the exact order `kn-gpu::shader_replace` searches,
    // plus `../../../shader-replace` for `target/<profile>/deps/<test>.exe`.
    let mut sr_candidates: Vec<PathBuf> = Vec::new();
    if let Some(env_sr) = kn_core::env_os("SHADER_REPLACE")
        .or_else(|| kn_core::env_os("SHADER_REPLACE_DIR"))
        .filter(|v| !v.is_empty())
    {
        sr_candidates.push(PathBuf::from(env_sr));
    }
    sr_candidates.push(exe_dir.join("shader-replace"));
    sr_candidates.push(bin_dir.join("shader-replace"));
    sr_candidates.push(exe_dir.join("..").join("..").join("shader-replace"));
    sr_candidates.push(exe_dir.join("..").join("..").join("..").join("shader-replace"));

    let mut shader_replace_dir = None;
    let mut shader_replace_dxil_count = 0usize;
    for dir in sr_candidates {
        if dir.is_dir() {
            let count = count_files_with_ext(&dir, "dxil");
            if count > 0 || shader_replace_dir.is_none() {
                shader_replace_dxil_count = count;
                shader_replace_dir = Some(scrub_live_path(&dir));
                if count > 0 {
                    break;
                }
            }
        }
    }

    let fsr_dir = kn_core::env_os("FSR_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| bin_dir.join("fsr"));
    let fsr_loader = fsr_dir.join("amd_fidelityfx_loader_dx12.dll").is_file();
    let fsr_upscaler = fsr_dir.join("amd_fidelityfx_upscaler_dx12.dll").is_file()
        && (fsr_loader || bin_dir.join("amd_fidelityfx_loader_dx12.dll").is_file());
    let fsr_fg = fsr_dir
        .join("amd_fidelityfx_framegeneration_dx12.dll")
        .is_file();
    let amd_antilag = fsr_dir.join("amd_antilag_dx12.dll").is_file()
        || bin_dir.join("amd_antilag_dx12.dll").is_file()
        || exe_dir.join("amd_antilag_dx12.dll").is_file();

    let dlss_dir = kn_core::env_os("DLSS_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| bin_dir.join("dlss"));
    let dlss_upscaler = dlss_dir.join("nvngx_dlss.dll").is_file();
    let dlss_fg = dlss_dir.join("nvngx_dlssg.dll").is_file();

    let xess_dir = kn_core::env_os("XESS_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| bin_dir.join("xess"));
    let xess_upscaler =
        xess_dir.join("libxess.dll").is_file() || xess_dir.join("libxess_dx12.dll").is_file();

    let openxr_loader_present = exe_dir.join("openxr_loader.dll").is_file()
        || bin_dir.join("openxr_loader.dll").is_file();
    let (openxr_active_runtime_name, openxr_active_runtime_json) = probe_openxr_runtime();

    RuntimeFacts {
        agility_core_present,
        agility_sdk_layers_present,
        shader_replace_dir,
        shader_replace_dxil_count,
        fsr_upscaler,
        fsr_fg,
        amd_antilag,
        dlss_upscaler,
        dlss_fg,
        xess_upscaler,
        openxr_loader_present,
        openxr_active_runtime_name,
        openxr_active_runtime_json,
    }
}

fn probe_openxr_runtime() -> (Option<String>, Option<String>) {
    #[cfg(windows)]
    {
        let raw = reg_read_string_hklm(r"SOFTWARE\Khronos\OpenXR\1", "ActiveRuntime")
            .map(|s| s.trim().trim_matches('"').to_owned())
            .filter(|s| !s.is_empty());
        let Some(json_path) = raw else {
            return (None, None);
        };
        let scrubbed = scrub_path(&json_path, current_username().as_deref());
        let name = classify_openxr_runtime_name(&json_path);
        (Some(name), Some(scrubbed))
    }
    #[cfg(not(windows))]
    {
        (None, None)
    }
}

pub fn classify_openxr_runtime_name(json_path: &str) -> String {
    let lower = json_path.to_ascii_lowercase();
    if lower.contains("virtualdesktop") || lower.contains("vdxr") {
        "Virtual Desktop VDXR".to_owned()
    } else if lower.contains("steamxr") || lower.contains("steamvr") {
        "SteamVR OpenXR".to_owned()
    } else if lower.contains("oculus") || lower.contains("meta") {
        "Meta Quest Link".to_owned()
    } else if lower.contains("pico") {
        "PICO Connect".to_owned()
    } else if lower.contains("varjo") {
        "Varjo OpenXR".to_owned()
    } else if lower.contains("mixedreality") || lower.contains("wmr") {
        "Windows Mixed Reality".to_owned()
    } else {
        Path::new(json_path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Custom OpenXR".to_owned())
    }
}

fn probe_game(cli_path: Option<&Path>) -> GameFacts {
    let (_, bin_dir) = locate_exe_and_bin_dirs();
    let runtime_root = bin_dir.parent().unwrap_or(&bin_dir);

    let mut explicit_cli_path = false;
    let mut explicit_exe: Option<PathBuf> = None;
    let mut game_dir: Option<PathBuf> = None;

    if let Some(p) = cli_path.filter(|p| !p.as_os_str().is_empty()) {
        explicit_cli_path = true;
        if p.is_file() || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            explicit_exe = Some(p.to_path_buf());
            game_dir = p.parent().map(Path::to_path_buf);
        } else {
            game_dir = Some(p.to_path_buf());
        }
    }

    if game_dir.is_none()
        && let Ok(cfg) = kn_core::Config::load()
    {
        game_dir = cfg.game_dir;
    }

    if game_dir.is_none() {
        for candidate_txt in [
            runtime_root.join("game_dir.txt"),
            bin_dir.join("game_dir.txt"),
            PathBuf::from("game_dir.txt"),
        ] {
            if let Ok(raw) = fs::read_to_string(&candidate_txt) {
                let trimmed = raw.trim().trim_start_matches('\u{FEFF}').trim();
                if !trimmed.is_empty() {
                    game_dir = Some(PathBuf::from(trimmed));
                    break;
                }
            }
        }
    }

    if game_dir.is_none() && Path::new("MicrosoftGame.Config").is_file() {
        game_dir = std::env::current_dir().ok();
    }

    let Some(dir) = game_dir else {
        return GameFacts {
            explicit_cli_path,
            resolved_dir: None,
            dir_exists: false,
            manifest_found: false,
            title_id: None,
            version: None,
            exe_found: false,
            exe_pe64_valid: false,
            exe_size_bytes: 0,
        };
    };

    let scrubbed_dir = scrub_live_path(&dir);
    if !dir.is_dir() {
        return GameFacts {
            explicit_cli_path,
            resolved_dir: Some(scrubbed_dir),
            dir_exists: false,
            manifest_found: false,
            title_id: None,
            version: None,
            exe_found: false,
            exe_pe64_valid: false,
            exe_size_bytes: 0,
        };
    }

    let manifest_path = dir.join("MicrosoftGame.Config");
    let mut manifest_found = false;
    let mut title_id = None;
    let mut version = None;
    let mut manifest_exe_name = None;

    if let Ok(xml) = fs::read_to_string(&manifest_path) {
        manifest_found = true;
        let parsed = parse_microsoft_game_config(&xml);
        title_id = parsed.title_id;
        version = parsed.version;
        manifest_exe_name = parsed.exe_name;
    }

    let exe_path = explicit_exe
        .or_else(|| {
            manifest_exe_name
                .as_deref()
                .map(|n| dir.join(n))
                .filter(|p| p.is_file())
        })
        .or_else(|| find_largest_exe_in_dir(&dir));

    let (exe_found, exe_pe64_valid, exe_size_bytes) = match exe_path {
        Some(ref p) if p.is_file() => {
            let size = fs::metadata(p).map_or(0, |m| m.len());
            let valid = check_pe64_header(p);
            (true, valid, size)
        }
        _ => (false, false, 0),
    };

    GameFacts {
        explicit_cli_path,
        resolved_dir: Some(scrubbed_dir),
        dir_exists: true,
        manifest_found,
        title_id,
        version,
        exe_found,
        exe_pe64_valid,
        exe_size_bytes,
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct ParsedGameManifest {
    pub title_id: Option<String>,
    pub version: Option<String>,
    pub exe_name: Option<String>,
}

/// Lightweight, dependency-free parser for `MicrosoftGame.Config` (`TitleId`,
/// `Identity Version="..."`, and Scarlett `Executable Name="..."`).
pub fn parse_microsoft_game_config(xml: &str) -> ParsedGameManifest {
    let mut out = ParsedGameManifest::default();
    if let Some(tid) = extract_xml_element_text(xml, "TitleId") {
        let cleaned = tid.trim().to_ascii_uppercase();
        if !cleaned.is_empty() {
            out.title_id = Some(cleaned);
        }
    }

    let mut fallback_exe = None;
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if rest.starts_with("!--") {
            if let Some(end) = rest.find("-->") {
                rest = &rest[end + 3..];
                continue;
            }
            break;
        }
        let Some(gt) = rest.find('>') else {
            break;
        };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        let tag_trimmed = tag.trim().trim_end_matches('/').trim();
        let tag_name = tag_trimmed.split_whitespace().next().unwrap_or("");

        if tag_name.eq_ignore_ascii_case("Identity") && out.version.is_none() {
            out.version = extract_xml_attr(tag_trimmed, "Version")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
        } else if tag_name.eq_ignore_ascii_case("Executable") {
            let Some(name) = extract_xml_attr(tag_trimmed, "Name")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let is_dev = extract_xml_attr(tag_trimmed, "IsDevOnly")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
            if is_dev {
                continue;
            }
            let family = extract_xml_attr(tag_trimmed, "TargetDeviceFamily");
            if family
                .as_deref()
                .is_some_and(|f| f.trim().eq_ignore_ascii_case("Scarlett"))
                && out.exe_name.is_none()
            {
                out.exe_name = Some(name);
            } else if fallback_exe.is_none() {
                fallback_exe = Some(name);
            }
        }
    }
    if out.exe_name.is_none() {
        out.exe_name = fallback_exe;
    }
    out
}

fn extract_xml_element_text<'a>(xml: &'a str, element_name: &str) -> Option<&'a str> {
    let mut search = xml;
    let mut offset = 0usize;
    while let Some(lt) = search.find('<') {
        let after_lt = &search[lt + 1..];
        if let Some(gt) = after_lt.find('>') {
            let tag = after_lt[..gt].trim();
            let name = tag.split_whitespace().next().unwrap_or("");
            if name.eq_ignore_ascii_case(element_name) && !tag.ends_with('/') {
                let body_start = offset + lt + 1 + gt + 1;
                let after_open = &xml[body_start..];
                if let Some(close_lt) = after_open.find('<') {
                    return Some(&after_open[..close_lt]);
                }
            }
            let step = lt + 1 + gt + 1;
            offset += step;
            search = &search[step..];
        } else {
            break;
        }
    }
    None
}

fn extract_xml_attr<'a>(tag: &'a str, attr_name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let left = rest[..eq].trim_end();
        let key = left
            .rsplit(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("");
        let right = rest[eq + 1..].trim_start();
        let Some(quote) = right.chars().next().filter(|&c| c == '"' || c == '\'') else {
            rest = &rest[eq + 1..];
            continue;
        };
        let after_q = &right[quote.len_utf8()..];
        let Some(end_q) = after_q.find(quote) else {
            break;
        };
        if key.eq_ignore_ascii_case(attr_name) {
            return Some(&after_q[..end_q]);
        }
        rest = &after_q[end_q + quote.len_utf8()..];
    }
    None
}

fn find_largest_exe_in_dir(dir: &Path) -> Option<PathBuf> {
    let rd = fs::read_dir(dir).ok()?;
    rd.flatten()
        .filter_map(|ent| {
            let p = ent.path();
            if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
                let len = ent.metadata().ok()?.len();
                Some((len, p))
            } else {
                None
            }
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, p)| p)
}

/// Reads at most 4 KiB from `path` to verify a valid 64-bit (`IMAGE_FILE_MACHINE_AMD64`) PE header.
fn check_pe64_header(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    let Ok(n) = f.read(&mut buf) else {
        return false;
    };
    if n < 0x40 || &buf[0..2] != b"MZ" {
        return false;
    }
    let pe_off = u32::from_le_bytes([buf[0x3C], buf[0x3D], buf[0x3E], buf[0x3F]]) as usize;
    if pe_off + 6 > n || &buf[pe_off..pe_off + 4] != b"PE\0\0" {
        return false;
    }
    let machine = u16::from_le_bytes([buf[pe_off + 4], buf[pe_off + 5]]);
    machine == 0x8664
}

fn probe_cache(_resolved_game_dir: Option<&str>) -> CacheFacts {
    let (_, bin_dir) = locate_exe_and_bin_dirs();
    let runtime_root = bin_dir.parent().unwrap_or(&bin_dir);

    let cfg = kn_core::Config::load().ok();
    let env_cache_set = kn_core::env_os("CACHE_DIR").is_some_and(|v| !v.is_empty());
    let env_data_set = kn_core::env_os("DATA_DIR").is_some_and(|v| !v.is_empty());

    let cache_path = if env_cache_set {
        cfg.as_ref()
            .map(|c| c.cache_dir.clone())
            .unwrap_or_else(|| runtime_root.join("cache"))
    } else if runtime_root.join("cache").is_dir() {
        runtime_root.join("cache")
    } else {
        cfg.as_ref()
            .map(|c| c.cache_dir.clone())
            .unwrap_or_else(|| runtime_root.join("cache"))
    };

    let data_path = if env_data_set {
        cfg.as_ref()
            .map(|c| c.data_dir.clone())
            .unwrap_or_else(|| runtime_root.join("data"))
    } else if runtime_root.join("data").is_dir() {
        runtime_root.join("data")
    } else {
        cfg.as_ref()
            .map(|c| c.data_dir.clone())
            .unwrap_or_else(|| runtime_root.join("data"))
    };

    let outside_repo = kn_core::ensure_outside_repo(&cache_path).is_ok()
        && kn_core::ensure_outside_repo(&data_path).is_ok();

    let raw_game_dir = cfg.and_then(|c| c.game_dir);
    let outside_game_dir = match raw_game_dir {
        Some(ref g) if !g.as_os_str().is_empty() => {
            !path_is_inside(&cache_path, g) && !path_is_inside(&data_path, g)
        }
        _ => true,
    };
    let data_separate_from_cache = !path_is_inside(&data_path, &cache_path);
    let writable_check_ok =
        readonly_check_writable(&cache_path) && readonly_check_writable(&data_path);

    let pipelines_dir = cache_path.join("pipelines");
    let drawn_pipelines_count = count_nonempty_lines(&pipelines_dir.join("drawn-pipelines.txt"))
        .max(count_nonempty_lines(&cache_path.join("drawn-pipelines.txt")));
    let dispatched_pipelines_count =
        count_nonempty_lines(&pipelines_dir.join("dispatched-pipelines.txt"));
    let shader_blob_count =
        count_regular_files(&cache_path.join("shaders")) + count_regular_files(&pipelines_dir);

    let bcpack_tables_ok = kn_formats::bcpack::Tables::builtin().is_ok();

    CacheFacts {
        cache_dir: scrub_live_path(&cache_path),
        data_dir: scrub_live_path(&data_path),
        outside_repo,
        outside_game_dir,
        data_separate_from_cache,
        writable_check_ok,
        drawn_pipelines_count,
        dispatched_pipelines_count,
        shader_blob_count,
        bcpack_tables_ok,
    }
}

fn path_is_inside(child: &Path, parent: &Path) -> bool {
    let c = child.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    let mut p = parent
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    if p.is_empty() {
        return false;
    }
    if c == p {
        return true;
    }
    p.push('\\');
    c.starts_with(&p)
}

/// Read-only check that `path` (or its closest existing ancestor) is not marked read-only.
fn readonly_check_writable(path: &Path) -> bool {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if let Ok(meta) = fs::metadata(p) {
            return !meta.permissions().readonly();
        }
        cur = p.parent();
    }
    true
}

fn count_files_with_ext(dir: &Path, ext: &str) -> usize {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|ent| {
            let p = ent.path();
            p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
        })
        .count()
}

fn count_regular_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|ent| ent.file_type().is_ok_and(|ft| ft.is_file()))
        .count()
}

fn count_nonempty_lines(path: &Path) -> usize {
    fs::read_to_string(path)
        .ok()
        .map_or(0, |s| s.lines().filter(|l| !l.trim().is_empty()).count())
}

#[cfg(windows)]
fn reg_read_string_hklm(subkey: &str, value_name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Read-only Win32 registry query with `KEY_READ` and properly sized UTF-16 buffer.
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut kind = 0u32;
        let mut byte_len = 0u32;
        let q1 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            std::ptr::null_mut(),
            &mut byte_len,
        );
        if q1 != 0 || !(kind == REG_SZ || kind == REG_EXPAND_SZ) || byte_len < 2 || byte_len > 16384
        {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut words = vec![0u16; (byte_len as usize).div_ceil(2)];
        let q2 = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            words.as_mut_ptr().cast(),
            &mut byte_len,
        );
        let _ = RegCloseKey(hkey);
        if q2 != 0 {
            return None;
        }
        let word_count = (byte_len as usize) / 2;
        let slice = &words[..word_count.min(words.len())];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(&slice[..end]).trim().to_owned())
    }
}

#[cfg(windows)]
fn reg_read_dword_hklm(subkey: &str, value_name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Read-only 4-byte `REG_DWORD` query on `HKEY_LOCAL_MACHINE`.
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut kind = 0u32;
        let mut data = 0u32;
        let mut byte_len = size_of::<u32>() as u32;
        let q = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            (&raw mut data).cast(),
            &mut byte_len,
        );
        let _ = RegCloseKey(hkey);
        (q == 0 && kind == REG_DWORD && byte_len == 4).then_some(data)
    }
}

#[cfg(windows)]
fn reg_read_u64_hklm(subkey: &str, value_name: &str) -> Option<u64> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_DWORD, REG_QWORD, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW,
    };

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Read-only 4-byte or 8-byte value query on `HKEY_LOCAL_MACHINE`.
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut kind = 0u32;
        let mut buf = [0u8; 8];
        let mut byte_len = buf.len() as u32;
        let q = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            buf.as_mut_ptr(),
            &mut byte_len,
        );
        let _ = RegCloseKey(hkey);
        if q != 0 {
            return None;
        }
        if (kind == REG_QWORD || kind == REG_BINARY) && byte_len == 8 {
            Some(u64::from_le_bytes(buf))
        } else if (kind == REG_DWORD || kind == REG_BINARY) && byte_len == 4 {
            Some(u64::from(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])))
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Pure Report Evaluation (`Facts` -> `Report`)
// ---------------------------------------------------------------------------

fn tr<'a>(lang: Lang, zh_cn: &'a str, zh_tw: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::ZhCn => zh_cn,
        Lang::ZhTw => zh_tw,
        Lang::En => en,
    }
}

/// Pure, deterministic report builder for all 6 diagnostic blocks.
pub fn build_report(facts: &Facts, lang: Lang) -> Report {
    let console_name = if facts.console_series_s {
        "Xbox Series S"
    } else {
        "Xbox Series X"
    };

    let header = match lang {
        Lang::ZhCn => format!(
            "Kestrel-Next v{} · 硬件与运行环境一键体检报告 (目标: {} · {} ms)",
            facts.version, console_name, facts.elapsed_ms
        ),
        Lang::ZhTw => format!(
            "Kestrel-Next v{} · 硬體與執行環境一鍵健檢報告 (目標: {} · {} ms)",
            facts.version, console_name, facts.elapsed_ms
        ),
        Lang::En => format!(
            "Kestrel-Next v{} · Hardware & Environment Health Report ({} · {} ms)",
            facts.version, console_name, facts.elapsed_ms
        ),
    };

    let blocks = vec![
        build_block_system(facts, lang),
        build_block_gpu(facts, lang),
        build_block_displays(facts, lang),
        build_block_runtime(facts, lang),
        build_block_game(facts, lang),
        build_block_cache(facts, lang),
    ];

    let mut failures = 0usize;
    let mut warnings = 0usize;
    for b in &blocks {
        for item in &b.items {
            match item.status {
                Status::Fail => failures += 1,
                Status::Warn => warnings += 1,
                Status::Pass | Status::Info => {}
            }
        }
    }

    let (summary_status, summary_line) = if failures > 0 {
        let msg = match lang {
            Lang::ZhCn => format!(
                "✗ 体检结论: 发现 {failures} 项关键阻断项与 {warnings} 项警告，请按上方提示修复后再启动。"
            ),
            Lang::ZhTw => format!(
                "✗ 健檢結論: 發現 {failures} 項關鍵阻斷項與 {warnings} 項警告，請依上方提示修復後再啟動。"
            ),
            Lang::En => format!(
                "✗ Summary: {failures} critical issue(s) and {warnings} warning(s) found. Resolve critical items above before launching."
            ),
        };
        (Status::Fail, msg)
    } else if warnings > 0 {
        let msg = match lang {
            Lang::ZhCn => format!(
                "! 体检结论: 核心运行条件全部通过 (0 错误 · {warnings} 项优化建议) - 查看上方 [!] 提示可获更稳帧率。"
            ),
            Lang::ZhTw => format!(
                "! 健檢結論: 核心執行條件全部通過 (0 錯誤 · {warnings} 項最佳化建議) - 查看上方 [!] 提示可獲更穩幀率。"
            ),
            Lang::En => format!(
                "! Summary: All required checks passed (0 errors · {warnings} tuning warning(s)) - review [!] items above for peak stability."
            ),
        };
        (Status::Warn, msg)
    } else {
        let msg = match lang {
            Lang::ZhCn => {
                "√ 体检结论: 全部关键项完美通过 (0 错误 · 0 警告) - 当前主机已准备就绪，可满血运行！".to_owned()
            }
            Lang::ZhTw => {
                "√ 健檢結論: 全部關鍵項完美通過 (0 錯誤 · 0 警告) - 目前主機已準備就緒，可滿血執行！".to_owned()
            }
            Lang::En => {
                "√ Summary: All checks passed (0 errors · 0 warnings) - host is ready to run at full performance!".to_owned()
            }
        };
        (Status::Pass, msg)
    };

    Report {
        header,
        blocks,
        failures,
        warnings,
        summary_status,
        summary_line,
    }
}

fn build_block_system(facts: &Facts, lang: Lang) -> ReportBlock {
    let mut items = Vec::with_capacity(8);

    // 1. Windows OS build
    let ver_tag = if facts.os.display_version.is_empty() {
        String::new()
    } else {
        format!(" {}", facts.os.display_version)
    };
    let build_str = if facts.os.ubr > 0 {
        format!("{}.{}", facts.os.build, facts.os.ubr)
    } else {
        format!("{}", facts.os.build)
    };
    let (os_status, os_line) = if facts.os.build >= 19041 {
        let note = tr(
            lang,
            "Agility SDK 1.620+ 支持就绪",
            "Agility SDK 1.620+ 支援就緒",
            "Agility SDK 1.620+ supported",
        );
        (
            Status::Pass,
            format!("{}{} (Build {}) · {}", facts.os.product_name, ver_tag, build_str, note),
        )
    } else {
        let note = tr(
            lang,
            "需升级至 Windows 10 2004 (Build 19041) 或 Windows 11 以支持 D3D12 Agility SDK",
            "需升級至 Windows 10 2004 (Build 19041) 或 Windows 11 以支援 D3D12 Agility SDK",
            "Windows 10 2004 (Build 19041) or Windows 11 required for D3D12 Agility SDK",
        );
        (
            Status::Fail,
            format!("{}{} (Build {}) · {}", facts.os.product_name, ver_tag, build_str, note),
        )
    };
    items.push(ReportItem {
        key: "windows",
        label: tr(lang, "系统版本", "系統版本", "windows").to_owned(),
        status: os_status,
        lines: vec![os_line],
    });

    // 2. Processor & Active Thread Topology
    let l3_summary = if facts.cpu.l3_sizes_mb.is_empty() {
        String::new()
    } else if facts.cpu.l3_sizes_mb.len() >= 2
        && facts
            .cpu
            .l3_sizes_mb
            .iter()
            .all(|&s| s == facts.cpu.l3_sizes_mb[0])
    {
        format!(
            " · {} × {} MB L3",
            facts.cpu.l3_sizes_mb.len(),
            facts.cpu.l3_sizes_mb[0]
        )
    } else {
        let parts: Vec<String> = facts
            .cpu
            .l3_sizes_mb
            .iter()
            .map(|m| format!("{m} MB"))
            .collect();
        format!(" · {} L3", parts.join(" + "))
    };

    let cpu_main = format!(
        "{} ({}C / {}T{})",
        facts.cpu.brand, facts.cpu.physical_cores, facts.cpu.logical_threads, l3_summary
    );
    let topo_line = match facts.cpu.topology {
        CpuTopology::DualCcd3Zone {
            domains,
            l3_per_domain_mb,
            ccd0_cores,
            submit_cores,
            bg_cores,
        } => match lang {
            Lang::ZhCn => format!(
                "↳ Dual-CCD ({domains} × {l3_per_domain_mb} MB L3) → 3-Zone 隔离调度就绪 (CCD0 {ccd0_cores}核游戏 / CCD1 {submit_cores}核提交 / CCD1 {bg_cores}核后台)"
            ),
            Lang::ZhTw => format!(
                "↳ Dual-CCD ({domains} × {l3_per_domain_mb} MB L3) → 3-Zone 隔離排程就緒 (CCD0 {ccd0_cores}核遊戲 / CCD1 {submit_cores}核提交 / CCD1 {bg_cores}核背景)"
            ),
            Lang::En => format!(
                "↳ Dual-CCD ({domains} × {l3_per_domain_mb} MB L3) → 3-Zone isolation ready (CCD0 {ccd0_cores}C Title / CCD1 {submit_cores}C Submit / CCD1 {bg_cores}C BG)"
            ),
        },
        CpuTopology::AsymmetricVcache {
            max_l3_mb,
            min_l3_mb,
            ..
        } => match lang {
            Lang::ZhCn => format!(
                "↳ 3D V-Cache 优先调度 ({max_l3_mb} MB 大缓存 CCD 独占游戏线程 · {min_l3_mb} MB CCD 隔离后台编译/解压)"
            ),
            Lang::ZhTw => format!(
                "↳ 3D V-Cache 優先排程 ({max_l3_mb} MB 大快取 CCD 獨佔遊戲執行緒 · {min_l3_mb} MB CCD 隔離背景編譯/解壓)"
            ),
            Lang::En => format!(
                "↳ 3D V-Cache priority binding ({max_l3_mb} MB L3 CCD dedicated to title · {min_l3_mb} MB CCD isolated for background)"
            ),
        },
        CpuTopology::SingleLargeL3 { l3_mb } => match lang {
            Lang::ZhCn => format!(
                "↳ 3D V-Cache 单 CCD 大缓存 ({l3_mb} MB L3) → 零跨核延迟 + 提交线程最高优先级"
            ),
            Lang::ZhTw => format!(
                "↳ 3D V-Cache 單 CCD 大快取 ({l3_mb} MB L3) → 零跨核延遲 + 提交執行緒最高優先級"
            ),
            Lang::En => format!(
                "↳ 3D V-Cache single-CCD ({l3_mb} MB L3) → zero cross-CCD latency + highest submit priority"
            ),
        },
        CpuTopology::HybridPE { p_cores, e_cores } => match lang {
            Lang::ZhCn => format!(
                "↳ 大小核异构 ({p_cores}P + {e_cores}E) → P-Core 性能核绑定游戏线程，E-Core 隔离后台任务"
            ),
            Lang::ZhTw => format!(
                "↳ 大小核異質 ({p_cores}P + {e_cores}E) → P-Core 效能核綁定遊戲執行緒，E-Core 隔離背景工作"
            ),
            Lang::En => format!(
                "↳ Hybrid ({p_cores}P + {e_cores}E) → P-Core priority binding for title, E-Cores isolated for background"
            ),
        },
        CpuTopology::ManyCorePartition {
            title_cores,
            submit_cores,
            bg_cores,
            ..
        } => match lang {
            Lang::ZhCn => format!(
                "↳ 多核分区调度 ({title_cores} 核游戏 + {submit_cores} 核独立 D3D12 提交 + {bg_cores} 核后台 PSO/解压)"
            ),
            Lang::ZhTw => format!(
                "↳ 多核分區排程 ({title_cores} 核遊戲 + {submit_cores} 核獨立 D3D12 提交 + {bg_cores} 核背景 PSO/解壓)"
            ),
            Lang::En => format!(
                "↳ Many-core partition ({title_cores}C title + {submit_cores}C dedicated D3D12 submit + {bg_cores}C background)"
            ),
        },
        CpuTopology::Standard { .. } => tr(
            lang,
            "↳ 全核均衡调度 + D3D12 提交线程最高优先级 (KN_FRAME_PRIORITY=highest)",
            "↳ 全核均衡排程 + D3D12 提交執行緒最高優先級 (KN_FRAME_PRIORITY=highest)",
            "↳ Full-core balanced scheduling + highest D3D12 submit thread priority",
        )
        .to_owned(),
    };

    let cpu_status = if facts.cpu.physical_cores >= 6 || facts.cpu.logical_threads >= 12 {
        Status::Pass
    } else if facts.cpu.physical_cores >= 4 {
        Status::Warn
    } else {
        Status::Fail
    };
    items.push(ReportItem {
        key: "processor",
        label: tr(lang, "处理器", "處理器", "processor").to_owned(),
        status: cpu_status,
        lines: vec![cpu_main, topo_line],
    });

    // 3. x86-64-v3 & AVX-512 Hot-Detour ISA
    let (isa_status, isa_line) = if !facts.cpu.missing_v3.is_empty() {
        let miss = facts.cpu.missing_v3.join(", ");
        let msg = match lang {
            Lang::ZhCn => format!("缺少必需的 x86-64-v3 指令集: {miss} (主机原生代码无法直接运行)"),
            Lang::ZhTw => format!("缺少必需的 x86-64-v3 指令集: {miss} (主機原生程式碼無法直接執行)"),
            Lang::En => format!("Missing required x86-64-v3 ISA extensions: {miss}"),
        };
        (Status::Fail, msg)
    } else if facts.cpu.avx512 {
        (
            Status::Pass,
            tr(
                lang,
                "x86-64-v3 完整 (AVX2+BMI2+FMA+F16C) · kn-recomp Gen-2: 512-bit AVX-512 满血激活",
                "x86-64-v3 完整 (AVX2+BMI2+FMA+F16C) · kn-recomp Gen-2: 512-bit AVX-512 滿血啟用",
                "x86-64-v3 complete (AVX2+BMI2+FMA+F16C) · kn-recomp Gen-2: 512-bit AVX-512 active",
            )
            .to_owned(),
        )
    } else {
        (
            Status::Pass,
            tr(
                lang,
                "x86-64-v3 完整 (AVX2+BMI2+FMA+F16C) · kn-recomp Gen-2: 256-bit AVX2 激活",
                "x86-64-v3 完整 (AVX2+BMI2+FMA+F16C) · kn-recomp Gen-2: 256-bit AVX2 啟用",
                "x86-64-v3 complete (AVX2+BMI2+FMA+F16C) · kn-recomp Gen-2: 256-bit AVX2 active",
            )
            .to_owned(),
        )
    };
    items.push(ReportItem {
        key: "isa / recomp",
        label: tr(lang, "指令集加速", "指令集加速", "isa / recomp").to_owned(),
        status: isa_status,
        lines: vec![isa_line],
    });

    // 4. AMD Console-Specific ISA (CLZERO / MONITORX+MWAITX / SSE4a)
    let (amd_status, amd_line) = if facts.cpu.clzero && facts.cpu.mwaitx && facts.cpu.sse4a {
        (
            Status::Pass,
            tr(
                lang,
                "原生硬件支持 (CLZERO · MONITORX/MWAITX · SSE4a)",
                "原生硬體支援 (CLZERO · MONITORX/MWAITX · SSE4a)",
                "Native hardware support (CLZERO · MONITORX/MWAITX · SSE4a)",
            )
            .to_owned(),
        )
    } else {
        let mut absent = Vec::new();
        if !facts.cpu.clzero {
            absent.push("CLZERO");
        }
        if !facts.cpu.mwaitx {
            absent.push("MWAITX");
        }
        if !facts.cpu.sse4a {
            absent.push("SSE4a");
        }
        let absent_str = absent.join("/");
        let msg = match lang {
            Lang::ZhCn => format!(
                "缺失指令 ({absent_str}) 由 KN_PATCH_WAITS 原地原子热补丁零开销接管"
            ),
            Lang::ZhTw => format!(
                "缺失指令 ({absent_str}) 由 KN_PATCH_WAITS 原地原子熱修補零開銷接管"
            ),
            Lang::En => format!(
                "Missing ({absent_str}) handled zero-overhead by KN_PATCH_WAITS in-place atomic hot-patch"
            ),
        };
        (Status::Info, msg)
    };
    items.push(ReportItem {
        key: "amd-isa",
        label: tr(lang, "主机专属指令", "主機專屬指令", "amd-isa").to_owned(),
        status: amd_status,
        lines: vec![amd_line],
    });

    // 5. Physical Memory + SMBIOS Topology + XMP/EXPO + Low-RAM Guard
    let total_ram_gib = facts.memory.total_phys_bytes as f64 / GIB_F64;
    let avail_ram_gib = facts.memory.avail_phys_bytes as f64 / GIB_F64;
    let used_ram_bytes = facts
        .memory
        .total_phys_bytes
        .saturating_sub(facts.memory.avail_phys_bytes);
    let used_ram_gib = used_ram_bytes as f64 / GIB_F64;
    let ram_bar = gauge_bar(used_ram_bytes, facts.memory.total_phys_bytes, 12);

    let dimm_desc = match (facts.memory.populated_dimms, facts.memory.total_dimm_slots) {
        (1, slots) if slots >= 2 => match lang {
            Lang::ZhCn => format!(" · 单通道 (1/{slots} 插槽)"),
            Lang::ZhTw => format!(" · 單通道 (1/{slots} 插槽)"),
            Lang::En => format!(" · Single-channel (1/{slots} slots)"),
        },
        (2, slots) if slots >= 2 => match lang {
            Lang::ZhCn => format!(" · 双通道 (2/{slots} 插槽)"),
            Lang::ZhTw => format!(" · 雙通道 (2/{slots} 插槽)"),
            Lang::En => format!(" · Dual-channel (2/{slots} slots)"),
        },
        (p, slots) if p >= 3 && slots >= p => match lang {
            Lang::ZhCn | Lang::ZhTw => format!(" · 多通道 ({p}/{slots} 插槽)"),
            Lang::En => format!(" · Multi-DIMM ({p}/{slots} slots)"),
        },
        _ => String::new(),
    };

    let speed_desc = if let Some((cfg, rated)) = facts.memory.below_rated {
        format!(" · {cfg}/{rated} MT/s")
    } else if let Some(cfg) = facts.memory.configured_mts {
        format!(" · {cfg} MT/s")
    } else {
        String::new()
    };

    let ram_primary = match lang {
        Lang::ZhCn | Lang::ZhTw => format!(
            "{ram_bar} {used_ram_gib:.1} / {total_ram_gib:.1} GiB (可用 {avail_ram_gib:.1} GiB){dimm_desc}{speed_desc}"
        ),
        Lang::En => format!(
            "{ram_bar} {used_ram_gib:.1} / {total_ram_gib:.1} GiB ({avail_ram_gib:.1} GiB free){dimm_desc}{speed_desc}"
        ),
    };

    let mut ram_lines = vec![ram_primary];
    let mut ram_status = Status::Pass;
    if total_ram_gib < 14.5 {
        ram_status = Status::Warn;
        ram_lines.push(
            tr(
                lang,
                "↳ 物理内存低于 16 GB 标称容量: 请关闭后台浏览器并在 SSD 开启虚拟内存页面文件",
                "↳ 實體記憶體低於 16 GB 標稱容量: 請關閉背景瀏覽器並在 SSD 開啟虛擬記憶體分頁檔",
                "↳ Under 16 GB physical RAM: close background apps and ensure an SSD pagefile is enabled",
            )
            .to_owned(),
        );
    } else if total_ram_gib <= 20.0 {
        ram_lines.push(
            tr(
                lang,
                "↳ 低内存防爆护航已就绪 (KN_LOW_RAM 自动激活，实测常驻占用 5.1~6.6 GB)",
                "↳ 低記憶體防爆護航已就緒 (KN_LOW_RAM 自動啟用，實測常駐佔用 5.1~6.6 GB)",
                "↳ Low-RAM guard ready (KN_LOW_RAM auto-active, measured 5.1-6.6 GB resident footprint)",
            )
            .to_owned(),
        );
    }
    if let Some((cfg, rated)) = facts.memory.below_rated {
        ram_status = Status::Warn;
        let xmp_msg = match lang {
            Lang::ZhCn => format!(
                "↳ 内存当前运行在 {cfg} MT/s，低于标称 {rated} MT/s: 建议在主板 BIOS 开启 XMP / EXPO"
            ),
            Lang::ZhTw => format!(
                "↳ 記憶體目前運行於 {cfg} MT/s，低於標稱 {rated} MT/s: 建議在主機板 BIOS 開啟 XMP / EXPO"
            ),
            Lang::En => format!(
                "↳ RAM running at {cfg} MT/s vs rated {rated} MT/s: enable XMP / EXPO in BIOS for full bandwidth"
            ),
        };
        ram_lines.push(xmp_msg);
    }
    items.push(ReportItem {
        key: "memory",
        label: tr(lang, "物理内存", "實體記憶體", "memory").to_owned(),
        status: ram_status,
        lines: ram_lines,
    });

    // 6. Virtual Memory Commit Limit
    let total_commit_gib = facts.memory.total_commit_bytes as f64 / GIB_F64;
    let avail_commit_gib = facts.memory.avail_commit_bytes as f64 / GIB_F64;
    let used_commit_bytes = facts
        .memory
        .total_commit_bytes
        .saturating_sub(facts.memory.avail_commit_bytes);
    let used_commit_gib = used_commit_bytes as f64 / GIB_F64;
    let commit_bar = gauge_bar(used_commit_bytes, facts.memory.total_commit_bytes, 12);
    let commit_primary = match lang {
        Lang::ZhCn | Lang::ZhTw => format!(
            "{commit_bar} {used_commit_gib:.1} / {total_commit_gib:.1} GiB (剩余可提交 {avail_commit_gib:.1} GiB)"
        ),
        Lang::En => format!(
            "{commit_bar} {used_commit_gib:.1} / {total_commit_gib:.1} GiB ({avail_commit_gib:.1} GiB commit free)"
        ),
    };
    let mut commit_lines = vec![commit_primary];
    let commit_status = if avail_commit_gib >= 16.0 {
        Status::Pass
    } else {
        commit_lines.push(
            tr(
                lang,
                "↳ 剩余虚拟内存提交不足 16 GiB: 请在 NVMe/SSD 分区开启“系统管理的大小”页面文件以防闪退",
                "↳ 剩餘虛擬記憶體提交不足 16 GiB: 請在 NVMe/SSD 磁碟區開啟「系統管理的大小」分頁檔以防閃退",
                "↳ Under 16 GiB commit free: enable a system-managed SSD pagefile to prevent OOM crashes",
            )
            .to_owned(),
        );
        Status::Warn
    };
    items.push(ReportItem {
        key: "commit",
        label: tr(lang, "虚拟内存提交", "虛擬記憶體提交", "commit").to_owned(),
        status: commit_status,
        lines: commit_lines,
    });

    // 7. Power Status
    let (pwr_status, pwr_line) = if facts.power_audio.on_battery {
        (
            Status::Warn,
            tr(
                lang,
                "电池供电: CPU 与显卡会大幅降频限功耗，请插上电源适配器运行",
                "電池供電: CPU 與顯示卡會大幅降頻限功耗，請插上電源變壓器執行",
                "On battery power: CPU and GPU will throttle heavily; plug in AC power",
            )
            .to_owned(),
        )
    } else {
        (
            Status::Pass,
            tr(
                lang,
                "交流电源供电 (满血性能输出)",
                "交流電源供電 (滿血效能輸出)",
                "AC power online (full performance)",
            )
            .to_owned(),
        )
    };
    items.push(ReportItem {
        key: "power",
        label: tr(lang, "电源状态", "電源狀態", "power").to_owned(),
        status: pwr_status,
        lines: vec![pwr_line],
    });

    // 8. Audio Playback Devices
    let (snd_status, snd_line) = if facts.power_audio.audio_device_count > 0 {
        let dev = facts
            .power_audio
            .primary_audio_name
            .as_deref()
            .unwrap_or("Default Audio Output");
        let n = facts.power_audio.audio_device_count;
        let line = match lang {
            Lang::ZhCn => format!("{dev} (共 {n} 个活动播放设备)"),
            Lang::ZhTw => format!("{dev} (共 {n} 個使用中播放裝置)"),
            Lang::En => format!("{dev} ({n} playback endpoint(s) active)"),
        };
        (Status::Pass, line)
    } else {
        (
            Status::Fail,
            tr(
                lang,
                "未检测到活动音频播放设备: 游戏音频时钟初始化可能卡死，请连接耳机/音箱或启用声卡",
                "未偵測到使用中音訊播放裝置: 遊戲音訊時鐘初始化可能卡住，請連接耳機/喇叭或啟用音效卡",
                "No active audio playback device enabled: connect headphones/speakers before launching",
            )
            .to_owned(),
        )
    };
    items.push(ReportItem {
        key: "sound",
        label: tr(lang, "音频设备", "音訊裝置", "sound").to_owned(),
        status: snd_status,
        lines: vec![snd_line],
    });

    ReportBlock {
        index: 1,
        title: tr(
            lang,
            "系统、处理器拓扑与内存",
            "系統、處理器拓撲與記憶體",
            "System, CPU Topology & Memory",
        )
        .to_owned(),
        items,
    }
}

fn build_block_gpu(facts: &Facts, lang: Lang) -> ReportBlock {
    let mut items = Vec::with_capacity(8);

    if !facts.gpu.found {
        items.push(ReportItem {
            key: "card",
            label: tr(lang, "主渲染显卡", "主渲染顯示卡", "card").to_owned(),
            status: Status::Fail,
            lines: vec![
                tr(
                    lang,
                    "未检测到支持 DXGI 的硬件显卡",
                    "未偵測到支援 DXGI 的硬體顯示卡",
                    "No hardware DXGI graphics adapter detected",
                )
                .to_owned(),
            ],
        });
        return ReportBlock {
            index: 2,
            title: tr(
                lang,
                "显卡、D3D12 特性与驱动",
                "顯示卡、D3D12 特性與驅動",
                "GPU, Direct3D 12 Capabilities & Driver",
            )
            .to_owned(),
            items,
        };
    }

    // 1. Primary Card (+ secondary cards if any)
    let vram_gib = facts.gpu.dedicated_vram_bytes as f64 / GIB_F64;
    let arch_badge = if facts.gpu.vendor_id == VENDOR_AMD {
        AmdArch::from_device_id(facts.gpu.device_id)
            .map(|a| format!(" [{}]", a.label()))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let drv_ver = facts
        .gpu
        .driver_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let card_line = match drv_ver {
        Some(ver) => {
            let drv_word = tr(lang, "驱动", "驅動", "Driver");
            format!(
                "{}{} · {:.1} GiB VRAM · {} {}",
                facts.gpu.name, arch_badge, vram_gib, drv_word, ver
            )
        }
        None => format!("{}{} · {:.1} GiB VRAM", facts.gpu.name, arch_badge, vram_gib),
    };
    let card_status = if vram_gib >= 6.0 {
        Status::Pass
    } else {
        Status::Warn
    };
    items.push(ReportItem {
        key: "card",
        label: tr(lang, "主渲染显卡", "主渲染顯示卡", "card").to_owned(),
        status: card_status,
        lines: vec![card_line],
    });

    if !facts.gpu.other_gpus.is_empty() {
        let others: Vec<String> = facts
            .gpu
            .other_gpus
            .iter()
            .map(|g| format!("{} ({:.1} GiB)", g.name, g.dedicated_vram_bytes as f64 / GIB_F64))
            .collect();
        items.push(ReportItem {
            key: "other card",
            label: tr(lang, "其它显卡", "其它顯示卡", "other card").to_owned(),
            status: Status::Info,
            lines: vec![others.join(" · ")],
        });
    }

    // 1b. Graphics Driver Version & Age Health Check (`> 180` days)
    let drv_date_iso = facts
        .gpu
        .driver_date
        .map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"));
    if drv_ver.is_some() || drv_date_iso.is_some() {
        let drv_label = tr(lang, "显卡驱动", "顯示卡驅動", "Graphics Driver").to_owned();
        let (drv_status, drv_lines) = match facts.gpu.driver_age_days {
            Some(days) if days > DRIVER_OLD_DAYS => {
                let headline = match (drv_ver, drv_date_iso.as_deref(), lang) {
                    (Some(v), Some(dt), Lang::ZhCn) => format!(
                        "版本 {v} · 发布日期 {dt} (距今 {days} 天，已超 {DRIVER_OLD_DAYS} 天)"
                    ),
                    (Some(v), Some(dt), Lang::ZhTw) => format!(
                        "版本 {v} · 發佈日期 {dt} (距今 {days} 天，已超 {DRIVER_OLD_DAYS} 天)"
                    ),
                    (Some(v), Some(dt), Lang::En) => format!(
                        "Version {v} · {dt} ({days} days old, > {DRIVER_OLD_DAYS} days)"
                    ),
                    (Some(v), None, Lang::ZhCn | Lang::ZhTw) => format!(
                        "版本 {v} (距今 {days} 天，已超 {DRIVER_OLD_DAYS} 天)"
                    ),
                    (Some(v), None, Lang::En) => format!(
                        "Version {v} ({days} days old, > {DRIVER_OLD_DAYS} days)"
                    ),
                    (None, Some(dt), Lang::ZhCn) => format!(
                        "发布日期 {dt} (距今 {days} 天，已超 {DRIVER_OLD_DAYS} 天)"
                    ),
                    (None, Some(dt), Lang::ZhTw) => format!(
                        "發佈日期 {dt} (距今 {days} 天，已超 {DRIVER_OLD_DAYS} 天)"
                    ),
                    (None, Some(dt), Lang::En) => format!(
                        "Driver date {dt} ({days} days old, > {DRIVER_OLD_DAYS} days)"
                    ),
                    (None, None, _) => unreachable!(),
                };
                let risk_line = tr(
                    lang,
                    "↳ 驱动已超 6 个月未更新: 旧版驱动易引发 D3D12 设备丢失 (0x887A0005)、黑贴图或 FSR/DLSS 帧生成失效",
                    "↳ 驅動已超 6 個月未更新: 舊版驅動易引發 D3D12 裝置遺失 (0x887A0005)、黑貼圖或 FSR/DLSS 幀生成失效",
                    "↳ Driver is over 6 months old: outdated drivers can cause D3D12 Device Lost (0x887A0005), black textures, or FSR/DLSS frame-generation failures",
                )
                .to_owned();
                let fix_line = match driver_download_url(facts.gpu.vendor_id, &facts.gpu.name) {
                    Some(url) => match lang {
                        Lang::ZhCn => format!("↳ 官方最新驱动下载: {url}"),
                        Lang::ZhTw => format!("↳ 官方最新驅動下載: {url}"),
                        Lang::En => format!("↳ Update driver: {url}"),
                    },
                    None => tr(
                        lang,
                        "↳ 请前往显卡厂商官网下载并安装最新显卡驱动",
                        "↳ 請前往顯示卡廠商官網下載並安裝最新顯示卡驅動",
                        "↳ Download and install the latest graphics driver from your GPU vendor",
                    )
                    .to_owned(),
                };
                (Status::Warn, vec![headline, risk_line, fix_line])
            }
            age_opt => {
                let headline = match (drv_ver, drv_date_iso.as_deref(), age_opt, lang) {
                    (Some(v), Some(dt), Some(days), Lang::ZhCn) if days >= 0 => {
                        format!("版本 {v} · 发布日期 {dt} (距今 {days} 天)")
                    }
                    (Some(v), Some(dt), Some(days), Lang::ZhTw) if days >= 0 => {
                        format!("版本 {v} · 發佈日期 {dt} (距今 {days} 天)")
                    }
                    (Some(v), Some(dt), Some(days), Lang::En) if days >= 0 => {
                        format!("Version {v} · {dt} ({days} days old)")
                    }
                    (Some(v), Some(dt), _, Lang::ZhCn) => format!("版本 {v} · 发布日期 {dt}"),
                    (Some(v), Some(dt), _, Lang::ZhTw) => format!("版本 {v} · 發佈日期 {dt}"),
                    (Some(v), Some(dt), _, Lang::En) => format!("Version {v} · {dt}"),
                    (Some(v), None, _, Lang::ZhCn | Lang::ZhTw) => format!("版本 {v}"),
                    (Some(v), None, _, Lang::En) => format!("Version {v}"),
                    (None, Some(dt), _, Lang::ZhCn) => format!("发布日期 {dt}"),
                    (None, Some(dt), _, Lang::ZhTw) => format!("發佈日期 {dt}"),
                    (None, Some(dt), _, Lang::En) => format!("Driver date {dt}"),
                    (None, None, _, _) => unreachable!(),
                };
                (Status::Pass, vec![headline])
            }
        };
        items.push(ReportItem {
            key: "driver",
            label: drv_label,
            status: drv_status,
            lines: drv_lines,
        });
    }

    // 2. D3D12 Shader Model, Mesh Shader, Binding Tier 3, Enhanced Barriers
    if !facts.gpu.d3d12_device_ok {
        let err_tag = facts
            .gpu
            .d3d12_error
            .as_deref()
            .unwrap_or("D3D12CreateDevice failed");
        let msg = if !facts.runtime.agility_core_present {
            match lang {
                Lang::ZhCn => format!(
                    "D3D12 设备创建未成功 ({err_tag}): 程序旁缺少 D3D12\\D3D12Core.dll (请从发布包 bin\\ 目录运行)"
                ),
                Lang::ZhTw => format!(
                    "D3D12 裝置建立未成功 ({err_tag}): 程式旁缺少 D3D12\\D3D12Core.dll (請從發佈包 bin\\ 目錄執行)"
                ),
                Lang::En => format!(
                    "D3D12 device creation failed ({err_tag}): D3D12\\D3D12Core.dll missing beside executable (run from bin\\)"
                ),
            }
        } else {
            match lang {
                Lang::ZhCn => format!("无法初始化 Direct3D 12 设备 ({err_tag})，请更新显卡驱动"),
                Lang::ZhTw => format!("無法初始化 Direct3D 12 裝置 ({err_tag})，請更新顯示卡驅動"),
                Lang::En => format!("Could not create Direct3D 12 device ({err_tag}); update GPU driver"),
            }
        };
        items.push(ReportItem {
            key: "d3d12 / sm",
            label: tr(lang, "着色器与特性", "著色器與特性", "d3d12 / sm").to_owned(),
            status: Status::Fail,
            lines: vec![msg],
        });
    } else {
        let sm_maj = (facts.gpu.shader_model >> 4) & 0xF;
        let sm_min = facts.gpu.shader_model & 0xF;
        let sm_ok = facts.gpu.shader_model >= 0x66;
        let mesh_ok = facts.gpu.mesh_shader_tier >= 10;
        let bind_ok = facts.gpu.resource_binding_tier >= 3;
        let eb_ok = facts.gpu.enhanced_barriers;

        let mark = |ok: bool| if ok { "√" } else { "✗" };
        let summary = format!(
            "SM {sm_maj}.{sm_min} {} · Mesh Shader {} · Binding Tier 3 {} · Enhanced Barriers {}",
            mark(sm_ok),
            mark(mesh_ok),
            mark(bind_ok),
            mark(eb_ok)
        );
        let mut d3d_lines = vec![summary];
        let d3d_status = if !sm_ok || !bind_ok {
            d3d_lines.push(
                tr(
                    lang,
                    "↳ 需要支持 Shader Model 6.6 与 Resource Binding Tier 3 的 Direct3D 12 显卡与驱动",
                    "↳ 需要支援 Shader Model 6.6 與 Resource Binding Tier 3 的 Direct3D 12 顯示卡與驅動",
                    "↳ Direct3D 12 GPU with Shader Model 6.6 and Resource Binding Tier 3 is required",
                )
                .to_owned(),
            );
            Status::Fail
        } else if !eb_ok || !mesh_ok {
            if !eb_ok {
                d3d_lines.push(
                    tr(
                        lang,
                        "↳ Enhanced Barriers 未启用: 请确保 bin\\D3D12\\D3D12Core.dll (Agility SDK 1.620+) 完整并更新显卡驱动/Windows",
                        "↳ Enhanced Barriers 未啟用: 請確保 bin\\D3D12\\D3D12Core.dll (Agility SDK 1.620+) 完整並更新顯示卡驅動/Windows",
                        "↳ Enhanced Barriers unavailable: ensure bundled Agility D3D12\\D3D12Core.dll is present and update GPU driver / Windows",
                    )
                    .to_owned(),
                );
            }
            if !mesh_ok {
                d3d_lines.push(
                    tr(
                        lang,
                        "↳ 当前显卡不支持硬件 Mesh Shader Tier 1 (世界材质几何可能缺失)",
                        "↳ 目前顯示卡不支援硬體 Mesh Shader Tier 1 (世界材質幾何可能缺失)",
                        "↳ Hardware Mesh Shader Tier 1 unsupported on this GPU",
                    )
                    .to_owned(),
                );
            }
            Status::Warn
        } else {
            Status::Pass
        };
        items.push(ReportItem {
            key: "d3d12 / sm",
            label: tr(lang, "着色器与特性", "著色器與特性", "d3d12 / sm").to_owned(),
            status: d3d_status,
            lines: d3d_lines,
        });

        // 3. Hardware Ray Tracing (DXR 1.1)
        let (rt_status, rt_line) = if facts.gpu.raytracing_tier >= 11 {
            (
                Status::Pass,
                tr(
                    lang,
                    "DXR 1.1 就绪 (支持 Series X 硬件光追全局光照与 F10 免重启热开关)",
                    "DXR 1.1 就緒 (支援 Series X 硬體光追全域光照與 F10 免重啟熱開關)",
                    "DXR 1.1 ready (Series X hardware RTGI & F10 live hot-toggle supported)",
                )
                .to_owned(),
            )
        } else {
            (
                Status::Warn,
                tr(
                    lang,
                    "不支持 DXR 1.1，请使用关闭光追模式 (-SeriesS 或在 F10 关闭光追)",
                    "不支援 DXR 1.1，請使用關閉光追模式 (-SeriesS 或在 F10 關閉光追)",
                    "DXR 1.1 unsupported; use ray-tracing off mode (-SeriesS or F10 Ray Tracing = Off)",
                )
                .to_owned(),
            )
        };
        items.push(ReportItem {
            key: "ray tracing",
            label: tr(lang, "硬件光追", "硬體光追", "ray tracing").to_owned(),
            status: rt_status,
            lines: vec![rt_line],
        });

        // 4. SIMD Wave Width & Kestrel-Next Translation Strategy
        let amd_arch = (facts.gpu.vendor_id == VENDOR_AMD)
            .then(|| AmdArch::from_device_id(facts.gpu.device_id))
            .flatten();
        let wave_range = if facts.gpu.wave_min == facts.gpu.wave_max {
            format!("Wave{}", facts.gpu.wave_max)
        } else {
            format!("Wave{}..Wave{}", facts.gpu.wave_min, facts.gpu.wave_max)
        };
        let wave_strategy = match (facts.gpu.vendor_id, amd_arch) {
            (VENDOR_AMD, Some(AmdArch::Rdna3 | AmdArch::Rdna4))
                if facts.gpu.wave_min <= 32 && facts.gpu.wave_max >= 64 =>
            {
                let arch_short = if amd_arch == Some(AmdArch::Rdna4) {
                    "AMD RDNA 4"
                } else {
                    "AMD RDNA 3"
                };
                match lang {
                    Lang::ZhCn => format!("{wave_range} → {arch_short}: Wave32/64 混合双波宽原生加速"),
                    Lang::ZhTw => format!("{wave_range} → {arch_short}: Wave32/64 混合雙波寬原生加速"),
                    Lang::En => format!("{wave_range} → {arch_short}: hybrid native Wave32/64 dual-wave active"),
                }
            }
            (VENDOR_AMD, _) if facts.gpu.wave_max >= 64 => match lang {
                Lang::ZhCn => format!("{wave_range} → AMD RDNA 2: 原生 Wave64 零拆分执行"),
                Lang::ZhTw => format!("{wave_range} → AMD RDNA 2: 原生 Wave64 零拆分執行"),
                Lang::En => format!("{wave_range} → AMD RDNA 2: native hardware Wave64 execution"),
            },
            (VENDOR_NVIDIA, _) => match lang {
                Lang::ZhCn => format!("{wave_range} → NVIDIA: Wave32 + LanePairs 阴影跨波配对加速"),
                Lang::ZhTw => format!("{wave_range} → NVIDIA: Wave32 + LanePairs 陰影跨波配對加速"),
                Lang::En => format!("{wave_range} → NVIDIA: Wave32 + LanePairs shadow pairing active"),
            },
            (VENDOR_INTEL, _) => match lang {
                Lang::ZhCn | Lang::ZhTw => format!("{wave_range} → Intel Xe 原生波宽映射"),
                Lang::En => format!("{wave_range} → Intel Xe native wave mapping"),
            },
            _ => wave_range,
        };
        let mut wave_lines = vec![wave_strategy];
        let mut wave_status = if facts.gpu.wave_ops && facts.gpu.wave_max >= 32 {
            Status::Pass
        } else {
            Status::Fail
        };
        if matches!(amd_arch, Some(AmdArch::Rdna3 | AmdArch::Rdna4)) && !facts.gpu.byte_offset_views
        {
            wave_status = Status::Warn;
            wave_lines.push(
                tr(
                    lang,
                    "↳ 当前 AMD 驱动较旧 (未开启 ByteOffsetViews): 建议升级至最新 AMD Adrenalin 驱动",
                    "↳ 目前 AMD 驅動較舊 (未開啟 ByteOffsetViews): 建議升級至最新 AMD Adrenalin 驅動",
                    "↳ Older AMD driver detected (no ByteOffsetViews): update AMD Software: Adrenalin Edition",
                )
                .to_owned(),
            );
        }
        items.push(ReportItem {
            key: "waves",
            label: tr(lang, "SIMD 波宽", "SIMD 波寬", "waves").to_owned(),
            status: wave_status,
            lines: wave_lines,
        });
    }

    // 5. VRAM Budget & 8 GB Guard
    let budget_gib = if facts.gpu.local_budget_bytes > 0 {
        facts.gpu.local_budget_bytes as f64 / GIB_F64
    } else {
        vram_gib
    };
    let usage_gib = facts.gpu.local_usage_bytes as f64 / GIB_F64;
    let vram_line = match lang {
        Lang::ZhCn => format!(
            "{budget_gib:.1} / {vram_gib:.1} GiB 本地显存预算 (当前系统占用 {usage_gib:.1} GiB)"
        ),
        Lang::ZhTw => format!(
            "{budget_gib:.1} / {vram_gib:.1} GiB 本機視訊記憶體預算 (目前系統佔用 {usage_gib:.1} GiB)"
        ),
        Lang::En => format!(
            "{budget_gib:.1} / {vram_gib:.1} GiB local VRAM budget ({usage_gib:.1} GiB currently in use)"
        ),
    };
    let mut vram_lines = vec![vram_line];
    let vram_status = if vram_gib < 6.0 {
        vram_lines.push(
            tr(
                lang,
                "↳ 独立显存不足 6 GiB: 可能触发显存溢出或严重卡顿",
                "↳ 獨立視訊記憶體不足 6 GiB: 可能觸發視訊記憶體溢位或嚴重卡頓",
                "↳ Under 6 GiB dedicated VRAM: may experience heavy paging or stutters",
            )
            .to_owned(),
        );
        Status::Warn
    } else {
        if vram_gib < 10.0 {
            vram_lines.push(
                tr(
                    lang,
                    "↳ 8G 显卡动态显存水位护航与小拷贝堆压缩已自动启用",
                    "↳ 8G 顯示卡動態視訊記憶體水位護航與小拷貝堆積壓縮已自動啟用",
                    "↳ 8 GB dynamic VRAM watermark guard & compact copy-heap protection auto-enabled",
                )
                .to_owned(),
            );
        }
        Status::Pass
    };
    items.push(ReportItem {
        key: "vram budget",
        label: tr(lang, "显存预算", "視訊記憶體預算", "vram budget").to_owned(),
        status: vram_status,
        lines: vram_lines,
    });

    // 6. NVIDIA Driver Shader Heap (`0x001ABC0F`) — shown ONLY when primary GPU is NVIDIA (`0x10DE`)
    if facts.gpu.vendor_id == VENDOR_NVIDIA {
        let (nv_status, nv_line) = match facts.gpu.nv_heap_mb.flatten() {
            Some(mb) if mb >= 1024 => {
                let msg = match lang {
                    Lang::ZhCn => format!("{mb} MiB (防 0x887A0005 驱动崩溃配置已就绪)"),
                    Lang::ZhTw => format!("{mb} MiB (防 0x887A0005 驅動崩潰設定已就緒)"),
                    Lang::En => format!("{mb} MiB (0x887A0005 Device Lost protection ready)"),
                };
                (Status::Pass, msg)
            }
            Some(mb) => {
                let msg = match lang {
                    Lang::ZhCn => format!(
                        "当前 {mb} MiB (偏小): 建议管理员运行 kestrel-next nv-profile --mb 2048"
                    ),
                    Lang::ZhTw => format!(
                        "目前 {mb} MiB (偏小): 建議系統管理員執行 kestrel-next nv-profile --mb 2048"
                    ),
                    Lang::En => format!(
                        "Currently {mb} MiB: run 'kestrel-next nv-profile --mb 2048' as Administrator"
                    ),
                };
                (Status::Warn, msg)
            }
            None => (
                Status::Warn,
                tr(
                    lang,
                    "默认 512 MiB: 建议管理员运行 kestrel-next nv-profile --mb 2048 防 0x887A0005 掉驱动",
                    "預設 512 MiB: 建議系統管理員執行 kestrel-next nv-profile --mb 2048 防 0x887A0005 掉驅動",
                    "Default 512 MiB: run 'kestrel-next nv-profile --mb 2048' as Administrator to prevent 0x887A0005",
                )
                .to_owned(),
            ),
        };
        items.push(ReportItem {
            key: "nv-heap",
            label: tr(lang, "NV 着色器堆", "NV 著色器堆積", "nv-heap").to_owned(),
            status: nv_status,
            lines: vec![nv_line],
        });
    }

    // 7. Hardware-Accelerated GPU Scheduling (HAGS)
    let (hags_status, hags_line) = match facts.gpu.hw_sch_mode {
        Some(2) => (
            Status::Pass,
            tr(
                lang,
                "硬件加速 GPU 调度 (HAGS) 已开启",
                "硬體加速 GPU 排程 (HAGS) 已開啟",
                "Hardware-Accelerated GPU Scheduling (HAGS) enabled",
            )
            .to_owned(),
        ),
        Some(1) => (
            Status::Warn,
            tr(
                lang,
                "HAGS 已关闭 (DLSS 帧生成需要开启 HAGS，FSR 帧生成不受影响)",
                "HAGS 已關閉 (DLSS 幀生成需要開啟 HAGS，FSR 幀生成不受影響)",
                "HAGS disabled (required for DLSS Frame Generation; FSR FG unaffected)",
            )
            .to_owned(),
        ),
        _ => (
            Status::Info,
            tr(
                lang,
                "系统驱动默认调度 (未显式设置 HwSchMode)",
                "系統驅動預設排程 (未顯式設定 HwSchMode)",
                "System / driver default scheduling (HwSchMode unset)",
            )
            .to_owned(),
        ),
    };
    items.push(ReportItem {
        key: "scheduling",
        label: tr(lang, "硬件加速调度", "硬體加速排程", "scheduling").to_owned(),
        status: hags_status,
        lines: vec![hags_line],
    });

    ReportBlock {
        index: 2,
        title: tr(
            lang,
            "显卡、D3D12 特性与驱动",
            "顯示卡、D3D12 特性與驅動",
            "GPU, Direct3D 12 Capabilities & Driver",
        )
        .to_owned(),
        items,
    }
}

fn build_block_displays(facts: &Facts, lang: Lang) -> ReportBlock {
    let mut items = Vec::new();
    if facts.displays.is_empty() {
        items.push(ReportItem {
            key: "display",
            label: tr(lang, "显示输出", "顯示輸出", "display").to_owned(),
            status: Status::Info,
            lines: vec![
                tr(
                    lang,
                    "未检测到直连桌面显示器 (无头环境或远程会话)",
                    "未偵測到直連桌面顯示器 (無頭環境或遠端工作階段)",
                    "No attached desktop monitor detected (headless or remote session)",
                )
                .to_owned(),
            ],
        });
    } else {
        for (i, d) in facts.displays.iter().enumerate() {
            let hz_str = if d.refresh_hz > 0 {
                format!(" @ {} Hz", d.refresh_hz)
            } else {
                String::new()
            };
            let main_line = format!(
                "{} · {} × {}{} · {}",
                d.name, d.width, d.height, hz_str, d.adapter_name
            );
            let (status, path_line) = if d.on_primary_gpu {
                (
                    Status::Pass,
                    tr(
                        lang,
                        "↳ 直连路径: 主渲染独显直连输出 (零跨卡拷贝延迟，支持 FreeSync / G-SYNC)",
                        "↳ 直連路徑: 主渲染獨顯直連輸出 (零跨卡拷貝延遲，支援 FreeSync / G-SYNC)",
                        "↳ Direct path: driven directly by primary dGPU (zero cross-GPU copy latency, VRR ready)",
                    )
                    .to_owned(),
                )
            } else if facts.power_audio.has_battery {
                (
                    Status::Info,
                    tr(
                        lang,
                        "↳ 当前桌面由核显输出 (笔记本全屏由 Optimus / CASO 接管；外接独显口可进一步降延迟)",
                        "↳ 目前桌面由內顯輸出 (筆電全螢幕由 Optimus / CASO 接管；外接獨顯埠可進一步降延遲)",
                        "↳ Driven by iGPU (Laptop Optimus / CASO active; external dGPU port lowers latency further)",
                    )
                    .to_owned(),
                )
            } else {
                (
                    Status::Warn,
                    tr(
                        lang,
                        "↳ 当前桌面由核显输出: 台式机请将显示器视频线插在独显接口，避免跨卡拷贝掉帧！",
                        "↳ 目前桌面由內顯輸出: 桌上型電腦請將螢幕視訊線插在獨顯連接埠，避免跨卡拷貝掉幀！",
                        "↳ Driven by iGPU/secondary adapter: on a desktop PC, plug your monitor cable into the discrete GPU!",
                    )
                    .to_owned(),
                )
            };
            let idx = i + 1;
            let label = match lang {
                Lang::ZhCn => format!("显示器 #{idx}"),
                Lang::ZhTw => format!("顯示器 #{idx}"),
                Lang::En => format!("display #{idx}"),
            };
            items.push(ReportItem {
                key: "display",
                label,
                status,
                lines: vec![main_line, path_line],
            });
        }
    }

    ReportBlock {
        index: 3,
        title: tr(
            lang,
            "显示器与独显直连路径",
            "顯示器與獨顯直連路徑",
            "Displays & Direct GPU Output Path",
        )
        .to_owned(),
        items,
    }
}

fn build_block_runtime(facts: &Facts, lang: Lang) -> ReportBlock {
    let mut items = Vec::with_capacity(3);

    // 1. Agility SDK & SM 6.6 Replacement Shaders
    let dxil_n = facts.runtime.shader_replace_dxil_count;
    let (ag_status, ag_lines) = match (facts.runtime.agility_core_present, dxil_n > 0) {
        (true, true) => {
            let line = match lang {
                Lang::ZhCn => format!(
                    "Agility D3D12Core.dll 就绪 · {dxil_n} 个 SM 6.6 替换着色器已加载"
                ),
                Lang::ZhTw => format!(
                    "Agility D3D12Core.dll 就緒 · {dxil_n} 個 SM 6.6 替換著色器已載入"
                ),
                Lang::En => format!(
                    "Agility D3D12Core.dll ready · {dxil_n} SM 6.6 replacement shaders ready"
                ),
            };
            (Status::Pass, vec![line])
        }
        (false, true) => {
            let line = match lang {
                Lang::ZhCn => format!(
                    "已找到 {dxil_n} 个替换着色器，但程序旁缺少 D3D12\\D3D12Core.dll (发布包需放置 Agility SDK)"
                ),
                Lang::ZhTw => format!(
                    "已找到 {dxil_n} 個替換著色器，但程式旁缺少 D3D12\\D3D12Core.dll (發佈包需放置 Agility SDK)"
                ),
                Lang::En => format!(
                    "{dxil_n} replacement shaders found, but D3D12\\D3D12Core.dll is missing beside executable"
                ),
            };
            (Status::Warn, vec![line])
        }
        (_, false) => {
            let line = tr(
                lang,
                "未找到 shader-replace 替换着色器 (.dxil): 请确认 bin\\shader-replace 目录完整",
                "未找到 shader-replace 替換著色器 (.dxil): 請確認 bin\\shader-replace 目錄完整",
                "No .dxil files found in shader-replace: ensure bin\\shader-replace is intact",
            )
            .to_owned();
            (Status::Warn, vec![line])
        }
    };
    items.push(ReportItem {
        key: "agility / shaders",
        label: tr(lang, "D3D12 与替换", "D3D12 與替換", "agility / shaders").to_owned(),
        status: ag_status,
        lines: ag_lines,
    });

    // 2. Upscalers, Frame Generation & Low-Latency Libraries
    let flag = |ok: bool| if ok { "√" } else { "-" };
    let up_line = match lang {
        Lang::ZhCn => format!(
            "FSR 超分 {} · FSR 帧生成 {} · Anti-Lag {} · DLSS 超分 {} · DLSS 帧生成 {} · XeSS {}",
            flag(facts.runtime.fsr_upscaler),
            flag(facts.runtime.fsr_fg),
            flag(facts.runtime.amd_antilag),
            flag(facts.runtime.dlss_upscaler),
            flag(facts.runtime.dlss_fg),
            flag(facts.runtime.xess_upscaler),
        ),
        Lang::ZhTw => format!(
            "FSR 超分 {} · FSR 幀生成 {} · Anti-Lag {} · DLSS 超分 {} · DLSS 幀生成 {} · XeSS {}",
            flag(facts.runtime.fsr_upscaler),
            flag(facts.runtime.fsr_fg),
            flag(facts.runtime.amd_antilag),
            flag(facts.runtime.dlss_upscaler),
            flag(facts.runtime.dlss_fg),
            flag(facts.runtime.xess_upscaler),
        ),
        Lang::En => format!(
            "FSR SR {} · FSR FG {} · Anti-Lag {} · DLSS SR {} · DLSS FG {} · XeSS {}",
            flag(facts.runtime.fsr_upscaler),
            flag(facts.runtime.fsr_fg),
            flag(facts.runtime.amd_antilag),
            flag(facts.runtime.dlss_upscaler),
            flag(facts.runtime.dlss_fg),
            flag(facts.runtime.xess_upscaler),
        ),
    };
    let any_upscaler =
        facts.runtime.fsr_upscaler || facts.runtime.dlss_upscaler || facts.runtime.xess_upscaler;
    let up_status = if any_upscaler {
        Status::Pass
    } else {
        Status::Info
    };
    items.push(ReportItem {
        key: "upscalers",
        label: tr(lang, "超分与延迟库", "超分與延遲庫", "upscalers").to_owned(),
        status: up_status,
        lines: vec![up_line],
    });

    // 3. OpenXR PCVR Suite
    let rt_desc = match &facts.runtime.openxr_active_runtime_name {
        Some(name) => match lang {
            Lang::ZhCn => format!("活动 PCVR 运行时: {name}"),
            Lang::ZhTw => format!("使用中 PCVR 執行階段: {name}"),
            Lang::En => format!("Active PCVR runtime: {name}"),
        },
        None => tr(
            lang,
            "未检测到活动头显运行时 (2D 模式零开销)",
            "未偵測到使用中頭顯執行階段 (2D 模式零開銷)",
            "No active headset runtime detected (zero overhead in 2D mode)",
        )
        .to_owned(),
    };
    let (vr_status, vr_line) = if facts.runtime.openxr_loader_present {
        let prefix = tr(
            lang,
            "openxr_loader.dll 已就绪",
            "openxr_loader.dll 已就緒",
            "openxr_loader.dll ready",
        );
        (Status::Pass, format!("{prefix} · {rt_desc}"))
    } else {
        let prefix = tr(
            lang,
            "未放置 openxr_loader.dll (2D 模式无需此项)",
            "未放置 openxr_loader.dll (2D 模式無需此項)",
            "openxr_loader.dll not bundled (not needed for 2D play)",
        );
        (Status::Info, format!("{prefix} · {rt_desc}"))
    };
    items.push(ReportItem {
        key: "openxr vr",
        label: tr(lang, "OpenXR VR 套件", "OpenXR VR 套件", "openxr vr").to_owned(),
        status: vr_status,
        lines: vec![vr_line],
    });

    ReportBlock {
        index: 4,
        title: tr(
            lang,
            "运行库、超分插帧与 OpenXR VR",
            "執行庫、超分插幀與 OpenXR VR",
            "Runtime, Upscalers & OpenXR PCVR",
        )
        .to_owned(),
        items,
    }
}

fn build_block_game(facts: &Facts, lang: Lang) -> ReportBlock {
    let mut items = Vec::with_capacity(2);

    match &facts.game.resolved_dir {
        None => {
            items.push(ReportItem {
                key: "game dir",
                label: tr(lang, "游戏目录", "遊戲目錄", "game dir").to_owned(),
                status: Status::Warn,
                lines: vec![
                    tr(
                        lang,
                        "尚未配置游戏目录 (首次运行启动器将弹窗选择，或设置 KN_GAME_DIR / game_dir.txt)",
                        "尚未設定遊戲目錄 (首次執行啟動器將彈窗選擇，或設定 KN_GAME_DIR / game_dir.txt)",
                        "Game folder not configured yet (picked on first launch, or set KN_GAME_DIR / game_dir.txt)",
                    )
                    .to_owned(),
                ],
            });
        }
        Some(dir) if !facts.game.dir_exists => {
            let msg = match lang {
                Lang::ZhCn => format!("{dir} (目录不存在，请检查路径或重新选择游戏目录)"),
                Lang::ZhTw => format!("{dir} (目錄不存在，請檢查路徑或重新選擇遊戲目錄)"),
                Lang::En => format!("{dir} (directory does not exist; verify KN_GAME_DIR or game_dir.txt)"),
            };
            items.push(ReportItem {
                key: "game dir",
                label: tr(lang, "游戏目录", "遊戲目錄", "game dir").to_owned(),
                status: Status::Fail,
                lines: vec![msg],
            });
        }
        Some(dir) => {
            let ro_note = tr(
                lang,
                "↳ 只读保护: 绝不向游戏目录写入或修改任何文件",
                "↳ 唯讀保護: 絕不向遊戲目錄寫入或修改任何檔案",
                "↳ Read-only protected: zero bytes are ever written to the game directory",
            )
            .to_owned();
            items.push(ReportItem {
                key: "game dir",
                label: tr(lang, "游戏目录", "遊戲目錄", "game dir").to_owned(),
                status: Status::Pass,
                lines: vec![dir.clone(), ro_note],
            });

            let ver = facts.game.version.as_deref().unwrap_or("unknown");
            let tid = facts.game.title_id.as_deref().unwrap_or("--------");
            let exe_mib = facts.game.exe_size_bytes >> 20;

            let (img_status, img_line) = if facts.game.exe_found && facts.game.exe_pe64_valid {
                let line = match lang {
                    Lang::ZhCn => format!(
                        "受支持的 Xbox Series 游戏镜像 · 版本 {ver} · TitleId {tid} · 主程序 PE64 ({exe_mib} MiB) 就绪"
                    ),
                    Lang::ZhTw => format!(
                        "受支援的 Xbox Series 遊戲映像檔 · 版本 {ver} · TitleId {tid} · 主程式 PE64 ({exe_mib} MiB) 就緒"
                    ),
                    Lang::En => format!(
                        "Supported Xbox Series title · Version {ver} · TitleId {tid} · Main PE64 ({exe_mib} MiB) ready"
                    ),
                };
                (Status::Pass, line)
            } else if facts.game.exe_found {
                (
                    Status::Fail,
                    tr(
                        lang,
                        "找到主程序文件，但不是有效的 64 位 Xbox Series PE 镜像",
                        "找到主程式檔案，但不是有效的 64 位元 Xbox Series PE 映像檔",
                        "Main executable found, but header is not a valid 64-bit PE image",
                    )
                    .to_owned(),
                )
            } else {
                (
                    Status::Fail,
                    tr(
                        lang,
                        "游戏目录内未找到 MicrosoftGame.Config 对应的主程序 (.exe)",
                        "遊戲目錄內未找到 MicrosoftGame.Config 對應的主程式 (.exe)",
                        "Could not find main title executable (.exe) inside game directory",
                    )
                    .to_owned(),
                )
            };
            items.push(ReportItem {
                key: "title image",
                label: tr(lang, "镜像与热点钩子", "映像檔與熱點掛鉤", "title image").to_owned(),
                status: img_status,
                lines: vec![img_line],
            });
        }
    }

    ReportBlock {
        index: 5,
        title: tr(
            lang,
            "游戏目录与镜像校验",
            "遊戲目錄與映像檔校驗",
            "Game Directory & kn-recomp Readiness",
        )
        .to_owned(),
        items,
    }
}

fn build_block_cache(facts: &Facts, lang: Lang) -> ReportBlock {
    let mut items = Vec::with_capacity(3);

    // 1. Cache & Saves Directory Isolation
    let mut dir_lines = vec![
        format!("cache: {}", facts.cache.cache_dir),
        format!("data : {}", facts.cache.data_dir),
    ];
    let dir_status = if !facts.cache.outside_repo || !facts.cache.outside_game_dir {
        dir_lines.push(
            tr(
                lang,
                "↳ 路径违规: 缓存与存档目录必须位于游戏目录与源码仓库之外！",
                "↳ 路徑違規: 快取與存檔目錄必須位於遊戲目錄與原始碼儲存庫之外！",
                "↳ Policy error: cache and data directories must reside outside the game folder and repository!",
            )
            .to_owned(),
        );
        Status::Fail
    } else if !facts.cache.writable_check_ok || !facts.cache.data_separate_from_cache {
        dir_lines.push(
            tr(
                lang,
                "↳ 请确保缓存/存档目录可写，且 data 存档目录不位于 cache 缓存目录内部",
                "↳ 請確保快取/存檔目錄可寫，且 data 存檔目錄不位於 cache 快取目錄內部",
                "↳ Ensure cache and data directories are writable and data is not nested inside cache",
            )
            .to_owned(),
        );
        Status::Warn
    } else {
        dir_lines.push(
            tr(
                lang,
                "↳ 存档与缓存隔离正常 (独立于游戏镜像目录)",
                "↳ 存檔與快取隔離正常 (獨立於遊戲映像檔目錄)",
                "↳ Cache & save storage cleanly isolated from game folder",
            )
            .to_owned(),
        );
        Status::Pass
    };
    items.push(ReportItem {
        key: "cache / data",
        label: tr(lang, "缓存与存档", "快取與存檔", "cache / data").to_owned(),
        status: dir_status,
        lines: dir_lines,
    });

    // 2. Warm Pipeline & Shader Cache
    let warm_total = facts.cache.drawn_pipelines_count + facts.cache.dispatched_pipelines_count;
    let (pso_status, pso_line) = if warm_total > 0 {
        let drawn = facts.cache.drawn_pipelines_count;
        let disp = facts.cache.dispatched_pipelines_count;
        let line = match lang {
            Lang::ZhCn => format!(
                "已记录 {drawn} 条图形热管线 + {disp} 条计算管线 (秒进热启动已就绪)"
            ),
            Lang::ZhTw => format!(
                "已記錄 {drawn} 條圖形熱管線 + {disp} 條計算管線 (秒進熱啟動已就緒)"
            ),
            Lang::En => format!(
                "{drawn} drawn graphics + {disp} compute warm pipelines recorded (fast warm start ready)"
            ),
        };
        (Status::Pass, line)
    } else if facts.cache.shader_blob_count > 0 {
        let blobs = facts.cache.shader_blob_count;
        let line = match lang {
            Lang::ZhCn => format!("已缓存 {blobs} 个着色器/管线文件 (首次进入场景后自动记录热管线列表)"),
            Lang::ZhTw => format!("已快取 {blobs} 個著色器/管線檔案 (首次進入場景後自動記錄熱管線清單)"),
            Lang::En => format!("{blobs} cached shader/pipeline file(s) present"),
        };
        (Status::Pass, line)
    } else {
        (
            Status::Info,
            tr(
                lang,
                "首次冷启动将自动建立着色器与热管线缓存",
                "首次冷啟動將自動建立著色器與熱管線快取",
                "First cold launch will build shader and warm pipeline caches automatically",
            )
            .to_owned(),
        )
    };
    items.push(ReportItem {
        key: "pso cache",
        label: tr(lang, "热管线缓存", "熱管線快取", "pso cache").to_owned(),
        status: pso_status,
        lines: vec![pso_line],
    });

    // 3. Built-in BCPack Streaming Texture Decoder Tables
    let (bc_status, bc_line) = if facts.cache.bcpack_tables_ok {
        (
            Status::Pass,
            tr(
                lang,
                "内置流式纹理解码表已就绪 (BCPack BC1-BC7 · 128 rANS 模型校验通过)",
                "內建串流紋理解碼表已就緒 (BCPack BC1-BC7 · 128 rANS 模型校驗通過)",
                "Built-in BCPack streaming texture decoder tables verified (BC1-BC7 · 128 rANS models)",
            )
            .to_owned(),
        )
    } else {
        (
            Status::Fail,
            tr(
                lang,
                "内置流式纹理解码表校验失败",
                "內建串流紋理解碼表校驗失敗",
                "Built-in BCPack streaming texture decoder table check failed",
            )
            .to_owned(),
        )
    };
    items.push(ReportItem {
        key: "bcpack",
        label: tr(lang, "流式纹理解码", "串流紋理解碼", "bcpack").to_owned(),
        status: bc_status,
        lines: vec![bc_line],
    });

    ReportBlock {
        index: 6,
        title: tr(
            lang,
            "缓存、存档目录与流式解码",
            "快取、存檔目錄與串流解碼",
            "Cache, Saves & Streaming Decoder",
        )
        .to_owned(),
        items,
    }
}

// ---------------------------------------------------------------------------
// Box Renderer, Plain Renderer & JSON Renderer
// ---------------------------------------------------------------------------

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_DIM: &str = "\x1b[90m";
const ANSI_BOLD_CYAN: &str = "\x1b[1;36m";
const ANSI_BOLD_WHITE: &str = "\x1b[1;97m";
const ANSI_GREEN: &str = "\x1b[1;32m";
const ANSI_YELLOW: &str = "\x1b[1;33m";
const ANSI_RED: &str = "\x1b[1;31m";
const ANSI_CYAN: &str = "\x1b[36m";

fn status_ansi(status: Status) -> &'static str {
    match status {
        Status::Pass => ANSI_GREEN,
        Status::Info => ANSI_CYAN,
        Status::Warn => ANSI_YELLOW,
        Status::Fail => ANSI_RED,
    }
}

fn should_use_ansi_color() -> bool {
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if std::env::var("TERM").is_ok_and(|t| t.eq_ignore_ascii_case("dumb")) {
        return false;
    }
    if !io::stdout().is_terminal() {
        return false;
    }
    enable_windows_ansi()
}

#[cfg(windows)]
fn enable_windows_ansi() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    // SAFETY: Queries `GetStdHandle` + `GetConsoleMode` and enables VT processing on stdout console handle.
    unsafe {
        let k32 = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
        if k32.is_null() {
            return false;
        }
        let (Some(get_std), Some(get_mode), Some(set_mode)) = (
            GetProcAddress(k32, c"GetStdHandle".as_ptr().cast()),
            GetProcAddress(k32, c"GetConsoleMode".as_ptr().cast()),
            GetProcAddress(k32, c"SetConsoleMode".as_ptr().cast()),
        ) else {
            return false;
        };
        let get_std: unsafe extern "system" fn(u32) -> *mut std::ffi::c_void =
            std::mem::transmute(get_std);
        let get_mode: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32) -> i32 =
            std::mem::transmute(get_mode);
        let set_mode: unsafe extern "system" fn(*mut std::ffi::c_void, u32) -> i32 =
            std::mem::transmute(set_mode);

        let handle = get_std(STD_OUTPUT_HANDLE);
        if handle.is_null() || handle as isize == -1 {
            return false;
        }
        let mut mode = 0u32;
        if get_mode(handle, &mut mode) == 0 {
            return std::env::var_os("WT_SESSION").is_some();
        }
        if (mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0 {
            return true;
        }
        set_mode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_windows_ansi() -> bool {
    true
}

/// Wraps `text` so every returned line has `display_width(line) <= max_width`.
pub fn wrap_display_width(text: &str, max_width: usize) -> Vec<String> {
    let cap = max_width.max(16);
    if display_width(text) <= cap {
        return vec![text.to_owned()];
    }

    let mut out = Vec::new();
    let mut remaining = text;
    let mut first = true;

    while !remaining.is_empty() {
        let prefix = if first { "" } else { "  " };
        let budget = cap.saturating_sub(prefix.len()).max(8);
        if display_width(remaining) <= budget {
            out.push(format!("{prefix}{remaining}"));
            break;
        }

        let mut width = 0usize;
        let mut cut_byte = 0usize;
        let mut last_break_byte: Option<usize> = None;

        for (idx, ch) in remaining.char_indices() {
            let cw = kn_core::i18n::char_width(ch);
            if width + cw > budget {
                break;
            }
            width += cw;
            let after = idx + ch.len_utf8();
            cut_byte = after;
            if matches!(ch, ' ' | '/' | '\\') && width >= budget / 2 {
                last_break_byte = Some(after);
            }
        }

        let split_at = last_break_byte.unwrap_or(cut_byte).max(
            remaining
                .chars()
                .next()
                .map_or(0, char::len_utf8),
        );
        let piece = remaining[..split_at].trim_end();
        out.push(format!("{prefix}{piece}"));
        remaining = remaining[split_at..].trim_start();
        first = false;
    }
    out
}

fn pad_cell(raw: &str, width: usize, color_prefix: Option<&str>) -> String {
    let w = display_width(raw);
    let pad = width.saturating_sub(w);
    let mut s = String::with_capacity(raw.len() + pad + 16);
    if let Some(c) = color_prefix {
        s.push_str(c);
        s.push_str(raw);
        s.push_str(ANSI_RESET);
    } else {
        s.push_str(raw);
    }
    for _ in 0..pad {
        s.push(' ');
    }
    s
}

/// Renders the rounded Unicode box report (`╭───┬───┬───╯`) with CJK-exact column alignment.
pub fn render_box(report: &Report, color: bool) -> String {
    const WRAP_VAL_MAX: usize = 78;
    const MIN_KEY_TEXT: usize = 12;
    const MIN_VAL_TEXT: usize = 60;

    let total_blocks = report.blocks.len();
    let key_text_w = report
        .blocks
        .iter()
        .flat_map(|b| b.items.iter())
        .map(|it| display_width(&it.label))
        .max()
        .unwrap_or(MIN_KEY_TEXT)
        .max(MIN_KEY_TEXT);

    // Pre-wrap every item value line to at most `WRAP_VAL_MAX` display columns.
    let wrapped_blocks: Vec<(String, Vec<(&ReportItem, Vec<String>)>)> = report
        .blocks
        .iter()
        .map(|b| {
            let sec_title = format!("[{}/{}] {}", b.index, total_blocks, b.title);
            let rows = b
                .items
                .iter()
                .map(|it| {
                    let mut lines = Vec::new();
                    for l in &it.lines {
                        lines.extend(wrap_display_width(l, WRAP_VAL_MAX));
                    }
                    if lines.is_empty() {
                        lines.push(String::new());
                    }
                    (it, lines)
                })
                .collect::<Vec<_>>();
            (sec_title, rows)
        })
        .collect();

    let mut max_val_text_w = wrapped_blocks
        .iter()
        .flat_map(|(_, rows)| rows.iter().flat_map(|(_, lines)| lines.iter()))
        .map(|l| display_width(l))
        .max()
        .unwrap_or(MIN_VAL_TEXT)
        .max(MIN_VAL_TEXT);

    // Column inner widths (including 1 space padding on left and right of each cell):
    // col1 = 3 (` √ `), col2 = key_text_w + 2, col3 = val_text_w + 2.
    // Total inner width across 1-column spans = col1 + 1 + col2 + 1 + col3 = key_text_w + val_text_w + 9.
    let col1_w = 3usize;
    let col2_w = key_text_w + 2;

    // Ensure 1-column header/section/summary lines also fit inside `total_inner_w - 4` (or wrap summary).
    let min_for_titles = wrapped_blocks
        .iter()
        .map(|(sec, _)| display_width(sec) + 4)
        .chain(std::iter::once(display_width(&report.header) + 4))
        .max()
        .unwrap_or(0);
    if col1_w + 1 + col2_w + 1 + (max_val_text_w + 2) < min_for_titles {
        max_val_text_w = min_for_titles - (col1_w + 1 + col2_w + 1) - 2;
    }

    let col3_w = max_val_text_w + 2;
    let total_inner_w = col1_w + 1 + col2_w + 1 + col3_w;
    let single_text_w = total_inner_w - 4;
    let summary_lines = wrap_display_width(&report.summary_line, single_text_w);

    let border = |s: &str| -> String {
        if color {
            format!("{ANSI_DIM}{s}{ANSI_RESET}")
        } else {
            s.to_owned()
        }
    };
    let vbar = border("│");

    let horiz = |ch: char, n: usize| -> String { std::iter::repeat_n(ch, n).collect() };

    let top_border = border(&format!("╭{}╮", horiz('─', total_inner_w)));
    let single_div = border(&format!("├{}┤", horiz('─', total_inner_w)));
    let table_open = border(&format!(
        "├{}┬{}┬{}┤",
        horiz('─', col1_w),
        horiz('─', col2_w),
        horiz('─', col3_w)
    ));
    let table_close = border(&format!(
        "├{}┴{}┴{}┤",
        horiz('─', col1_w),
        horiz('─', col2_w),
        horiz('─', col3_w)
    ));
    let bottom_border = border(&format!("╰{}╯", horiz('─', total_inner_w)));

    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "{top_border}");
    let _ = writeln!(
        out,
        "{vbar}  {}  {vbar}",
        pad_cell(
            &report.header,
            single_text_w,
            color.then_some(ANSI_BOLD_CYAN)
        )
    );

    for (bi, (sec_title, rows)) in wrapped_blocks.iter().enumerate() {
        if bi == 0 {
            let _ = writeln!(out, "{single_div}");
        } else {
            let _ = writeln!(out, "{table_close}");
        }
        let _ = writeln!(
            out,
            "{vbar}  {}  {vbar}",
            pad_cell(sec_title, single_text_w, color.then_some(ANSI_BOLD_WHITE))
        );
        let _ = writeln!(out, "{table_open}");

        for (item, lines) in rows {
            for (li, line_text) in lines.iter().enumerate() {
                let sym_cell = if li == 0 {
                    pad_cell(
                        item.status.symbol(),
                        1,
                        color.then_some(status_ansi(item.status)),
                    )
                } else {
                    " ".to_owned()
                };
                let key_cell = if li == 0 {
                    pad_cell(&item.label, key_text_w, None)
                } else {
                    pad_cell("", key_text_w, None)
                };
                let val_color = if !color {
                    None
                } else if matches!(item.status, Status::Warn | Status::Fail) {
                    Some(status_ansi(item.status))
                } else if li > 0 {
                    Some(ANSI_CYAN)
                } else {
                    None
                };
                let val_cell = pad_cell(line_text, max_val_text_w, val_color);
                let _ = writeln!(
                    out,
                    "{vbar} {sym_cell} {vbar} {key_cell} {vbar} {val_cell} {vbar}"
                );
            }
        }
    }

    let _ = writeln!(out, "{table_close}");
    for sline in &summary_lines {
        let _ = writeln!(
            out,
            "{vbar}  {}  {vbar}",
            pad_cell(
                sline,
                single_text_w,
                color.then_some(status_ansi(report.summary_status))
            )
        );
    }
    let _ = writeln!(out, "{bottom_border}");
    out
}

/// Renders plain unboxed monochrome lines (`--plain`).
pub fn render_plain(report: &Report, lang: Lang) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "{}", report.header);
    let total = report.blocks.len();
    let key_w = report
        .blocks
        .iter()
        .flat_map(|b| b.items.iter())
        .map(|it| display_width(&it.label))
        .max()
        .unwrap_or(12)
        .max(12);

    for b in &report.blocks {
        let _ = writeln!(out);
        let _ = writeln!(out, "[{}/{}] {}", b.index, total, b.title);
        for item in &b.items {
            let badge = item.status.plain_badge(lang);
            let badge_w = display_width(badge);
            let label_padded = pad_cell(&item.label, key_w, None);
            for (li, line) in item.lines.iter().enumerate() {
                if li == 0 {
                    let _ = writeln!(out, "  {badge} {label_padded} : {line}");
                } else {
                    let indent = " ".repeat(2 + badge_w + 1 + key_w + 3);
                    let _ = writeln!(out, "{indent}{line}");
                }
            }
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "{}", report.summary_line);
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt_str(opt: Option<&str>) -> String {
    match opt {
        Some(s) => json_escape(s),
        None => "null".to_owned(),
    }
}

/// Renders machine-readable JSON (`--json`) without extra external crate dependencies.
pub fn render_json(facts: &Facts, report: &Report, lang: Lang) -> String {
    let console = if facts.console_series_s {
        "series-s"
    } else {
        "series-x"
    };
    let ready = report.failures == 0;
    let mut s = String::with_capacity(4096);
    s.push_str("{\n");
    let _ = writeln!(s, "  \"version\": {},", json_escape(&facts.version));
    let _ = writeln!(s, "  \"language\": {},", json_escape(lang.tag()));
    let _ = writeln!(s, "  \"console\": {},", json_escape(console));
    let _ = writeln!(s, "  \"elapsed_ms\": {},", facts.elapsed_ms);
    s.push_str("  \"summary\": {\n");
    let _ = writeln!(s, "    \"ready\": {ready},");
    let _ = writeln!(
        s,
        "    \"status\": {},",
        json_escape(report.summary_status.json_name())
    );
    let _ = writeln!(s, "    \"failures\": {},", report.failures);
    let _ = writeln!(s, "    \"warnings\": {},", report.warnings);
    let _ = writeln!(s, "    \"headline\": {}", json_escape(&report.summary_line));
    s.push_str("  },\n");

    s.push_str("  \"facts\": {\n");
    let _ = writeln!(
        s,
        "    \"windows\": {{ \"product\": {}, \"display_version\": {}, \"build\": {}, \"ubr\": {} }},",
        json_escape(&facts.os.product_name),
        json_escape(&facts.os.display_version),
        facts.os.build,
        facts.os.ubr
    );
    let _ = writeln!(
        s,
        "    \"cpu\": {{ \"brand\": {}, \"physical_cores\": {}, \"logical_threads\": {}, \"l3_domains\": {}, \"avx512\": {}, \"x86_64_v3_ok\": {}, \"amd_console_isa\": {} }},",
        json_escape(&facts.cpu.brand),
        facts.cpu.physical_cores,
        facts.cpu.logical_threads,
        facts.cpu.l3_domains,
        facts.cpu.avx512,
        facts.cpu.missing_v3.is_empty(),
        facts.cpu.clzero && facts.cpu.mwaitx && facts.cpu.sse4a
    );
    let _ = writeln!(
        s,
        "    \"memory\": {{ \"total_phys_bytes\": {}, \"avail_phys_bytes\": {}, \"total_commit_bytes\": {}, \"avail_commit_bytes\": {}, \"populated_dimms\": {}, \"total_dimm_slots\": {}, \"configured_mts\": {}, \"rated_mts\": {} }},",
        facts.memory.total_phys_bytes,
        facts.memory.avail_phys_bytes,
        facts.memory.total_commit_bytes,
        facts.memory.avail_commit_bytes,
        facts.memory.populated_dimms,
        facts.memory.total_dimm_slots,
        facts.memory.configured_mts.map_or_else(|| "null".to_owned(), |v| v.to_string()),
        facts.memory.rated_mts.map_or_else(|| "null".to_owned(), |v| v.to_string())
    );
    let gpu_driver_date = facts
        .gpu
        .driver_date
        .map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"));
    let _ = writeln!(
        s,
        "    \"gpu\": {{ \"found\": {}, \"name\": {}, \"vendor_id\": {}, \"device_id\": {}, \"dedicated_vram_bytes\": {}, \"local_budget_bytes\": {}, \"driver_version\": {}, \"driver_date\": {}, \"driver_age_days\": {}, \"d3d12_ok\": {}, \"shader_model\": {}, \"mesh_shader_tier\": {}, \"resource_binding_tier\": {}, \"enhanced_barriers\": {}, \"raytracing_tier\": {}, \"wave_min\": {}, \"wave_max\": {}, \"nv_heap_mb\": {}, \"hw_sch_mode\": {} }},",
        facts.gpu.found,
        json_escape(&facts.gpu.name),
        facts.gpu.vendor_id,
        facts.gpu.device_id,
        facts.gpu.dedicated_vram_bytes,
        facts.gpu.local_budget_bytes,
        json_opt_str(facts.gpu.driver_version.as_deref()),
        json_opt_str(gpu_driver_date.as_deref()),
        facts.gpu.driver_age_days.map_or_else(|| "null".to_owned(), |v| v.to_string()),
        facts.gpu.d3d12_device_ok,
        facts.gpu.shader_model,
        facts.gpu.mesh_shader_tier,
        facts.gpu.resource_binding_tier,
        facts.gpu.enhanced_barriers,
        facts.gpu.raytracing_tier,
        facts.gpu.wave_min,
        facts.gpu.wave_max,
        facts.gpu.nv_heap_mb.flatten().map_or_else(|| "null".to_owned(), |v| v.to_string()),
        facts.gpu.hw_sch_mode.map_or_else(|| "null".to_owned(), |v| v.to_string())
    );
    let _ = writeln!(
        s,
        "    \"runtime\": {{ \"agility_core\": {}, \"agility_sdk_layers\": {}, \"shader_replace_dir\": {}, \"shader_replace_dxil_count\": {}, \"fsr_upscaler\": {}, \"fsr_fg\": {}, \"dlss_upscaler\": {}, \"dlss_fg\": {}, \"xess_upscaler\": {}, \"openxr_loader\": {}, \"openxr_active_runtime\": {}, \"openxr_active_runtime_json\": {} }},",
        facts.runtime.agility_core_present,
        facts.runtime.agility_sdk_layers_present,
        json_opt_str(facts.runtime.shader_replace_dir.as_deref()),
        facts.runtime.shader_replace_dxil_count,
        facts.runtime.fsr_upscaler,
        facts.runtime.fsr_fg,
        facts.runtime.dlss_upscaler,
        facts.runtime.dlss_fg,
        facts.runtime.xess_upscaler,
        facts.runtime.openxr_loader_present,
        json_opt_str(facts.runtime.openxr_active_runtime_name.as_deref()),
        json_opt_str(facts.runtime.openxr_active_runtime_json.as_deref())
    );
    let _ = writeln!(
        s,
        "    \"game\": {{ \"explicit_cli_path\": {}, \"resolved_dir\": {}, \"dir_exists\": {}, \"manifest_found\": {}, \"title_id\": {}, \"version\": {}, \"exe_pe64_valid\": {}, \"exe_size_bytes\": {} }},",
        facts.game.explicit_cli_path,
        json_opt_str(facts.game.resolved_dir.as_deref()),
        facts.game.dir_exists,
        facts.game.manifest_found,
        json_opt_str(facts.game.title_id.as_deref()),
        json_opt_str(facts.game.version.as_deref()),
        facts.game.exe_pe64_valid,
        facts.game.exe_size_bytes
    );
    let _ = writeln!(
        s,
        "    \"cache\": {{ \"cache_dir\": {}, \"data_dir\": {}, \"drawn_pipelines_count\": {}, \"dispatched_pipelines_count\": {}, \"bcpack_tables_ok\": {} }}",
        json_escape(&facts.cache.cache_dir),
        json_escape(&facts.cache.data_dir),
        facts.cache.drawn_pipelines_count,
        facts.cache.dispatched_pipelines_count,
        facts.cache.bcpack_tables_ok
    );
    s.push_str("  },\n");

    s.push_str("  \"blocks\": [\n");
    for (bi, b) in report.blocks.iter().enumerate() {
        s.push_str("    {\n");
        let _ = writeln!(s, "      \"index\": {},", b.index);
        let _ = writeln!(s, "      \"title\": {},", json_escape(&b.title));
        s.push_str("      \"items\": [\n");
        for (ii, it) in b.items.iter().enumerate() {
            let lines_json: Vec<String> = it.lines.iter().map(|l| json_escape(l)).collect();
            let comma = if ii + 1 < b.items.len() { "," } else { "" };
            let _ = writeln!(
                s,
                "        {{ \"key\": {}, \"label\": {}, \"status\": {}, \"lines\": [{}] }}{comma}",
                json_escape(it.key),
                json_escape(&it.label),
                json_escape(it.status.json_name()),
                lines_json.join(", ")
            );
        }
        s.push_str("      ]\n");
        let bcomma = if bi + 1 < report.blocks.len() { "," } else { "" };
        let _ = writeln!(s, "    }}{bcomma}");
    }
    s.push_str("  ]\n}");
    s
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_ansi(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut chars = input.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                let _ = chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    fn assert_box_geometry_aligned(rendered: &str, context: &str) {
        let clean = strip_ansi(rendered);
        let lines: Vec<&str> = clean.lines().collect();
        assert!(lines.len() >= 20, "{context}: expected multi-block box");

        let expected_w = display_width(lines[0]);
        assert!(
            lines[0].starts_with('╭') && lines[0].ends_with('╮'),
            "{context}: top rounded border missing: {}",
            lines[0]
        );
        let last = *lines.last().unwrap();
        assert!(
            last.starts_with('╰') && last.ends_with('╯'),
            "{context}: bottom rounded border missing: {last}"
        );

        let mut table_pipe_positions: Option<Vec<usize>> = None;
        for (idx, line) in lines.iter().enumerate() {
            let w = display_width(line);
            assert_eq!(
                w, expected_w,
                "{context}: line {} display_width {} != {}: {:?}",
                idx + 1,
                w,
                expected_w,
                line
            );

            // Every 3-column table row (`│ ... │ ... │ ... │`) must put `│` at identical display columns!
            let pipe_cols: Vec<usize> = {
                let mut cols = Vec::new();
                let mut col = 0usize;
                for ch in line.chars() {
                    if ch == '│' {
                        cols.push(col);
                    }
                    col += kn_core::i18n::char_width(ch);
                }
                cols
            };
            if pipe_cols.len() == 4 {
                if let Some(ref expected_cols) = table_pipe_positions {
                    assert_eq!(
                        &pipe_cols, expected_cols,
                        "{context}: misaligned table column pipes on line {}: {:?}",
                        idx + 1,
                        line
                    );
                } else {
                    table_pipe_positions = Some(pipe_cols);
                }
            }
        }
        assert!(
            table_pipe_positions.is_some(),
            "{context}: expected 3-column table rows"
        );
    }

    fn sample_high_end_amd_facts() -> Facts {
        Facts {
            version: "0.11.0".to_owned(),
            console_series_s: false,
            elapsed_ms: 19,
            os: OsFacts {
                product_name: "Windows 11 Pro".to_owned(),
                display_version: "24H2".to_owned(),
                build: 26100,
                ubr: 2605,
            },
            cpu: CpuFacts {
                brand: "AMD Ryzen 9 9900X 12-Core Processor".to_owned(),
                physical_cores: 12,
                logical_threads: 24,
                l3_domains: 2,
                l3_sizes_mb: vec![32, 32],
                topology: CpuTopology::DualCcd3Zone {
                    domains: 2,
                    l3_per_domain_mb: 32,
                    ccd0_cores: 6,
                    submit_cores: 2,
                    bg_cores: 4,
                },
                missing_v3: Vec::new(),
                avx512: true,
                clzero: true,
                mwaitx: true,
                sse4a: true,
            },
            memory: MemoryFacts {
                total_phys_bytes: (156u64 << 30) / 10, // 15.6 GiB (16 GB single-DIMM desktop)
                avail_phys_bytes: (94u64 << 30) / 10,
                total_commit_bytes: 40u64 << 30,
                avail_commit_bytes: 28u64 << 30,
                populated_dimms: 1,
                total_dimm_slots: 4,
                configured_mts: Some(6000),
                rated_mts: Some(6000),
                below_rated: None,
            },
            power_audio: PowerAudioFacts {
                on_battery: false,
                has_battery: false,
                audio_device_count: 2,
                primary_audio_name: Some("Speakers (USB Audio)".to_owned()),
            },
            gpu: GpuFacts {
                found: true,
                name: "AMD Radeon RX 7900 XTX".to_owned(),
                vendor_id: VENDOR_AMD,
                device_id: 0x744C,
                dedicated_vram_bytes: 24u64 << 30,
                local_budget_bytes: 23u64 << 30,
                local_usage_bytes: 1u64 << 30,
                driver_version: Some("32.0.21045.29003".to_owned()),
                driver_date: Some((2026, 11, 26)),
                driver_age_days: Some(14),
                d3d12_device_ok: true,
                d3d12_error: None,
                shader_model: 0x68,
                mesh_shader_tier: 10,
                resource_binding_tier: 3,
                enhanced_barriers: true,
                raytracing_tier: 11,
                wave_ops: true,
                wave_min: 32,
                wave_max: 64,
                byte_offset_views: true,
                nv_heap_mb: None,
                hw_sch_mode: Some(2),
                other_gpus: vec![SecondaryGpuFacts {
                    name: "AMD Radeon(TM) Graphics".to_owned(),
                    vendor_id: VENDOR_AMD,
                    dedicated_vram_bytes: 512 << 20,
                }],
            },
            displays: vec![DisplayFacts {
                name: "DISPLAY1".to_owned(),
                width: 3840,
                height: 2160,
                refresh_hz: 144,
                adapter_name: "AMD Radeon RX 7900 XTX".to_owned(),
                on_primary_gpu: true,
            }],
            runtime: RuntimeFacts {
                agility_core_present: true,
                agility_sdk_layers_present: true,
                shader_replace_dir: Some(r"D:\Kestrel-Next\bin\shader-replace".to_owned()),
                shader_replace_dxil_count: 91,
                fsr_upscaler: true,
                fsr_fg: true,
                amd_antilag: true,
                dlss_upscaler: false,
                dlss_fg: false,
                xess_upscaler: false,
                openxr_loader_present: true,
                openxr_active_runtime_name: Some("Virtual Desktop VDXR".to_owned()),
                openxr_active_runtime_json: Some(
                    r"C:\Program Files\Virtual Desktop Streamer\OpenXR\virtualdesktop-openxr.json"
                        .to_owned(),
                ),
            },
            game: GameFacts {
                explicit_cli_path: false,
                resolved_dir: Some(r"D:\Games\XboxSeriesTitle".to_owned()),
                dir_exists: true,
                manifest_found: true,
                title_id: Some("7952987A".to_owned()),
                version: Some("1.0.2.1".to_owned()),
                exe_found: true,
                exe_pe64_valid: true,
                exe_size_bytes: 115 << 20,
            },
            cache: CacheFacts {
                cache_dir: r"D:\Kestrel-Next\cache".to_owned(),
                data_dir: r"D:\Kestrel-Next\data".to_owned(),
                outside_repo: true,
                outside_game_dir: true,
                data_separate_from_cache: true,
                writable_check_ok: true,
                drawn_pipelines_count: 1482,
                dispatched_pipelines_count: 620,
                shader_blob_count: 2400,
                bcpack_tables_ok: true,
            },
        }
    }

    #[test]
    fn scrubs_windows_username_across_separators_and_casing() {
        assert_eq!(
            scrub_path(r"C:\Users\Alice\Games\Title", Some("Alice")),
            r"C:\Users\<user>\Games\Title"
        );
        assert_eq!(
            scrub_path("C:/Users/Alice/AppData/Local/kestrel-next", Some("Alice")),
            "C:/Users/<user>/AppData/Local/kestrel-next"
        );
        assert_eq!(
            scrub_path(r"c:\users\alice\Desktop", Some("Alice")),
            r"c:\users\<user>\Desktop"
        );
        assert_eq!(
            scrub_path(r"C:\Users\Alice", Some("Alice")),
            r"C:\Users\<user>"
        );
        // Must NOT corrupt another username that merely starts with `Alice`.
        assert_eq!(
            scrub_path(r"C:\Users\AliceCooper\Games", Some("Alice")),
            r"C:\Users\AliceCooper\Games"
        );
    }

    #[test]
    fn high_end_amd_dual_ccd_16gb_single_channel_passes_with_zero_warnings() {
        let facts = sample_high_end_amd_facts();
        for lang in [Lang::ZhCn, Lang::ZhTw, Lang::En] {
            let report = build_report(&facts, lang);
            assert_eq!(report.failures, 0, "{lang:?}: expected 0 failures");
            assert_eq!(report.warnings, 0, "{lang:?}: expected 0 warnings");
            assert_eq!(report.summary_status, Status::Pass);

            // Verify key diagnostics appear and nv-heap is NOT shown on AMD GPUs.
            let has_nv_heap = report
                .blocks
                .iter()
                .flat_map(|b| b.items.iter())
                .any(|i| i.key == "nv-heap");
            assert!(!has_nv_heap, "nv-heap row must be hidden on AMD GPUs");

            for color in [false, true] {
                let boxed = render_box(&report, color);
                assert_box_geometry_aligned(&boxed, &format!("{lang:?} color={color}"));
                let clean = strip_ansi(&boxed);
                assert!(clean.contains("AVX-512"));
                assert!(clean.contains("Dual-CCD"));
                assert!(clean.contains("KN_LOW_RAM"));
                assert!(clean.contains("Wave32/64"));
                assert!(clean.contains("Virtual Desktop VDXR"));
            }
        }
    }

    #[test]
    fn nvidia_8gb_optimus_laptop_on_battery_triggers_expected_warnings() {
        let mut facts = sample_high_end_amd_facts();
        facts.cpu.brand = "Intel(R) Core(TM) i7-13700H".to_owned();
        facts.cpu.physical_cores = 14;
        facts.cpu.logical_threads = 20;
        facts.cpu.l3_domains = 1;
        facts.cpu.l3_sizes_mb = vec![24];
        facts.cpu.topology = CpuTopology::HybridPE {
            p_cores: 6,
            e_cores: 8,
        };
        facts.cpu.avx512 = false;
        facts.cpu.clzero = false;
        facts.cpu.mwaitx = false;
        facts.cpu.sse4a = false;

        facts.power_audio.has_battery = true;
        facts.power_audio.on_battery = true;

        facts.gpu.name = "NVIDIA GeForce RTX 4060 Laptop GPU".to_owned();
        facts.gpu.vendor_id = VENDOR_NVIDIA;
        facts.gpu.device_id = 0x28E0;
        facts.gpu.dedicated_vram_bytes = 8u64 << 30;
        facts.gpu.local_budget_bytes = (73u64 << 30) / 10;
        facts.gpu.wave_min = 32;
        facts.gpu.wave_max = 32;
        facts.gpu.nv_heap_mb = Some(None); // default 512 MiB
        facts.gpu.hw_sch_mode = Some(1); // HAGS disabled

        facts.displays = vec![DisplayFacts {
            name: "DISPLAY1".to_owned(),
            width: 2560,
            height: 1600,
            refresh_hz: 165,
            adapter_name: "Intel(R) Iris(R) Xe Graphics".to_owned(),
            on_primary_gpu: false, // Optimus laptop internal panel
        }];

        let report_zh = build_report(&facts, Lang::ZhCn);
        assert_eq!(report_zh.failures, 0, "expected 0 critical failures");
        assert_eq!(
            report_zh.warnings, 3,
            "expected warnings for battery, 512 MiB NV heap, and HAGS off"
        );

        let boxed_zh = render_box(&report_zh, false);
        assert_box_geometry_aligned(&boxed_zh, "NVIDIA laptop zh-CN");
        assert!(boxed_zh.contains("KN_PATCH_WAITS"));
        assert!(boxed_zh.contains("nv-profile --mb 2048"));
        assert!(boxed_zh.contains("8G"));
        assert!(boxed_zh.contains("Optimus"));
        assert!(boxed_zh.contains("HAGS"));

        let report_en = build_report(&facts, Lang::En);
        assert_eq!(report_en.failures, 0);
        assert_eq!(report_en.warnings, 3);
        let boxed_en = render_box(&report_en, false);
        assert_box_geometry_aligned(&boxed_en, "NVIDIA laptop en");
    }

    #[test]
    fn missing_audio_and_missing_sm66_and_missing_game_dir_trigger_failures() {
        let mut facts = sample_high_end_amd_facts();
        facts.power_audio.audio_device_count = 0;
        facts.power_audio.primary_audio_name = None;
        facts.gpu.shader_model = 0x65; // below SM 6.6
        facts.game.resolved_dir = Some(r"D:\Missing\GameFolder".to_owned());
        facts.game.dir_exists = false;
        facts.memory.below_rated = Some((4800, 6000)); // XMP off warning
        // Desktop monitor plugged into iGPU instead of dGPU -> desktop warning!
        facts.power_audio.has_battery = false;
        facts.displays[0].on_primary_gpu = false;

        let report = build_report(&facts, Lang::ZhCn);
        assert_eq!(
            report.failures, 3,
            "expected 3 failures: audio=0, SM 6.5 < 6.6, and nonexistent game folder"
        );
        assert!(report.warnings >= 2, "expected XMP + desktop iGPU warnings");
        assert_eq!(report.summary_status, Status::Fail);

        let boxed = render_box(&report, true);
        assert_box_geometry_aligned(&boxed, "failure report zh-CN");
    }

    #[test]
    fn parses_microsoft_game_config_manifest() {
        let xml = r#"
            <?xml version="1.0" encoding="utf-8"?>
            <Game configVersion="1">
                <Identity Name="SampleTitle" Publisher="CN=Publisher" Version="1.0.2.1" />
                <TitleId>7952987a</TitleId>
                <ExecutableList>
                    <Executable Name="dev_tool.exe" TargetDeviceFamily="Scarlett" IsDevOnly="true" />
                    <Executable Name="title_main.exe" TargetDeviceFamily="Scarlett" />
                </ExecutableList>
            </Game>
        "#;
        let parsed = parse_microsoft_game_config(xml);
        assert_eq!(parsed.title_id.as_deref(), Some("7952987A"));
        assert_eq!(parsed.version.as_deref(), Some("1.0.2.1"));
        assert_eq!(parsed.exe_name.as_deref(), Some("title_main.exe"));
    }

    #[test]
    fn classifies_cpu_topologies_and_openxr_runtimes_and_cjk_wrapping() {
        // 12-core Dual-CCD (6+6 across two 32 MiB L3 domains) -> 3-Zone split
        let dual_cores: Vec<(u8, u16, u64)> =
            (0..12).map(|i| (0, 0, 0b11u64 << (i * 2))).collect();
        let dual_l3 = vec![(32 << 20, 0, 0x0000_0FFF), (32 << 20, 0, 0x00FF_F000)];
        assert_eq!(
            classify_cpu_topology(&dual_cores, &dual_l3),
            CpuTopology::DualCcd3Zone {
                domains: 2,
                l3_per_domain_mb: 32,
                ccd0_cores: 6,
                submit_cores: 2,
                bg_cores: 4,
            }
        );

        // Asymmetric 3D V-Cache (96 MiB + 32 MiB)
        let vcache_l3 = vec![(96 << 20, 0, 0x0000_FFFF), (32 << 20, 0, 0xFFFF_0000)];
        assert_eq!(
            classify_cpu_topology(&dual_cores, &vcache_l3),
            CpuTopology::AsymmetricVcache {
                domains: 2,
                max_l3_mb: 96,
                min_l3_mb: 32,
            }
        );

        // Hybrid P+E cores
        let hybrid_cores = vec![(1, 0, 0b11), (1, 0, 0b1100), (0, 0, 0b1_0000), (0, 0, 0b10_0000)];
        assert_eq!(
            classify_cpu_topology(&hybrid_cores, &[]),
            CpuTopology::HybridPE {
                p_cores: 2,
                e_cores: 2,
            }
        );

        // OpenXR runtime JSON classification
        assert_eq!(
            classify_openxr_runtime_name(
                r"C:\Program Files\Virtual Desktop Streamer\OpenXR\virtualdesktop-openxr.json"
            ),
            "Virtual Desktop VDXR"
        );
        assert_eq!(
            classify_openxr_runtime_name(r"C:\Program Files (x86)\Steam\config\steamxr_win64.json"),
            "SteamVR OpenXR"
        );
        assert_eq!(
            classify_openxr_runtime_name(
                r"C:\Program Files\Oculus\Support\oculus-runtime\oculus_openxr_64.json"
            ),
            "Meta Quest Link"
        );

        // CJK display-width wrapping never exceeds max_width even on 2-column CJK strings
        let long_cjk = "这是一段用于测试中文双宽字符自动折行对齐逻辑的超长硬件与着色器诊断描述文本，绝不越界！";
        for wrapped in wrap_display_width(long_cjk, 29) {
            assert!(
                display_width(&wrapped) <= 29,
                "wrapped CJK line exceeded width 29: {} ({:?})",
                display_width(&wrapped),
                wrapped
            );
        }
    }

    #[test]
    fn live_host_probe_succeeds_and_renders_all_formats() {
        let facts = probe(None, Console::SeriesX);
        assert!(!facts.cpu.brand.is_empty());
        assert!(facts.cpu.physical_cores >= 1);
        assert!(facts.memory.total_phys_bytes > 0);
        assert!(facts.cache.bcpack_tables_ok);

        for lang in [Lang::ZhCn, Lang::ZhTw, Lang::En] {
            let report = build_report(&facts, lang);
            assert_eq!(report.blocks.len(), 6);

            let boxed = render_box(&report, false);
            assert!(!boxed.is_empty());
            assert_box_geometry_aligned(&boxed, &format!("live host {lang:?}"));

            let plain = render_plain(&report, lang);
            assert!(!plain.is_empty());
            assert!(!plain.contains('\x1b'));

            let json = render_json(&facts, &report, lang);
            assert!(json.starts_with("{\n"));
            assert!(json.ends_with('}'));
            assert!(json.contains("\"blocks\": ["));
            assert!(json.contains("\"summary\": {"));
        }
    }

    #[test]
    fn parses_driver_dates_and_computes_epoch_days() {
        // Windows Display Class registry `M-D-YYYY` format
        assert_eq!(parse_driver_date("11-26-2026"), Some((2026, 11, 26)));
        assert_eq!(parse_driver_date("2-3-2026 "), Some((2026, 2, 3)));
        assert_eq!(parse_driver_date(" 12-31-2025 "), Some((2025, 12, 31)));

        // ISO and slash `YYYY-MM-DD` / `YYYY/MM/DD` formats
        assert_eq!(parse_driver_date("2026-11-26"), Some((2026, 11, 26)));
        assert_eq!(parse_driver_date("2026/11/26"), Some((2026, 11, 26)));
        assert_eq!(parse_driver_date("2026/2/3"), Some((2026, 2, 3)));
        assert_eq!(parse_driver_date("1-1-2000"), Some((2000, 1, 1)));
        assert_eq!(parse_driver_date("2100-12-31"), Some((2100, 12, 31)));

        // Out-of-range and malformed inputs (`1..=12`, `1..=31`, `2000..=2100`)
        assert_eq!(parse_driver_date("13-1-2026"), None);
        assert_eq!(parse_driver_date("0-15-2026"), None);
        assert_eq!(parse_driver_date("2-0-2026"), None);
        assert_eq!(parse_driver_date("2-32-2026"), None);
        assert_eq!(parse_driver_date("12-31-1999"), None);
        assert_eq!(parse_driver_date("1999-12-31"), None);
        assert_eq!(parse_driver_date("2101-01-01"), None);
        assert_eq!(parse_driver_date("2026-11/26"), None);
        assert_eq!(parse_driver_date("11-26-2026-1"), None);
        assert_eq!(parse_driver_date("x"), None);
        assert_eq!(parse_driver_date(""), None);

        // Proleptic Gregorian epoch days & 180-day threshold
        assert_eq!(DRIVER_OLD_DAYS, 180);
        assert_eq!(days_since_epoch(1970, 1, 1), 0);
        assert_eq!(days_since_epoch(2000, 3, 1), 11_017);
        assert_eq!(
            days_since_epoch(2026, 12, 10) - days_since_epoch(2026, 6, 13),
            180
        );

        // Official vendor driver download URLs + adapter name fallbacks
        assert_eq!(
            driver_download_url(VENDOR_NVIDIA, ""),
            Some("https://www.nvidia.com/Download/index.aspx")
        );
        assert_eq!(
            driver_download_url(VENDOR_AMD, ""),
            Some("https://www.amd.com/en/support/download/drivers.html")
        );
        assert_eq!(
            driver_download_url(VENDOR_INTEL, ""),
            Some(
                "https://www.intel.com/content/www/us/en/download/785597/intel-arc-iris-xe-graphics-windows.html"
            )
        );
        assert_eq!(
            driver_download_url(0, "NVIDIA GeForce RTX 4080"),
            Some("https://www.nvidia.com/Download/index.aspx")
        );
        assert_eq!(
            driver_download_url(0, "AMD Radeon RX 7800 XT"),
            Some("https://www.amd.com/en/support/download/drivers.html")
        );
        assert_eq!(
            driver_download_url(0, "Intel(R) Arc(TM) B580 Graphics"),
            Some(
                "https://www.intel.com/content/www/us/en/download/785597/intel-arc-iris-xe-graphics-windows.html"
            )
        );
        assert_eq!(driver_download_url(0, "Microsoft Basic Display Adapter"), None);

        // NVIDIA WDDM branch decoration & Display Class adapter matching priority
        assert_eq!(
            decorate_driver_version("32.0.15.6636", VENDOR_NVIDIA),
            "32.0.15.6636 (566.36)"
        );
        let entries = vec![
            DisplayClassEntry {
                index: 0,
                matching_device_id: r"pci\ven_8086&dev_a780".to_owned(),
                driver_desc: "Intel(R) UHD Graphics 770".to_owned(),
                driver_version: Some("32.0.101.6078".to_owned()),
                driver_date: Some((2026, 9, 18)),
                vram_bytes: 128 << 20,
            },
            DisplayClassEntry {
                index: 1,
                matching_device_id: r"pci\ven_10de&dev_2684".to_owned(),
                driver_desc: "NVIDIA GeForce RTX 4090".to_owned(),
                driver_version: Some("31.0.15.3623".to_owned()),
                driver_date: Some((2023, 6, 8)),
                vram_bytes: 24u64 << 30,
            },
            DisplayClassEntry {
                index: 2,
                matching_device_id: r"PCI\VEN_10DE&DEV_2684&SUBSYS_169C10DE".to_owned(),
                driver_desc: "NVIDIA GeForce RTX 4090".to_owned(),
                driver_version: Some("32.0.15.6636".to_owned()),
                driver_date: Some((2026, 11, 26)),
                vram_bytes: 24u64 << 30,
            },
        ];
        // PCI match prefers the active WDDM version / newest entry
        let by_pci = select_display_class_driver(
            &entries,
            VENDOR_NVIDIA,
            0x2684,
            "NVIDIA GeForce RTX 4090",
            Some("32.0.15.6636"),
        )
        .unwrap();
        assert_eq!(by_pci.index, 2);
        // `DriverDesc` match when PCI IDs don't match
        let by_desc = select_display_class_driver(
            &entries,
            0,
            0,
            "Intel(R) UHD Graphics 770",
            None,
        )
        .unwrap();
        assert_eq!(by_desc.index, 0);
        // Largest `qwMemorySize` fallback when neither PCI ID nor `DriverDesc` matches
        let by_vram = select_display_class_driver(&entries, 0, 0, "Unknown Adapter", None).unwrap();
        assert_eq!(by_vram.index, 2);
    }

    #[test]
    fn fresh_gpu_driver_passes_across_zh_cn_zh_tw_and_en() {
        for age in [30i64, DRIVER_OLD_DAYS] {
            let mut facts = sample_high_end_amd_facts();
            facts.gpu.driver_version = Some("32.0.21045.29003".to_owned());
            facts.gpu.driver_date = Some((2026, 11, 10));
            facts.gpu.driver_age_days = Some(age);

            for (lang, expected_label) in [
                (Lang::ZhCn, "显卡驱动"),
                (Lang::ZhTw, "顯示卡驅動"),
                (Lang::En, "Graphics Driver"),
            ] {
                let report = build_report(&facts, lang);
                assert_eq!(report.failures, 0);
                assert_eq!(report.warnings, 0, "{lang:?} age={age}: must not warn");

                let drv_item = report.blocks[1]
                    .items
                    .iter()
                    .find(|i| i.key == "driver")
                    .expect("expected Graphics Driver check row");
                assert_eq!(drv_item.label, expected_label);
                assert_eq!(drv_item.status, Status::Pass);
                assert!(drv_item.lines[0].contains("32.0.21045.29003"));
                assert!(drv_item.lines[0].contains("2026-11-10"));

                let boxed = render_box(&report, false);
                assert_box_geometry_aligned(&boxed, &format!("fresh {lang:?} age={age}"));

                let json = render_json(&facts, &report, lang);
                assert!(json.contains("\"driver_date\": \"2026-11-10\""));
                assert!(json.contains(&format!("\"driver_age_days\": {age}")));
            }
        }

        // When neither `driver_version` nor `driver_date` is present, omit the row cleanly.
        let mut no_drv = sample_high_end_amd_facts();
        no_drv.gpu.driver_version = None;
        no_drv.gpu.driver_date = None;
        no_drv.gpu.driver_age_days = None;
        let report = build_report(&no_drv, Lang::En);
        assert!(
            !report.blocks[1].items.iter().any(|i| i.key == "driver"),
            "driver row must be omitted when both version and date are absent"
        );
    }

    #[test]
    fn outdated_gpu_driver_over_180_days_warns_with_vendor_url_across_all_languages() {
        let cases = [
            (
                VENDOR_NVIDIA,
                "NVIDIA GeForce RTX 4070",
                "32.0.15.5123 (551.23)",
                Some(Some(2048u32)),
                "https://www.nvidia.com/Download/index.aspx",
            ),
            (
                VENDOR_AMD,
                "AMD Radeon RX 7900 XTX",
                "31.0.24002.92",
                None,
                "https://www.amd.com/en/support/download/drivers.html",
            ),
            (
                VENDOR_INTEL,
                "Intel(R) Arc(TM) A770 Graphics",
                "31.0.101.5333",
                None,
                "https://www.intel.com/content/www/us/en/download/785597/intel-arc-iris-xe-graphics-windows.html",
            ),
        ];

        for (vendor_id, gpu_name, ver, nv_heap, expected_url) in cases {
            let mut facts = sample_high_end_amd_facts();
            facts.gpu.vendor_id = vendor_id;
            facts.gpu.name = gpu_name.to_owned();
            facts.gpu.nv_heap_mb = nv_heap;
            facts.gpu.driver_version = Some(ver.to_owned());
            facts.gpu.driver_date = Some((2026, 4, 14));
            facts.gpu.driver_age_days = Some(240);

            for (lang, expected_label, expected_tex_term) in [
                (Lang::ZhCn, "显卡驱动", "黑贴图"),
                (Lang::ZhTw, "顯示卡驅動", "黑貼圖"),
                (Lang::En, "Graphics Driver", "black textures"),
            ] {
                let report = build_report(&facts, lang);
                assert_eq!(report.failures, 0);
                assert_eq!(
                    report.warnings, 1,
                    "{gpu_name} {lang:?}: expected single warning from 240-day driver"
                );
                assert_eq!(report.summary_status, Status::Warn);

                let drv_item = report.blocks[1]
                    .items
                    .iter()
                    .find(|i| i.key == "driver")
                    .expect("expected Graphics Driver check row");
                assert_eq!(drv_item.label, expected_label);
                assert_eq!(drv_item.status, Status::Warn);

                let joined = drv_item.lines.join("\n");
                assert!(joined.contains(ver), "missing version in: {joined}");
                assert!(joined.contains("2026-04-14"), "missing ISO date in: {joined}");
                assert!(joined.contains("240"), "missing age in days in: {joined}");
                assert!(joined.contains("0x887A0005"), "missing Device Lost code in: {joined}");
                assert!(joined.contains(expected_tex_term), "missing texture note in: {joined}");
                assert!(joined.contains("FSR/DLSS"), "missing FG note in: {joined}");
                assert!(joined.contains(expected_url), "missing vendor URL in: {joined}");

                for color in [false, true] {
                    let boxed = render_box(&report, color);
                    assert_box_geometry_aligned(
                        &boxed,
                        &format!("outdated {gpu_name} {lang:?} color={color}"),
                    );
                }

                let plain = render_plain(&report, lang);
                assert!(plain.contains(expected_url));

                let json = render_json(&facts, &report, lang);
                assert!(json.contains("\"driver_date\": \"2026-04-14\""));
                assert!(json.contains("\"driver_age_days\": 240"));
            }
        }
    }
}
