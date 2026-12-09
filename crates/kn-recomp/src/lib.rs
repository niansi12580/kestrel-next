//! Standalone pure-CPU and SIMD hot-function detour layer for
//! Kestrel-Next (18 prologue-verified native Rust + AVX2/AVX-512 replacements).
//!
//! Replaces 18 zero-overlap hot CPU/SIMD functions in native Rust with zero
//! conflicts against `kestrel-next`'s `heapfeed`, `pieces`, `material_bind`,
//! `descriptor_tables`, `stream_pager`, `copyback`, `mips`, or `subrender` hooks:
//!
//! - [`alloc`] (3 functions): `AllocLcmBump` (`+0x31e30`), `AlignDownRel`
//!   (`+0x55b0c00`), `AlignUpRel` (`+0x55b0890`).
//! - [`lod`] (2 functions): `ComputeLodScale` (`+0x5070530`),
//!   `GetLodMultipliers` (`+0x1a7930`) + Adaptive CPU Steady-FPS LOD Governor.
//! - [`lookup`] (2 functions): `LookupShaderParamSet` (`+0x1d7580`),
//!   `OpenHashLookupU32` (`+0x47dc0`).
//! - [`spatial`] (2 functions): `SpatialRadiusCullAvx2` (`+0x54c03e0`),
//!   `SpatialSegmentCullAvx2` (`+0x2987e60`) with runtime `AVX-512` → `AVX2+FMA`
//!   → `Scalar` dispatch.
//! - [`sync`] (8 functions): `CriticalSectionLock` (`+0x4b40`),
//!   `CriticalSectionLockFast` (`+0x19ba0`), `NodeSpinLock` (`+0x4f4b5f0`),
//!   `NodeSpinTryLock` (`+0x4f4b630`), `MpmcPriorityPop` (`+0x4d9d9f0`),
//!   `MpmcDrainQueue` (`+0x4d9d900`), `MarkStreamingBit` (`+0x4d9ed60`),
//!   `MarkStreamingBitRaw` (`+0x4d9edf0`).
//! - [`clear_slots`] (1 function): `ClearBoundDescriptorSlots` (`+0x4da9ec0`)
//!   with runtime `AVX-512` → `AVX2` → `Scalar` zero-skipping scan.

pub mod alloc;
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod clear_slots;
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod lod;
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod lookup;
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod spatial;
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod sync;

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Length of `mov r64, gs:[0x58]` (`65 REX 8B ModRM 25 58 00 00 00`) and its
/// `kn_loader::tls::redirect` replacement (`call rel32; nop4`).
const TLS_LOAD_LEN: usize = 9;

/// Size of one executable `DetourPool` allocation (4 KiB = 256 16-byte stub slots).
pub const DETOUR_POOL_LEN: usize = 0x1000;

static EXPLICIT_TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);
static DETECTED_TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

/// Explicitly sets the Windows static TLS slot index (`gs:[0x58][index]`) of
/// the mapped title image. Optional: [`apply_safe`] automatically
/// probes the live `kn-loader` TLS thunk (or unredirected slot 0) when unset.
pub fn set_title_tls_index(index: u32) {
    EXPLICIT_TLS_INDEX.store(index, Relaxed);
}

/// Clears any explicit override previously set by [`set_title_tls_index`].
pub fn clear_explicit_title_tls_index() {
    EXPLICIT_TLS_INDEX.store(u32::MAX, Relaxed);
}

/// Returns the active static TLS slot index (`gs:[0x58][index]`) for the title
/// image, if explicitly configured or verified from the mapped image.
pub fn title_tls_index() -> Option<u32> {
    let explicit = EXPLICIT_TLS_INDEX.load(Relaxed);
    if explicit != u32::MAX {
        return Some(explicit);
    }
    let detected = DETECTED_TLS_INDEX.load(Relaxed);
    (detected != u32::MAX).then_some(detected)
}

#[inline(always)]
pub(crate) fn resolved_tls_index_unchecked() -> usize {
    let explicit = EXPLICIT_TLS_INDEX.load(Relaxed);
    if explicit != u32::MAX {
        return explicit as usize;
    }
    DETECTED_TLS_INDEX.load(Relaxed) as usize
}

/// Outcome of verifying or patching one title function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecompStatus {
    /// Prologue matched (and detour installed when applying).
    Done,
    /// Bytes at the target RVA did not match expected prologue (different build or already patched).
    Differs,
    /// Outside image, unreadable, out of `rel32` reach, or `VirtualProtect` refused.
    Failed(&'static str),
}

/// Host x86-64 SIMD tier selected at runtime by [`spatial`] and [`clear_slots`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SimdTier {
    Avx512,
    Avx2Fma,
    #[default]
    Scalar,
}

impl SimdTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Avx512 => "AVX-512",
            Self::Avx2Fma => "AVX2+FMA",
            Self::Scalar => "Scalar",
        }
    }
}

impl fmt::Display for SimdTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Detects the highest SIMD tier supported by the current CPU.
#[allow(clippy::incompatible_msrv)]
pub fn detect_simd_tier() -> SimdTier {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx512f") {
            return SimdTier::Avx512;
        }
        if std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
        {
            return SimdTier::Avx2Fma;
        }
    }
    SimdTier::Scalar
}

/// Per-subsystem native hot-function detour configuration controlled by
/// `KN_RECOMP` (default `"1"` enabled) and `KN_RECOMP_*` overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// LCM bump allocator & relative alignment helpers (`alloc`, 3 functions).
    pub alloc: bool,
    /// LOD scale & multiplier helpers (`lod`, 2 functions).
    pub lod: bool,
    /// Shader parameter & open-addressed hash lookups (`lookup`, 2 functions).
    pub lookup: bool,
    /// SIMD SoA radius & segment culling kernels (`spatial`, 2 functions).
    pub spatial: bool,
    /// TTAS critical section, node spinlock, Vyukov MPMC queues, & streaming bitmarks (`sync`, 8 functions).
    pub sync: bool,
    /// SIMD bound descriptor slot clearer (`clear_slots`, 1 function).
    pub clear: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self::all()
    }
}

