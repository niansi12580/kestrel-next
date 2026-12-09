//! Startup hardware & driver health advisor for `kestrel-next`.
//!
//! Checks (read-only, sub-millisecond, no admin required):
//! 1. Whether an NVIDIA GPU still has the default 512 MiB shader heap (`0x001ABC0F`),
//!    which can cause `0x887A0005` Device Lost crashes.
//! 2. Whether desktop RAM is running below its SMBIOS rated speed (XMP/EXPO off).
//!
//! Set `KN_NO_ADVISOR=1` to silence.

#[cfg(windows)]
pub fn check() {
    if kn_core::env_var("NO_ADVISOR").is_ok_and(|v| v.trim() == "1") {
        return;
    }

    // 1. NVIDIA shader heap check
    let own = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "kestrel-next.exe".to_owned());
    if let Some(heap_mb) = crate::nvprofile::query_heap_mb(&own) {
        if heap_mb.is_none_or(|mb| mb < 1024) {
            eprintln!("{}", kn_core::i18n::text("advisor.nv_heap_warn"));
            eprintln!("{}", kn_core::i18n::text("advisor.nv_heap_fix"));
        }
    }

    // 2. SMBIOS Type 17 RAM speed vs rated speed + single-channel DIMM topology check
    if let Some(smbios) = read_raw_smbios_table() {
        let (populated, total_slots) = parse_smbios_populated_dimms(&smbios);
        if populated == 1 && total_slots >= 2 {
            tracing::info!(
                populated_dimms = populated,
                total_dimm_slots = total_slots,
                "memory topology: single-channel (1/{total_slots} DIMM slots populated); single-channel cache & prefetch optimizations active"
            );
        }
        if let Some((configured, rated)) = parse_smbios_ram_below_rated(&smbios) {
            eprintln!("{}", kn_core::i18n::format("advisor.ram_below_rated", &[&configured, &rated]));
        }
    }
}

#[cfg(not(windows))]
pub fn check() {}

/// Reads raw SMBIOS table bytes (after the 8-byte `RawSMBIOSData` header) via
/// `GetSystemFirmwareTable('RSMB', 0)`.
#[cfg(windows)]
pub(crate) fn read_raw_smbios_table() -> Option<Vec<u8>> {
    const RSMB: u32 = u32::from_be_bytes(*b"RSMB");
    unsafe extern "system" {
        fn GetSystemFirmwareTable(
            provider: u32,
            id: u32,
            buf: *mut u8,
            size: u32,
        ) -> u32;
    }
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if !(16..=4 * 1024 * 1024).contains(&size) {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let got = unsafe { GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), size) };
    if got < 16 || got > size {
        return None;
    }
    Some(buf[8..got as usize].to_vec())
}

/// Counts `(populated_dimms, total_dimm_slots)` across SMBIOS Type 17 entries.
pub(crate) fn parse_smbios_populated_dimms(data: &[u8]) -> (usize, usize) {
    let mut i = 0usize;
    let mut populated = 0usize;
    let mut total = 0usize;
    while i + 4 <= data.len() {
        let kind = data[i];
        let len = data[i + 1] as usize;
        if len < 4 || i + len > data.len() {
            break;
        }
        if kind == 17 && len >= 0x10 {
            let mem_size = u16::from_le_bytes([data[i + 0x0C], data[i + 0x0D]]);
            if mem_size != 0xFFFF {
                total += 1;
                if mem_size != 0 {
                    populated += 1;
                }
            }
        }
        let mut j = i + len;
        let mut terminated = false;
        while j + 1 < data.len() {
            if data[j] == 0 && data[j + 1] == 0 {
                j += 2;
                terminated = true;
                break;
            }
            j += 1;
        }
        if !terminated {
            break;
        }
        i = j;
    }
    (populated, total)
}

/// Parses raw SMBIOS table bytes (after the 8-byte `RawSMBIOSData` header)
/// for Type 17 (Memory Device) entries running meaningfully below their rated
/// speed.
pub(crate) fn parse_smbios_ram_below_rated(data: &[u8]) -> Option<(u16, u16)> {
    let mut i = 0usize;
    let mut worst: Option<(u16, u16)> = None;
    while i + 4 <= data.len() {
        let kind = data[i];
        let len = data[i + 1] as usize;
        if len < 4 || i + len > data.len() {
            break;
        }
        // SMBIOS Type 17: Memory Device
        // Offset 0x0C: Size (u16; 0 = empty slot, 0xFFFF = unknown)
        // Offset 0x15: Speed (rated MT/s, u16)
        // Offset 0x20: Configured Memory Speed (MT/s, u16, SMBIOS 2.7+)
        if kind == 17 && len >= 0x22 {
            let mem_size = u16::from_le_bytes([data[i + 0x0C], data[i + 0x0D]]);
            let rated = u16::from_le_bytes([data[i + 0x15], data[i + 0x16]]);
            let configured = u16::from_le_bytes([data[i + 0x20], data[i + 0x21]]);
            if mem_size != 0
                && mem_size != 0xFFFF
                && (2400..20000).contains(&rated)
                && configured >= 1600
                && configured.saturating_add(200) < rated
            {
                worst = Some(match worst {
                    Some((c, r)) if c <= configured => (c, r),
                    _ => (configured, rated),
                });
            }
        }
        // Advance past formatted area + double-NUL string section.
        let mut j = i + len;
        let mut terminated = false;
        while j + 1 < data.len() {
            if data[j] == 0 && data[j + 1] == 0 {
                j += 2;
                terminated = true;
                break;
            }
            j += 1;
        }
        if !terminated {
            break;
        }
        i = j;
    }
    worst
}

