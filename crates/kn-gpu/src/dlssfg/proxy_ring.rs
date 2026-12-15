//! FSR's swap-chain thread may still sample a previous HUD-less color
//! after the prepare list completes. It must not see the next frame's UI.
//! These are private inputs, not swap-chain buffers or generated frames.
use super::{D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, ID3D12Resource, describe, texture};
use crate::cardmem::Figures;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const DEPTH: usize = 4;
const MIB: u64 = 1 << 20;

fn capacity(bytes: u64, figures: Option<Figures>) -> usize {
    let Some(f) = figures else { return 1 };
    if bytes == 0 || bytes == u64::MAX {
        return 1;
    }
    let reserve = if f.budget < 10 << 30 { 384 * MIB } else { 192 * MIB };
    let free = f.target().saturating_sub(f.used).saturating_sub(reserve);
    (free / bytes).clamp(1, DEPTH as u64) as usize
}

pub(super) struct Ring {
    key: (u64, u32, i32),
    slots: Vec<ID3D12Resource>,
    serial: AtomicUsize,
    legacy: bool,
}

impl Ring {
    pub(super) fn make(source: &ID3D12Resource) -> Option<Self> {
        let legacy = !crate::fsrfg::tested_proxy()
            || crate::host::on_wine()
            || crate::vr::enabled()
            || crate::host::host_amd_gen() != Some(crate::amdgen::AmdGen::Rdna3)
            || !crate::drive::allowed("KN_FG_HUD_RING");
        Self::with_policy(source, legacy)
    }

    fn with_policy(source: &ID3D12Resource, legacy: bool) -> Option<Self> {
        let (desc, key) = describe(source);
        let host = crate::host::host()?;
        // SAFETY: same plain 2D descriptor as the existing pre-HUD copy.
        let bytes = unsafe { host.device.GetResourceAllocationInfo(0, &[desc]).SizeInBytes };
        let desired = if legacy { 1 } else { capacity(bytes, crate::cardmem::figures()) };
        let mut slots = Vec::with_capacity(desired);
        for _ in 0..desired {
            let Some(next) = texture(&desc, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE) else { break };
            slots.push(next);
        }
        if slots.is_empty() {
            return None;
        }
        tracing::info!(
            width = key.0,
            height = key.1,
            format = key.2,
            slots = slots.len(),
            desired,
            legacy,
            per_slot_bytes = bytes,
            "FSR proxy HUD-less inputs"
        );
        Some(Self { key, slots, serial: AtomicUsize::new(0), legacy })
    }

    pub(super) fn matches(&self, source: &ID3D12Resource) -> bool {
        describe(source).1 == self.key
    }

    /// Called by the serialized presenter exactly once per prepared frame.
    /// In a reduced ring, finish prior presents at reuse rather than
    /// silently overwriting an in-flight input. Never advance on failure.
    pub(super) fn next(&self) -> Result<&ID3D12Resource, u32> {
        let serial = self.serial.load(Relaxed);
        let (index, drain) = select(serial, self.slots.len(), self.legacy);
        if drain {
            crate::fsrfg::wait_for_presents()?;
        }
        self.serial.store(serial.wrapping_add(1), Relaxed);
        Ok(&self.slots[index])
    }
}

fn select(serial: usize, slots: usize, legacy: bool) -> (usize, bool) {
    let i = serial % slots;
    (i, !legacy && slots < DEPTH && i == 0 && serial != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headroom_accounts_for_the_actual_texture_and_never_allocates_more_than_four() {
        let f = |gb: u64, used: u64| Some(Figures { budget: gb << 30, system: gb << 30, used });
        assert_eq!(capacity(32 * MIB, f(22, 15 << 30)), 4);
        assert_eq!(capacity(32 * MIB, f(6, 6 << 30)), 1);
        let mut mid = f(8, 0).unwrap();
        mid.used = mid.target() - 384 * MIB - 65 * MIB;
        assert_eq!(capacity(32 * MIB, Some(mid)), 2);
        assert_eq!(capacity(64 * MIB, Some(mid)), 1);
        assert_eq!(capacity(32 * MIB, None), 1);
        assert_eq!(capacity(0, f(22, 0)), 1);
        assert_eq!(capacity(u64::MAX, f(22, 0)), 1);
    }

    #[test]
    fn normal_ring_rotates_and_constrained_ring_drains_only_at_reuse() {
        for i in 0..32 {
            assert_eq!(select(i, 4, false), (i % 4, false));
            assert_eq!(select(i, 2, false), (i % 2, i > 0 && i % 2 == 0));
            assert_eq!(select(i, 1, false), (0, i > 0));
            assert_eq!(select(i, 1, true), (0, false));
        }
    }

    #[test]
    #[ignore = "D3D12 private texture and state round trip; no game or FG runtime needed"]
    fn proxy_ring_rotates_real_textures() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::core::Interface;
        let host = crate::host::host().expect("GPU");
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 3840,
            Height: 2160,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let src = texture(&desc, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
        // No swap chain in this allocation-only test. Exercise the full
        // path explicitly, and check the opt-out stays on a single slot.
        let original = Ring::make(&src).unwrap();
        assert!(original.legacy);
        assert_eq!(original.slots.len(), 1);
        drop(original);
        let ring = Ring::with_policy(&src, false).unwrap();
        assert!(ring.matches(&src));
        assert_eq!(ring.slots.len(), 4);
        let mut pointers = Vec::new();
        for _ in 0..12 {
            let list = host.new_list().unwrap();
            let slot = ring.next().unwrap();
            pointers.push(slot.as_raw());
            super::super::copy_proxy_color(&list.list, &src, slot);
            list.close();
            host.execute(&[&list]);
        }
        assert_eq!(pointers[0..8], pointers[4..12]);
        assert_eq!(pointers.into_iter().collect::<std::collections::HashSet<_>>().len(), 4);
        desc.Width = 1920;
        assert!(!ring.matches(&texture(&desc, D3D12_RESOURCE_STATE_COPY_DEST).unwrap()));
        desc.Width = 3840;
        desc.Format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        assert!(!ring.matches(&texture(&desc, D3D12_RESOURCE_STATE_COPY_DEST).unwrap()));
        // SAFETY: live D3D12 device, query only.
        unsafe { host.device.GetDeviceRemovedReason() }.unwrap();
        eprintln!("PASS 12 4K copies, 4 unique slots, size/format mismatches rejected");
    }
}