impl Config {
    /// All 6 zero-overlap subsystems enabled (18 functions total).
    pub const fn all() -> Self {
        Self {
            alloc: true,
            lod: true,
            lookup: true,
            spatial: true,
            sync: true,
            clear: true,
        }
    }

    /// All subsystems disabled.
    pub const fn disabled() -> Self {
        Self {
            alloc: false,
            lod: false,
            lookup: false,
            spatial: false,
            sync: false,
            clear: false,
        }
    }

    /// Whether at least one subsystem is enabled.
    pub const fn any(self) -> bool {
        self.alloc || self.lod || self.lookup || self.spatial || self.sync || self.clear
    }

    /// Total number of function targets enabled by this configuration.
    pub const fn enabled_target_count(self) -> usize {
        (if self.alloc { 3 } else { 0 })
            + (if self.lod { 2 } else { 0 })
            + (if self.lookup { 2 } else { 0 })
            + (if self.spatial { 2 } else { 0 })
            + (if self.sync { 8 } else { 0 })
            + (if self.clear { 1 } else { 0 })
    }

    /// Parses `KN_RECOMP` (default `"1"` enabled when `None` or empty) and
    /// per-module `KN_RECOMP_*` overrides.
    pub fn parse(
        master: Option<&str>,
        spatial_env: Option<&str>,
        sync_env: Option<&str>,
        alloc_env: Option<&str>,
        lod_env: Option<&str>,
        lookup_env: Option<&str>,
        clear_env: Option<&str>,
    ) -> Self {
        let mut cfg = match master.map(str::trim) {
            None | Some("") => Self::all(),
            Some(spec) => {
                let mut c = Self::disabled();
                for part in spec
                    .split([',', ';', ' '])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    match part.to_ascii_lowercase().as_str() {
                        "1" | "on" | "all" | "true" | "yes" => c = Self::all(),
                        "0" | "off" | "false" | "none" | "no" => c = Self::disabled(),
                        "alloc" | "lcm" => c.alloc = true,
                        "lod" => c.lod = true,
                        "lookup" | "hash" => c.lookup = true,
                        "spatial" | "cull" => c.spatial = true,
                        "sync" | "locks" => c.sync = true,
                        "clear" | "clear_slots" | "slots" => c.clear = true,
                        _ => {}
                    }
                }
                c
            }
        };

        if let Some(v) = spatial_env.and_then(parse_bool) {
            cfg.spatial = v;
        }
        if let Some(v) = sync_env.and_then(parse_bool) {
            cfg.sync = v;
        }
        if let Some(v) = alloc_env.and_then(parse_bool) {
            cfg.alloc = v;
        }
        if let Some(v) = lod_env.and_then(parse_bool) {
            cfg.lod = v;
        }
        if let Some(v) = lookup_env.and_then(parse_bool) {
            cfg.lookup = v;
        }
        if let Some(v) = clear_env.and_then(parse_bool) {
            cfg.clear = v;
        }
        cfg
    }

    /// Reads `KN_RECOMP` and `KN_RECOMP_{SPATIAL,SYNC,ALLOC,LOD,LOOKUP,CLEAR}`
    /// (falling back to `LARP_RECOMP*`) from the process environment.
    pub fn from_env() -> Self {
        let get = |suffix: &str| {
            std::env::var(format!("KN_{suffix}"))
                .or_else(|_| std::env::var(format!("LARP_{suffix}")))
                .ok()
        };
        Self::parse(
            get("RECOMP").as_deref(),
            get("RECOMP_SPATIAL").as_deref(),
            get("RECOMP_SYNC").as_deref(),
            get("RECOMP_ALLOC").as_deref(),
            get("RECOMP_LOD").as_deref(),
            get("RECOMP_LOOKUP").as_deref(),
            get("RECOMP_CLEAR").as_deref(),
        )
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" | "none" => Some(false),
        _ => None,
    }
}

/// Summary of surgical detours installed by [`apply_safe`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    /// LCM bump allocator & relative alignment functions replaced (out of 3).
    pub alloc_replaced: usize,
    /// LOD scale & multiplier functions replaced (out of 2).
    pub lod_replaced: usize,
    /// Compact lookup functions replaced (out of 2).
    pub lookup_replaced: usize,
    /// SIMD SoA spatial culling kernels replaced (out of 2).
    pub spatial_replaced: usize,
    /// Core lock, node spinlock, Vyukov MPMC, & streaming-bit functions replaced (out of 8).
    pub sync_replaced: usize,
    /// Bound descriptor slot clearer replaced (out of 1).
    pub clear_replaced: usize,
    /// Total enabled targets considered (up to 18).
    pub total_enabled: usize,
    /// Host SIMD execution tier (`AVX-512`, `AVX2+FMA`, or `Scalar`).
    pub simd_tier: SimdTier,
    /// Verified title static TLS slot index (`gs:[0x58][index]`), if resolved.
    pub tls_index: Option<u32>,
}

impl Applied {
    /// Total number of title functions replaced across all modules.
    pub const fn total_replaced(&self) -> usize {
        self.alloc_replaced
            + self.lod_replaced
            + self.lookup_replaced
            + self.spatial_replaced
            + self.sync_replaced
            + self.clear_replaced
    }

    /// Whether at least one title function was replaced.
    pub const fn any(&self) -> bool {
        self.total_replaced() > 0
    }
}

/// Descriptor for one title function replaced with a `win64` Rust implementation.
#[derive(Debug, Clone, Copy)]
pub struct FunctionTarget {
    pub name: &'static str,
    pub offset: usize,
    pub prologue: &'static [u8],
    pub replacement: usize,
}