/// Returns `(configured_mts, rated_mts)` across populated SMBIOS Type 17 DIMM slots,
/// picking the lowest active configured speed and highest rated speed when present.
pub(crate) fn parse_smbios_ram_speeds(data: &[u8]) -> Option<(u16, u16)> {
    let mut i = 0usize;
    let mut min_cfg: Option<u16> = None;
    let mut max_rated: Option<u16> = None;
    while i + 4 <= data.len() {
        let kind = data[i];
        let len = data[i + 1] as usize;
        if len < 4 || i + len > data.len() {
            break;
        }
        if kind == 17 && len >= 0x17 {
            let mem_size = u16::from_le_bytes([data[i + 0x0C], data[i + 0x0D]]);
            if mem_size != 0 && mem_size != 0xFFFF {
                let rated = u16::from_le_bytes([data[i + 0x15], data[i + 0x16]]);
                if (800..20000).contains(&rated) {
                    max_rated = Some(max_rated.map_or(rated, |r| r.max(rated)));
                }
                if len >= 0x22 {
                    let configured = u16::from_le_bytes([data[i + 0x20], data[i + 0x21]]);
                    if (800..20000).contains(&configured) {
                        min_cfg = Some(min_cfg.map_or(configured, |c| c.min(configured)));
                    }
                }
            }
        }
        let mut j = i + len;
        let mut terminated = false;
        while j + 1 < data.len() {
            if data[j] == 0 && data[j + 1] == 0 {
                j += 2;
                terminated = true;
                break;
            }
            j += 1;
        }
        if !terminated {
            break;
        }
        i = j;
    }
    match (min_cfg, max_rated) {
        (Some(c), Some(r)) => Some((c, r)),
        (Some(c), None) => Some((c, c)),
        (None, Some(r)) => Some((r, r)),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        parse_smbios_populated_dimms, parse_smbios_ram_below_rated, parse_smbios_ram_speeds,
    };

    fn type17(mem_size: u16, rated: u16, configured: u16, strings: &[u8]) -> Vec<u8> {
        let mut t = vec![0u8; 0x28];
        t[0] = 17;
        t[1] = t.len() as u8;
        t[0x0C..0x0E].copy_from_slice(&mem_size.to_le_bytes());
        t[0x15..0x17].copy_from_slice(&rated.to_le_bytes());
        t[0x20..0x22].copy_from_slice(&configured.to_le_bytes());
        if strings.is_empty() {
            t.extend_from_slice(&[0, 0]);
        } else {
            t.extend_from_slice(strings);
            t.push(0);
        }
        t
    }

    #[test]
    fn detects_xmp_off_and_picks_slowest_populated_dimm() {
        let mut table = Vec::new();
        // Type 0 header with a string section before Type 17 entries.
        table.extend_from_slice(&[0, 8, 0, 0, 0, 0, 0, 0]);
        table.extend_from_slice(b"BIOS\0\0");
        // Populated DIMM at rated speed (3200/3200): no warning.
        table.extend_from_slice(&type17(16384, 3200, 3200, b"DIMM_A1\0"));
        assert_eq!(parse_smbios_ram_below_rated(&table), None);

        // Add two underclocked DIMMs: 2666/3600 and 2133/3200 -> reports slowest (2133, 3200).
        table.extend_from_slice(&type17(16384, 3600, 2666, b"DIMM_A2\0"));
        table.extend_from_slice(&type17(16384, 3200, 2133, b"DIMM_B2\0"));
        assert_eq!(parse_smbios_ram_below_rated(&table), Some((2133, 3200)));
    }

    #[test]
    fn ignores_empty_and_unknown_size_slots() {
        let mut table = Vec::new();
        table.extend_from_slice(&type17(0, 3200, 2133, &[]));
        table.extend_from_slice(&type17(0xFFFF, 3200, 2133, &[]));
        assert_eq!(parse_smbios_ram_below_rated(&table), None);
    }

    #[test]
    fn ignores_out_of_range_configured_speeds_without_overflowing() {
        for configured in [u16::MAX - 100, u16::MAX] {
            let table = type17(16384, 3200, configured, &[]);
            assert_eq!(parse_smbios_ram_below_rated(&table), None);
        }
    }

    #[test]
    fn handles_truncated_and_malformed_tables_without_panicking() {
        assert_eq!(parse_smbios_ram_below_rated(&[]), None);
        assert_eq!(parse_smbios_ram_below_rated(&[17, 2, 0, 0]), None);
        assert_eq!(parse_smbios_ram_below_rated(&[17, 0x28, 0, 0, 0, 0]), None);
        // Valid Type 17 header without double-NUL terminator terminates cleanly.
        let mut unterminated = type17(16384, 3200, 2133, &[]);
        unterminated.pop();
        assert_eq!(parse_smbios_ram_below_rated(&unterminated), Some((2133, 3200)));
    }

    #[test]
    fn counts_single_channel_and_dual_channel_populated_dimm_slots() {
        let mut single = Vec::new();
        single.extend_from_slice(&type17(0, 0, 0, b"DIMM_A1\0"));
        single.extend_from_slice(&type17(16384, 6000, 4800, b"DIMM_A2\0"));
        single.extend_from_slice(&type17(0, 0, 0, b"DIMM_B1\0"));
        single.extend_from_slice(&type17(0, 0, 0, b"DIMM_B2\0"));
        assert_eq!(parse_smbios_populated_dimms(&single), (1, 4));

        single.extend_from_slice(&type17(16384, 6000, 4800, b"DIMM_B2_ALT\0"));
        assert_eq!(parse_smbios_populated_dimms(&single), (2, 5));
        assert_eq!(parse_smbios_ram_speeds(&single), Some((4800, 6000)));
    }
}
