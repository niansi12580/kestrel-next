//! One row of aggregate counters, never scene pixels. A single readback buffer
//! per generator. Read only on a subsequent frame after the existing present
//! fence completes. No extra queue signal, no CPU wait and no per-frame Map.
use super::*;

pub(super) struct Probe {
    buffer: ID3D12Resource,
    pending: Option<(ID3D12Fence, u64, u64)>,
}

impl Probe {
    pub(super) fn new(device: &ID3D12Device) -> Option<Self> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 256,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        // SAFETY: a private readback allocation, one aligned row.
        unsafe {
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_READBACK,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
        }
        .ok()?;
        Some(Self {
            buffer: buffer?,
            pending: None,
        })
    }
    pub(super) fn ready(&self) -> bool {
        self.pending.is_none()
    }

    pub(super) fn record(
        &mut self,
        list: &ID3D12GraphicsCommandList7,
        counters: &ID3D12Resource,
        fence: &ID3D12Fence,
        until: u64,
        frame: u64,
    ) {
        if !self.ready() {
            return;
        }
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: UINT,
                Width: 16,
                Height: 1,
                Depth: 1,
                RowPitch: 256,
            },
        };
        // SAFETY: the 16x1 R32_UINT texture is in COMMON after the resolve.
        // Both objects belong to the feature kept on this flight until its fence.
        unsafe {
            let at = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: kind,
                Anonymous: what,
            };
            let src = at(
                counters,
                D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: 0,
                },
            );
            let dst = at(
                &self.buffer,
                D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: footprint,
                },
            );
            old(
                list,
                &[counters],
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            old(
                list,
                &[counters],
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COMMON,
            );
        }
        self.pending = Some((fence.clone(), until, frame));
    }

    pub(super) fn take(&mut self) -> Option<(u64, [u32; 16])> {
        let (fence, until, frame) = self.pending.as_ref()?;
        // SAFETY: a nonblocking query on a retained fence. UINT64_MAX means device loss.
        let done = unsafe { fence.GetCompletedValue() };
        if done < *until || done == u64::MAX {
            return None;
        }
        let frame = *frame;
        self.pending = None;
        let mut ptr = std::ptr::null_mut();
        let read = D3D12_RANGE { Begin: 0, End: 64 };
        // SAFETY: only the 64 bytes that were just completed. No CPU writes.
        unsafe {
            self.buffer.Map(0, Some(&read), Some(&mut ptr)).ok()?;
            let result = if ptr.is_null() {
                None
            } else {
                Some((frame, ptr.cast::<[u32; 16]>().read_unaligned()))
            };
            self.buffer.Unmap(0, Some(&D3D12_RANGE::default()));
            result
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some((frame, c)) = self.take() else {
            return false;
        };
        let (w, h) = if c[2] >= c[0] && c[3] >= c[1] {
            (c[2] - c[0] + 1, c[3] - c[1] + 1)
        } else {
            (0, 0)
        };
        let velocity = |v: u32| if v == 0 { -1. } else { (v - 1) as f32 / 10. };
        tracing::info!(
            "KN_NATIVE_CAR_SAMPLE frame={frame} box={w}x{h} step=8 stencil={} body={} seed={} covered={} car_px={:.1} road_px={:.1} rear={} shade={} fixed_rear={} fixed_shade={} paint_kept={} edge_changes={}",
            c[4],
            c[5],
            c[6],
            c[7],
            velocity(c[8]),
            velocity(c[9]),
            c[10],
            c[11],
            c[12],
            c[13],
            c[14],
            c[15]
        );
        true
    }
}