/// Builds a 14-byte zero-clobber indirect absolute tail jump:
/// `jmp qword ptr [rip + 0]` (`FF 25 00 00 00 00`) followed by the 64-bit
/// destination address. Preserves every GPR, XMM/YMM/ZMM register, flag, and
/// stack alignment.
pub fn tail_jump_stub(target: usize) -> [u8; 14] {
    let mut out = [0u8; 14];
    out[..6].copy_from_slice(&[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
    out[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    out
}

/// Encodes a 5-byte `jmp rel32` (`E9 <disp32>`) from `at` to `to`, returning
/// `None` if `to - (at + 5)` exceeds signed 32-bit reach.
pub fn rel32_jump(at: usize, to: usize) -> Option<[u8; 5]> {
    let rel = i32::try_from(to as i64 - (at as i64 + 5)).ok()?;
    let [a, b, c, d] = rel.to_le_bytes();
    Some([0xe9, a, b, c, d])
}

/// Whether `c` begins with a raw 9-byte `mov r64, gs:[0x58]` TLS array load
/// (`reg != rsp`).
pub fn is_tls_load(c: &[u8]) -> bool {
    if c.len() < TLS_LOAD_LEN {
        return false;
    }
    let rex = c[1];
    let reg = usize::from((c[3] >> 3) & 7) | if rex & 4 != 0 { 8 } else { 0 };
    c[0] == 0x65
        && (rex == 0x48 || rex == 0x4c)
        && c[2] == 0x8b
        && (c[3] & 0xc7) == 0x04
        && c[4..TLS_LOAD_LEN] == [0x25, 0x58, 0, 0, 0]
        && reg != 4
}

/// Whether `c` begins with `kn_loader::tls::redirect`'s 9-byte replacement
/// (`call rel32; nop dword ptr [rax + 0]`).
pub fn is_redirected_tls_load(c: &[u8]) -> bool {
    c.len() >= TLS_LOAD_LEN && c[0] == 0xe8 && c[5..TLS_LOAD_LEN] == [0x0f, 0x1f, 0x40, 0x00]
}

/// Compares `live` mapped code bytes against `expected` file bytes, accepting
/// both raw `mov r64, gs:[0x58]` and `kn_loader::tls::redirect` (`call rel32; nop4`).
pub fn same_code(live: &[u8], expected: &[u8]) -> bool {
    if live.len() != expected.len() {
        return false;
    }
    let mut i = 0;
    while i < expected.len() {
        if is_tls_load(&expected[i..])
            && (live[i..i + TLS_LOAD_LEN] == expected[i..i + TLS_LOAD_LEN]
                || is_redirected_tls_load(&live[i..]))
        {
            i += TLS_LOAD_LEN;
        } else if live[i] == expected[i] {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn collect_enabled_targets(cfg: Config) -> Vec<FunctionTarget> {
    let mut out = Vec::with_capacity(cfg.enabled_target_count());
    if cfg.alloc {
        out.extend(alloc::targets());
    }
    if cfg.lod {
        out.extend(lod::targets());
    }
    if cfg.lookup {
        out.extend(lookup::targets());
    }
    if cfg.spatial {
        out.extend(spatial::targets());
    }
    if cfg.sync {
        out.extend(sync::targets());
    }
    if cfg.clear {
        out.extend(clear_slots::targets());
    }
    out
}

#[cfg(windows)]
fn is_readable_range(va: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
    };
    if len == 0 {
        return va != 0;
    }
    let Some(end) = va.checked_add(len) else {
        return false;
    };
    let mut cur = va;
    while cur < end {
        // SAFETY: zero-initializing POD `MEMORY_BASIC_INFORMATION` and querying OS VM metadata.
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let got = unsafe { VirtualQuery(cur as *const _, &mut mbi, size_of_val(&mbi)) };
        if got == 0
            || mbi.State != MEM_COMMIT
            || mbi.Protect == 0
            || (mbi.Protect & (PAGE_NOACCESS | PAGE_GUARD)) != 0
        {
            return false;
        }
        let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
        if region_end <= cur {
            return false;
        }
        cur = region_end;
    }
    true
}

/// Decodes a `kn_loader::tls::thunks` 17/18-byte
/// stub (`mov r, gs:[0x58]; lea r, [r + index * 8]; ret`) and returns `index`.
#[cfg(windows)]
fn decode_redirected_tls_thunk(thunk_addr: usize) -> Option<u32> {
    if !is_readable_range(thunk_addr, 18) {
        return None;
    }
    // SAFETY: `[thunk_addr, thunk_addr + 18)` verified committed and readable above.
    let tb = unsafe { std::slice::from_raw_parts(thunk_addr as *const u8, 18) };
    if !is_tls_load(&tb[..9]) {
        return None;
    }
    let rex = tb[1];
    let modrm = tb[3];
    let r = (rex >> 2) & 1;
    let low = (modrm >> 3) & 7;

    if tb[9] != (0x48 | (r << 2) | r)
        || tb[10] != 0x8d
        || tb[11] != (0x80 | (low << 3) | low)
    {
        return None;
    }

    let disp = if low == 4 {
        if tb[12] != 0x24 || tb[17] != 0xc3 {
            return None;
        }
        u32::from_le_bytes([tb[13], tb[14], tb[15], tb[16]])
    } else {
        if tb[16] != 0xc3 {
            return None;
        }
        u32::from_le_bytes([tb[12], tb[13], tb[14], tb[15]])
    };

    if !disp.is_multiple_of(8) {
        return None;
    }
    let idx = disp / 8;
    // Windows supports at most 1,088 TLS slots (64 primary + 1,024 expansion).
    (idx < 1088).then_some(idx)
}

/// Checks whether a PE32+ header at `base` (when present) confirms `_tls_index == 0`
/// for an unredirected `mov r64, gs:[0x58]` instruction.
#[cfg(windows)]
fn pe_unredirected_tls_slot_zero_ok(base: usize, size: usize) -> bool {
    if size < 0x200 || !is_readable_range(base, 0x200) {
        return true;
    }
    // SAFETY: `[base, base + 0x200)` verified committed and readable.
    let hdr = unsafe { std::slice::from_raw_parts(base as *const u8, 0x200) };
    if &hdr[0..2] != b"MZ" {
        return true;
    }
    let e_lfanew = u32::from_le_bytes([hdr[0x3c], hdr[0x3d], hdr[0x3e], hdr[0x3f]]) as usize;
    let min_nt = e_lfanew.saturating_add(24 + 112 + 10 * 8);
    if min_nt > size || !is_readable_range(base + e_lfanew, 24 + 112 + 10 * 8) {
        return true;
    }
    // SAFETY: NT header + data directories verified readable.
    let nt = unsafe { std::slice::from_raw_parts((base + e_lfanew) as *const u8, 24 + 112 + 10 * 8) };
    if &nt[0..4] != b"PE\0\0" {
        return true;
    }
    let opt = &nt[24..];
    let magic = u16::from_le_bytes([opt[0], opt[1]]);
    if magic != 0x020b {
        return true;
    }
    let num_dirs = u32::from_le_bytes([opt[108], opt[109], opt[110], opt[111]]);
    if num_dirs <= 9 {
        return true;
    }
    let dd_tls = 112 + 9 * 8;
    let tls_rva = u32::from_le_bytes([opt[dd_tls], opt[dd_tls + 1], opt[dd_tls + 2], opt[dd_tls + 3]]) as usize;
    if tls_rva == 0 || tls_rva.saturating_add(24) > size || !is_readable_range(base + tls_rva, 24) {
        return true;
    }
    // SAFETY: TLS directory (`IMAGE_TLS_DIRECTORY64`) verified readable; `+16` is `AddressOfIndex`.
    let index_va = unsafe { ((base + tls_rva + 16) as *const usize).read_unaligned() };
    if index_va < base
        || index_va.saturating_add(4) > base.saturating_add(size)
        || !is_readable_range(index_va, 4)
    {
        return true;
    }
    // SAFETY: `index_va` verified inside `[base, base + size)` and readable.
    let idx_val = unsafe { (index_va as *const u32).read_unaligned() };
    idx_val == 0
}

#[cfg(windows)]
fn decode_tls_load_site(base: usize, size: usize, site_rva: usize) -> Option<u32> {
    if site_rva.checked_add(TLS_LOAD_LEN).is_none_or(|end| end > size) {
        return None;
    }
    let site_va = base.checked_add(site_rva)?;
    if !is_readable_range(site_va, TLS_LOAD_LEN) {
        return None;
    }
    // SAFETY: `[site_va, site_va + 9)` verified readable.
    let c = unsafe { std::slice::from_raw_parts(site_va as *const u8, TLS_LOAD_LEN) };
    if is_tls_load(c) {
        return pe_unredirected_tls_slot_zero_ok(base, size).then_some(0);
    }
    if is_redirected_tls_load(c) {
        let rel = i32::from_le_bytes([c[1], c[2], c[3], c[4]]);
        let thunk_addr = (site_va + 5).wrapping_add_signed(rel as isize);
        return decode_redirected_tls_thunk(thunk_addr);
    }
    None
}

/// Probes the title's static TLS slot index (`gs:[0x58][index]`) from the mapped
/// image at `[base, base + size)` without depending on `kn-loader`.
#[cfg(windows)]
pub fn probe_title_tls_index(base: usize, size: usize) -> Option<u32> {
    let explicit = EXPLICIT_TLS_INDEX.load(Relaxed);
    if explicit != u32::MAX {
        return Some(explicit);
    }

    let lock_end = sync::CRIT_SECTION_LOCK_TLS_LOAD_RVA.checked_add(TLS_LOAD_LEN)?;
    if lock_end > size {
        return None;
    }
    let lock_va = base.checked_add(sync::CRIT_SECTION_LOCK_RVA)?;
    if !is_readable_range(lock_va, sync::CRIT_SECTION_LOCK_PROLOGUE.len()) {
        return None;
    }
    // SAFETY: verified readable above.
    let lock_prologue = unsafe {
        std::slice::from_raw_parts(lock_va as *const u8, sync::CRIT_SECTION_LOCK_PROLOGUE.len())
    };
    if !same_code(lock_prologue, sync::CRIT_SECTION_LOCK_PROLOGUE) {
        return None;
    }

    let idx = decode_tls_load_site(base, size, sync::CRIT_SECTION_LOCK_TLS_LOAD_RVA)?;

    // Cross-check against `GetLodMultipliers` (`+0x1a793f`) whenever mapped in range.
    if let Some(lod_end) = lod::GET_LOD_MULTIPLIERS_TLS_LOAD_RVA.checked_add(TLS_LOAD_LEN)
        && lod_end <= size
        && let Some(lod_va) = base.checked_add(lod::GET_LOD_MULTIPLIERS_RVA)
        && is_readable_range(lod_va, lod::GET_LOD_MULTIPLIERS_PROLOGUE.len())
    {
        // SAFETY: verified readable above.
        let lod_prologue = unsafe {
            std::slice::from_raw_parts(lod_va as *const u8, lod::GET_LOD_MULTIPLIERS_PROLOGUE.len())
        };
        if same_code(lod_prologue, lod::GET_LOD_MULTIPLIERS_PROLOGUE) {
            let lod_idx = decode_tls_load_site(base, size, lod::GET_LOD_MULTIPLIERS_TLS_LOAD_RVA)?;
            if lod_idx != idx {
                return None;
            }
        }
    }

    DETECTED_TLS_INDEX.store(idx, Relaxed);
    Some(idx)
}

/// Pool of executable stub memory allocated within ±2 GiB of `[base, base + size)`
/// so 5-byte `jmp rel32` detours reach from every function in the image.
#[cfg(windows)]
pub(crate) struct DetourPool {
    base: usize,
    used: usize,
}

#[cfg(windows)]
impl DetourPool {
    pub(crate) fn new(image_base: usize, image_size: usize) -> Option<Self> {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc,
        };

        const GRANULE: usize = 0x1_0000;
        let image_end = image_base.saturating_add(image_size.max(1));
        let below_anchor = image_base & !(GRANULE - 1);
        let above_anchor = image_end.next_multiple_of(GRANULE);

        let reaches_all = |pool_base: usize| -> bool {
            let pool_last = pool_base.saturating_add(DETOUR_POOL_LEN);
            rel32_jump(image_base, pool_base).is_some()
                && rel32_jump(image_base, pool_last).is_some()
                && rel32_jump(image_end, pool_base).is_some()
                && rel32_jump(image_end, pool_last).is_some()
        };

        for step in 1..=0x7000usize {
            let candidates = [
                below_anchor.checked_sub(step * GRANULE),
                above_anchor.checked_add((step - 1) * GRANULE),
            ];
            for hint in candidates.into_iter().flatten() {
                if !reaches_all(hint) {
                    continue;
                }
                // SAFETY: reserves a fresh 4 KiB region at a free hint address or returns null.
                let got = unsafe {
                    VirtualAlloc(
                        hint as *const _,
                        DETOUR_POOL_LEN,
                        MEM_COMMIT | MEM_RESERVE,
                        PAGE_READWRITE,
                    )
                } as usize;
                if got != 0 && reaches_all(got) {
                    return Some(Self { base: got, used: 0 });
                }
                if got != 0 {
                    use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
                    // SAFETY: `got` was just returned by `VirtualAlloc` above and is unused.
                    unsafe {
                        VirtualFree(got as *mut _, 0, MEM_RELEASE);
                    }
                }
            }
        }
        None
    }

    /// Allocates a 16-byte-aligned slot in the pool, writes a 14-byte
    /// `tail_jump_stub` to `replacement` (padded with `int3`), marks the pool
    /// `PAGE_EXECUTE_READ`, flushes the instruction cache, and returns the stub VA.
    pub(crate) fn emit_tail_jump(&mut self, replacement: usize) -> Option<usize> {
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Memory::{
            PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let stub = tail_jump_stub(replacement);
        let align_len = stub.len().next_multiple_of(16);
        if self.used + align_len > DETOUR_POOL_LEN {
            return None;
        }
        let addr = self.base + self.used;
        let mut slot = [0xccu8; 16];
        slot[..stub.len()].copy_from_slice(&stub);

        // SAFETY: `self.base` is a dedicated `DETOUR_POOL_LEN` page owned by this pool.
        unsafe {
            let mut old = 0u32;
            if VirtualProtect(
                self.base as *const _,
                DETOUR_POOL_LEN,
                PAGE_EXECUTE_READWRITE,
                &mut old,
            ) == 0
            {
                return None;
            }
            std::ptr::copy_nonoverlapping(slot.as_ptr(), addr as *mut u8, slot.len());
            let mut ignored = 0u32;
            VirtualProtect(
                self.base as *const _,
                DETOUR_POOL_LEN,
                PAGE_EXECUTE_READ,
                &mut ignored,
            );
            FlushInstructionCache(GetCurrentProcess(), addr as *const _, slot.len());
        }
        self.used += align_len;
        Some(addr)
    }

    pub(crate) fn flush_all(&self) {
        if self.used == 0 {
            return;
        }
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: `[self.base, self.base + self.used)` is committed executable stub memory.
        unsafe {
            FlushInstructionCache(GetCurrentProcess(), self.base as *const _, self.used);
        }
    }
}

/// Verifies `target.prologue` at `base + target.offset` read-only without
/// modifying any memory.
#[cfg(windows)]
pub(crate) fn verify_target(base: usize, size: usize, target: &FunctionTarget) -> RecompStatus {
    if target.prologue.len() < 5 {
        return RecompStatus::Failed("prologue signature shorter than 5-byte jump");
    }
    if target
        .offset
        .checked_add(target.prologue.len())
        .is_none_or(|end| end > size)
    {
        return RecompStatus::Failed("target prologue extends past mapped image");
    }
    let Some(va) = base.checked_add(target.offset) else {
        return RecompStatus::Failed("address overflow");
    };
    if !is_readable_range(va, target.prologue.len()) {
        return RecompStatus::Failed("target prologue page not committed/readable");
    }
    // SAFETY: `[va, va + target.prologue.len())` verified within `[base, base + size)` and readable.
    let live = unsafe { std::slice::from_raw_parts(va as *const u8, target.prologue.len()) };
    if same_code(live, target.prologue) {
        RecompStatus::Done
    } else {
        RecompStatus::Differs
    }
}

/// Installs a 5-byte `jmp rel32` at `base + target.offset` targeting a 14-byte
/// `tail_jump_stub` in `pool` after verifying `target.prologue`.
///
/// # Safety
/// The image of `size` bytes at `base` must remain mapped for the lifetime of
/// the process, no thread may be executing `base + target.offset` yet, and
/// `target.replacement` must be a valid `extern "win64"` function with matching ABI.
#[cfg(windows)]
pub(crate) unsafe fn install_detour(
    base: usize,
    size: usize,
    pool: &mut DetourPool,
    target: &FunctionTarget,
) -> RecompStatus {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let verified = verify_target(base, size, target);
    if verified != RecompStatus::Done {
        return verified;
    }
    let at = base + target.offset;
    let Some(stub_addr) = pool.emit_tail_jump(target.replacement) else {
        return RecompStatus::Failed("no room in detour pool");
    };
    let Some(jump) = rel32_jump(at, stub_addr) else {
        return RecompStatus::Failed("detour stub out of rel32 reach");
    };

    // SAFETY: verified >= 5 bytes inside mapped image, no title thread running yet.
    unsafe {
        let mut old = 0u32;
        if VirtualProtect(at as *const _, jump.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return RecompStatus::Failed("VirtualProtect(PAGE_EXECUTE_READWRITE) failed");
        }
        std::ptr::copy_nonoverlapping(jump.as_ptr(), at as *mut u8, jump.len());
        let mut ignored = 0u32;
        VirtualProtect(at as *const _, jump.len(), old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, jump.len());
    }
    RecompStatus::Done
}

/// Verifies mapped memory `[base..base + size)` read-only against expected
/// prologues for all targets enabled in `cfg`, returning `(matched, total)`.
pub fn verify_prologues_with_config(base: usize, size: usize, cfg: Config) -> (usize, usize) {
    let simd = detect_simd_tier();
    if !cfg.any() {
        println!("recomp         disabled via KN_RECOMP (SIMD: {simd})");
        return (0, 0);
    }

    let targets = collect_enabled_targets(cfg);
    let total = targets.len();
    #[cfg(windows)]
    let matched = targets
        .iter()
        .filter(|t| verify_target(base, size, t) == RecompStatus::Done)
        .count();
    #[cfg(not(windows))]
    let matched = {
        let _ = (base, size);
        0usize
    };

    #[cfg(windows)]
    let tls_note = match probe_title_tls_index(base, size) {
        Some(idx) => format!("tls_slot={idx}"),
        None => "tls_slot=unverified".to_owned(),
    };
    #[cfg(not(windows))]
    let tls_note = "tls_slot=unsupported";

    println!(
        "recomp         verified {matched}/{total} surgical hot-function prologues ({tls_note}, SIMD: {simd})"
    );
    tracing::info!(
        matched,
        total,
        simd = simd.as_str(),
        "kn-recomp: verified surgical hot-function prologues"
    );
    (matched, total)
}

/// Checks mapped memory `[base..base + size)` read-only against all enabled
/// targets' expected prologues (according to `KN_RECOMP` and `KN_RECOMP_*`),
/// returning `(matched, total)` and printing a concise status line.
///
/// Safe to call during dry-run binding (`!execute`) — performs zero writes and
/// validates page readability via `VirtualQuery` before inspecting bytes.
pub fn verify_prologues(base: usize, size: usize) -> (usize, usize) {
    verify_prologues_with_config(base, size, Config::from_env())
}

/// Applies pure-CPU/SIMD surgical detours according to an explicit [`Config`].
///
/// # Safety
/// The image of `size` bytes at `base` must stay mapped for the lifetime of
/// the process and no title thread may execute its code while patching.
pub unsafe fn apply_with_config(base: usize, size: usize, cfg: Config) -> Applied {
    let simd_tier = detect_simd_tier();
    let total_enabled = cfg.enabled_target_count();
    if !cfg.any() {
        println!("recomp         disabled via KN_RECOMP (SIMD: {simd_tier})");
        tracing::info!(simd = simd_tier.as_str(), "kn-recomp: disabled via configuration");
        return Applied {
            simd_tier,
            ..Applied::default()
        };
    }

    #[cfg(windows)]
    {
        let tls_index = probe_title_tls_index(base, size);
        let tls_verified = tls_index.is_some();

        let Some(mut pool) = DetourPool::new(base, size) else {
            tracing::warn!("kn-recomp: could not allocate executable DetourPool within +/-2 GiB of image");
            println!(
                "recomp         skipped: no free executable stub page within +/-2 GiB of {base:#x}"
            );
            return Applied {
                total_enabled,
                simd_tier,
                tls_index,
                ..Applied::default()
            };
        };

        let mut applied = Applied {
            total_enabled,
            simd_tier,
            tls_index,
            ..Applied::default()
        };

        if cfg.alloc {
            // SAFETY: delegated to caller of `apply_with_config`.
            applied.alloc_replaced = unsafe { alloc::apply(base, size, tls_verified, &mut pool) };
        }
        if cfg.lod {
            // SAFETY: delegated to caller of `apply_with_config`.
            applied.lod_replaced = unsafe { lod::apply(base, size, tls_verified, &mut pool) };
        }
        if cfg.lookup {
            // SAFETY: delegated to caller of `apply_with_config`.
            applied.lookup_replaced = unsafe { lookup::apply(base, size, &mut pool) };
        }
        if cfg.spatial {
            // SAFETY: delegated to caller of `apply_with_config`.
            applied.spatial_replaced = unsafe { spatial::apply(base, size, &mut pool) };
        }
        if cfg.sync {
            // SAFETY: delegated to caller of `apply_with_config`.
            applied.sync_replaced = unsafe { sync::apply(base, size, tls_verified, &mut pool) };
        }
        if cfg.clear {
            // SAFETY: delegated to caller of `apply_with_config`.
            applied.clear_replaced = unsafe { clear_slots::apply(base, size, &mut pool) };
        }

        pool.flush_all();

        let replaced = applied.total_replaced();
        let tls_label = match tls_index {
            Some(idx) => idx.to_string(),
            None => "none".to_owned(),
        };
        println!(
            "recomp         {replaced}/{total_enabled} surgical hot functions active (alloc={}/3, lod={}/2, lookup={}/2, spatial={}/2, sync={}/5, clear={}/1, tls_slot={tls_label}, SIMD: {simd_tier})",
            applied.alloc_replaced,
            applied.lod_replaced,
            applied.lookup_replaced,
            applied.spatial_replaced,
            applied.sync_replaced,
            applied.clear_replaced,
        );
        tracing::info!(
            replaced,
            total_enabled,
            alloc = applied.alloc_replaced,
            lod = applied.lod_replaced,
            lookup = applied.lookup_replaced,
            spatial = applied.spatial_replaced,
            sync = applied.sync_replaced,
            clear = applied.clear_replaced,
            ?tls_index,
            simd = simd_tier.as_str(),
            "kn-recomp: surgical hot-function detours applied"
        );
        applied
    }

    #[cfg(not(windows))]
    {
        let _ = (base, size);
        Applied {
            total_enabled,
            simd_tier,
            ..Applied::default()
        }
    }
}

/// Applies the 18 zero-overlap pure-CPU/SIMD surgical hot-function detours for
/// Kestrel-Next:
///
/// - Reads `KN_RECOMP` (default `"1"` enabled; `"0"`/`"off"` disabled) plus
///   per-module `KN_RECOMP_SPATIAL`, `KN_RECOMP_SYNC`, `KN_RECOMP_ALLOC`,
///   `KN_RECOMP_LOD`, `KN_RECOMP_LOOKUP`, and `KN_RECOMP_CLEAR` overrides
///   (with `LARP_RECOMP*` fallback).
/// - Allocates an executable `DetourPool` within ±2 GiB of `[base, base + size)`.
/// - Verifies the title's static TLS slot index (`gs:[0x58][index]`) and every
///   expected prologue before patching.
/// - Flushes the CPU instruction cache via `FlushInstructionCache` and prints a
///   summary line including the detected host SIMD tier (`AVX-512` vs `AVX2+FMA`).
///
/// # Safety
/// The image of `size` bytes at `base` must stay mapped for the lifetime of
/// the process and no title thread may execute its code while patching.
pub unsafe fn apply_safe(base: usize, size: usize) -> Applied {
    // SAFETY: delegated to caller of `apply_safe`.
    unsafe { apply_with_config(base, size, Config::from_env()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_default_and_env_override_parsing() {
        // Default (`KN_RECOMP` unset) enables all 6 pure-CPU/SIMD modules (18 functions).
        let def = Config::parse(None, None, None, None, None, None, None);
        assert_eq!(def, Config::all());
        assert_eq!(def.enabled_target_count(), 18);

        // Master "0" / "off" disables all modules.
        assert_eq!(
            Config::parse(Some("0"), None, None, None, None, None, None),
            Config::disabled()
        );
        assert_eq!(
            Config::parse(Some("off"), None, None, None, None, None, None),
            Config::disabled()
        );

        // Selective list in master + per-module overrides.
        assert_eq!(
            Config::parse(
                Some("spatial,sync,clear"),
                None,
                Some("0"),
                Some("1"),
                None,
                None,
                None,
            ),
            Config {
                alloc: true,
                lod: false,
                lookup: false,
                spatial: true,
                sync: false,
                clear: true,
            }
        );

        // Default master ("1") with one subsystem turned off.
        assert_eq!(
            Config::parse(None, None, None, None, Some("off"), None, None),
            Config {
                lod: false,
                ..Config::all()
            }
        );
    }

    #[test]
    fn tail_jump_stub_and_rel32_encoding() {
        let addr = 0x1122_3344_5566_7788usize;
        let stub = tail_jump_stub(addr);
        assert_eq!(&stub[..6], &[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(u64::from_le_bytes(stub[6..14].try_into().unwrap()), addr as u64);

        let jmp = rel32_jump(0x1_4000_1000, 0x1_4000_2005).unwrap();
        assert_eq!(jmp, [0xe9, 0x00, 0x10, 0x00, 0x00]);

        let jmp_back = rel32_jump(0x1_4000_2000, 0x1_4000_1000).unwrap();
        assert_eq!(i32::from_le_bytes(jmp_back[1..5].try_into().unwrap()), -0x1005);

        assert!(rel32_jump(0x1_0000_0000, 0x2_0000_0000).is_none());
    }

    #[test]
    fn same_code_accepts_raw_and_redirected_tls_loads() {
        // `push rbp; mov rax, gs:[0x58]; ret`
        let expected: [u8; 11] = [0x55, 0x65, 0x48, 0x8b, 0x04, 0x25, 0x58, 0, 0, 0, 0xc3];
        assert!(same_code(&expected, &expected));

        // Redirected by `kn_loader::tls::redirect`: `push rbp; call rel32; nop4; ret`
        let redirected: [u8; 11] = [
            0x55, 0xe8, 0x78, 0x56, 0x34, 0x12, 0x0f, 0x1f, 0x40, 0x00, 0xc3,
        ];
        assert!(same_code(&redirected, &expected));

        // Corrupted byte is rejected.
        let mut bad = redirected;
        bad[10] = 0xcc;
        assert!(!same_code(&bad, &expected));
    }

    #[cfg(windows)]
    #[test]
    fn tls_thunk_probe_extracts_redirected_slot_index() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc,
            VirtualFree, VirtualProtect,
        };

        clear_explicit_title_tls_index();

        unsafe {
            let img_len = 0x8000usize;
            let img = VirtualAlloc(
                std::ptr::null(),
                img_len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            ) as *mut u8;
            assert!(!img.is_null());

            let pool = DetourPool::new(img as usize, img_len).expect("nearby page");
            let thunk_addr = pool.base;

            // Emit exact `kn-loader::tls::thunks` entry for `rax` (`reg = 0`) with TLS index 5 (`disp = 40`).
            let disp = (5u32 * 8).to_le_bytes();
            let mut thunk = Vec::new();
            thunk.extend_from_slice(&[0x65, 0x48, 0x8b, 0x04, 0x25, 0x58, 0, 0, 0]);
            thunk.extend_from_slice(&[0x48, 0x8d, 0x80]);
            thunk.extend_from_slice(&disp);
            thunk.push(0xc3);

            let mut old = 0u32;
            assert_ne!(
                VirtualProtect(
                    thunk_addr as *const _,
                    DETOUR_POOL_LEN,
                    PAGE_READWRITE,
                    &mut old
                ),
                0
            );
            std::ptr::copy_nonoverlapping(thunk.as_ptr(), thunk_addr as *mut u8, thunk.len());
            assert_ne!(
                VirtualProtect(
                    thunk_addr as *const _,
                    DETOUR_POOL_LEN,
                    PAGE_EXECUTE_READ,
                    &mut old
                ),
                0
            );

            // Populate `CriticalSectionLock` prologue at `+0x4b40` and redirected `call thunk; nop4` at `+0x4b52`.
            std::ptr::copy_nonoverlapping(
                sync::CRIT_SECTION_LOCK_PROLOGUE.as_ptr(),
                img.add(sync::CRIT_SECTION_LOCK_RVA),
                sync::CRIT_SECTION_LOCK_PROLOGUE.len(),
            );
            let site_va = (img as usize) + sync::CRIT_SECTION_LOCK_TLS_LOAD_RVA;
            let rel = i32::try_from(thunk_addr as i64 - (site_va as i64 + 5)).unwrap();
            let mut call_nop = [0u8; 9];
            call_nop[0] = 0xe8;
            call_nop[1..5].copy_from_slice(&rel.to_le_bytes());
            call_nop[5..9].copy_from_slice(&[0x0f, 0x1f, 0x40, 0x00]);
            std::ptr::copy_nonoverlapping(
                call_nop.as_ptr(),
                img.add(sync::CRIT_SECTION_LOCK_TLS_LOAD_RVA),
                call_nop.len(),
            );

            assert_eq!(probe_title_tls_index(img as usize, img_len), Some(5));
            DETECTED_TLS_INDEX.store(u32::MAX, Relaxed);

            VirtualFree(pool.base as *mut _, 0, MEM_RELEASE);
            VirtualFree(img.cast(), 0, MEM_RELEASE);
        }
    }

    #[cfg(windows)]
    #[test]
    fn detour_pool_transfers_control_with_full_win64_abi() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc,
            VirtualFree, VirtualProtect,
        };

        extern "win64" fn replacement(
            a: u64,
            b: u64,
            c: u64,
            d: u64,
            stack5: u64,
            xmm_scale: f64,
        ) -> u64 {
            let lin = a
                .wrapping_mul(3)
                .wrapping_add(b.wrapping_mul(5))
                .wrapping_add(c.wrapping_mul(7))
                .wrapping_add(d.wrapping_mul(11))
                .wrapping_add(stack5.wrapping_mul(13));
            lin.wrapping_add((xmm_scale * 10.0) as u64)
        }

        const ORIG: [u8; 16] = [
            0x48, 0x83, 0xec, 0x28, 0x31, 0xc0, 0x48, 0x83, 0xc4, 0x28, 0xc3, 0xcc, 0xcc, 0xcc,
            0xcc, 0xcc,
        ];
        unsafe {
            let mem_len = 0x1_0000usize;
            let mem = VirtualAlloc(
                std::ptr::null(),
                mem_len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            ) as *mut u8;
            assert!(!mem.is_null());
            let off = 0x1000usize;
            std::ptr::copy_nonoverlapping(ORIG.as_ptr(), mem.add(off), ORIG.len());
            let mut old = 0u32;
            assert_ne!(
                VirtualProtect(mem.cast(), mem_len, PAGE_EXECUTE_READ, &mut old),
                0
            );

            let mut pool = DetourPool::new(mem as usize, mem_len).expect("detour pool");
            let target = FunctionTarget {
                name: "test_win64_fn",
                offset: off,
                prologue: &ORIG[..11],
                replacement: replacement as *const () as usize,
            };
            assert_eq!(verify_target(mem as usize, mem_len, &target), RecompStatus::Done);
            assert_eq!(
                install_detour(mem as usize, mem_len, &mut pool, &target),
                RecompStatus::Done
            );

            let f: extern "win64" fn(u64, u64, u64, u64, u64, f64) -> u64 =
                std::mem::transmute(mem.add(off));
            let got = f(2, 3, 5, 7, 11, 1.7);
            let expected = 2 * 3 + 3 * 5 + 5 * 7 + 7 * 11 + 11 * 13 + 17;
            assert_eq!(got, expected);

            // Re-installing on an already-patched site detects prologue mismatch cleanly.
            assert_eq!(
                install_detour(mem as usize, mem_len, &mut pool, &target),
                RecompStatus::Differs
            );

            VirtualFree(pool.base as *mut _, 0, MEM_RELEASE);
            VirtualFree(mem.cast(), 0, MEM_RELEASE);
        }
    }

    #[cfg(windows)]
    #[test]
    fn real_title_prologues_match_when_game_exe_env_set() {
        let path = std::env::var("KN_TEST_GAME_EXE")
            .or_else(|_| std::env::var("LARP_TEST_GAME_EXE"));
        let Ok(path) = path else {
            return;
        };
        let bytes = std::fs::read(&path).expect("read test game executable");
        let pe_off = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
        let num_sec =
            u16::from_le_bytes(bytes[pe_off + 6..pe_off + 8].try_into().unwrap()) as usize;
        let opt_sz =
            u16::from_le_bytes(bytes[pe_off + 20..pe_off + 22].try_into().unwrap()) as usize;
        let sec_start = pe_off + 24 + opt_sz;
        let sections: Vec<(usize, usize, usize, usize)> = (0..num_sec)
            .map(|i| {
                let s = &bytes[sec_start + i * 40..sec_start + (i + 1) * 40];
                let vs = u32::from_le_bytes(s[8..12].try_into().unwrap()) as usize;
                let va = u32::from_le_bytes(s[12..16].try_into().unwrap()) as usize;
                let rs = u32::from_le_bytes(s[16..20].try_into().unwrap()) as usize;
                let rp = u32::from_le_bytes(s[20..24].try_into().unwrap()) as usize;
                (va, vs, rp, rs)
            })
            .collect();

        let rva_bytes = |rva: usize, len: usize| -> &[u8] {
            for &(va, vs, rp, rs) in &sections {
                if rva >= va && rva + len <= va + vs.max(rs) {
                    let off = rp + (rva - va);
                    return &bytes[off..off + len];
                }
            }
            panic!("RVA {rva:#x} not found in any PE section");
        };

        let all = collect_enabled_targets(Config::all());
        assert_eq!(all.len(), 18);
        for t in &all {
            let slice = rva_bytes(t.offset, t.prologue.len());
            assert_eq!(slice, t.prologue, "{} prologue mismatch at {:#x}", t.name, t.offset);
        }
    }

    #[test]
    fn config_all_enables_18_unique_non_overlapping_targets() {
        let mut all = collect_enabled_targets(Config::all());
        assert_eq!(all.len(), 18);
        all.sort_by_key(|t| t.offset);
        for pair in all.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            assert!(!a.prologue.is_empty(), "{} has empty prologue", a.name);
            assert!(
                a.offset + a.prologue.len().max(14) <= b.offset,
                "overlapping detour targets: {} ({:#x}) and {} ({:#x})",
                a.name,
                a.offset,
                b.name,
                b.offset
            );
        }
    }
}
