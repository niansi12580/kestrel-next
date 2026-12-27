//! FSR 3.1.6, Native: run Kestrel's existing vehicle mask, bumper and road
//! reconstruction after interpolation, before UI composition. All scratch
//! textures and descriptors are owned by the generator. The display list
//! retains the generator through its fence. The real image is never a UAV.
use super::{
    card,
    dlssg::For,
    fsr::generated::{Work, old},
    generate::{self, Said},
    passes::{self, Is, Pass},
};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};

const CODE: [&[u8]; 8] = [
    include_bytes!("../../shaders/kn-car-0.dxil"),
    include_bytes!("../../shaders/kn-car-1.dxil"),
    include_bytes!("../../shaders/kn-car-2.dxil"),
    include_bytes!("../../shaders/kn-car-3.dxil"),
    include_bytes!("../../shaders/kn-car-4.dxil"),
    include_bytes!("../../shaders/kn-car-5.dxil"),
    include_bytes!("../../shaders/kn-car-6.dxil"),
    include_bytes!("../../shaders/kn-car-7.dxil"),
];
const RGBA: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const UINT: DXGI_FORMAT = DXGI_FORMAT_R32_UINT;
const VEC: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;
const STEPS: [usize; 13] = [0, 1, 2, 3, 2, 3, 2, 3, 2, 3, 5, 6, 4];
#[path = "kn_counts.rs"]
mod counts;

pub(super) struct Car {
    device: ID3D12Device,
    of: For,
    mask: Vec<Pass>,
    resolve: Pass,
    marks: [ID3D12Resource; 2],
    field: ID3D12Resource,
    seed: ID3D12Resource,
    bounds: ID3D12Resource,
    previous: ID3D12Resource,
    write: usize,
    lens: Option<f32>,
    valid: u64,
    warned: bool,
    probe: Option<counts::Probe>,
    samples: u64,
    collect: bool,
}

fn layout(of: For) -> bool {
    of.format == RGBA
        && of
            .render
            .iter()
            .zip(of.size)
            .all(|(&r, d)| (16..=4096).contains(&r) && (r..=4096).contains(&d))
}
fn usable(s: &Said, of: For) -> bool {
    s.render == of.render
        && s.vectors_size == s.render
        && s.vectors_scale.iter().all(|v| v.is_finite())
        && s.fov > 0.01
        && s.fov < 3.1
}
fn size_of_image(d: D3D12_RESOURCE_DESC, size: [u32; 2]) -> bool {
    d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.Width == u64::from(size[0])
        && d.Height == size[1]
        && d.MipLevels == 1
        && d.DepthOrArraySize == 1
        && d.SampleDesc.Count == 1
        && !d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
}

impl Car {
    pub(super) fn for_frame(device: &ID3D12Device, of: For, provider: &str) -> Option<Self> {
        if !crate::engine::budget::kn_hud()
            || provider != "3.1.6"
            || card::radeon() != Some(card::Radeon::Rdna3)
            || !layout(of)
        {
            return None;
        }
        let need = 4 * u64::from(of.size[0]) * u64::from(of.size[1])
            + 12 * u64::from(of.render[0]) * u64::from(of.render[1]);
        if !card::memory()
            .is_some_and(|[used, max, _]| max.saturating_sub(used) > need + (256 << 20))
        {
            tracing::warn!("KN_NATIVE_CAR bypass=budget");
            return None;
        }
        Self::new(device, of)
            .inspect_err(|why| tracing::warn!("KN_NATIVE_CAR bypass=init error={why}"))
            .ok()
    }

    fn new(device: &ID3D12Device, of: For) -> Result<Self, String> {
        if !layout(of) {
            return Err("Unsupported picture layout".into());
        }
        let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
            Format: RGBA,
            ..Default::default()
        };
        // SAFETY: exact Windows format-query structure.
        unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&raw mut support).cast(),
                size_of_val(&support) as u32,
            )
        }
        .map_err(|_| "No format information")?;
        if !support
            .Support2
            .contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE)
        {
            return Err("No in-place RGBA8 access".into());
        }
        let mask = CODE[..7]
            .iter()
            .map(|code| Pass::new(device, code, 17, 4, 4))
            .collect::<Result<Vec<_>, _>>()?;
        let resolve = Pass::new(device, CODE[7], 21, 6, 2)?;
        let mark = || passes::texture(device, of.render, UINT);
        let made = Self {
            device: device.clone(),
            of,
            mask,
            resolve,
            marks: [mark()?, mark()?],
            field: passes::texture(device, of.render, VEC)?,
            seed: passes::texture(device, [1, 1], UINT)?,
            bounds: passes::texture(device, [16, 1], UINT)?,
            previous: generate::texture(
                device,
                &generate::plain(of.size, RGBA, D3D12_RESOURCE_FLAG_NONE),
            )?,
            write: 0,
            lens: None,
            valid: 0,
            warned: false,
            probe: counts::Probe::new(device),
            samples: 0,
            collect: false,
        };
        tracing::info!(
            "KN_NATIVE_CAR ready=chase-v2 shadow=true rim=true scene_only=true edge=warp-v1 grid={:?}",
            of.render
        );
        Ok(made)
    }

    pub(super) fn record(
        &mut self,
        list: &ID3D12GraphicsCommandList7,
        work: &Work<'_>,
        clean: bool,
        fence: &ID3D12Fence,
        until: u64,
    ) {
        if let Some(probe) = &mut self.probe
            && probe.poll()
        {
            self.samples += 1;
        }
        let c = &work.inputs.copies;
        let s = &work.inputs.said;
        if !clean || work.into.len() != 1 || !usable(s, self.of) || work.bright {
            self.lens = None;
            if !self.warned {
                self.warned = true;
                tracing::warn!(
                    "KN_NATIVE_CAR bypass=input clean={clean} render={:?} mv={:?} fov={} bright={}",
                    s.render,
                    s.vectors_size,
                    s.fov,
                    work.bright
                );
            }
            return;
        }
        let out = &work.into[0];
        let current = work.picture;
        // SAFETY: these references belong to the flight that owns this command list.
        let [dd, mv, src, dst] =
            [&c.depth, &c.vectors, current, out].map(|r| unsafe { r.GetDesc() });
        if dd.Format != DXGI_FORMAT_R32G8X24_TYPELESS
            || !size_of_image(dd, self.of.render)
            || !matches!(
                mv.Format,
                DXGI_FORMAT_R16G16_FLOAT | DXGI_FORMAT_R16G16_TYPELESS
            )
            || !size_of_image(mv, self.of.render)
            || ![src, dst]
                .into_iter()
                .all(|d| d.Format == RGBA && size_of_image(d, self.of.size))
            || !dst
                .Flags
                .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
            || current == out
        {
            self.lens = None;
            if !self.warned {
                self.warned = true;
                tracing::warn!(
                    "KN_NATIVE_CAR bypass=layout depth={} motion={} from={} into={}",
                    dd.Format.0,
                    mv.Format.0,
                    src.Format.0,
                    dst.Format.0
                );
            }
            return;
        }
        let reset =
            work.reset || work.earlier.is_none() || !(0.0..=160.0).contains(&work.milliseconds);
        self.collect = self.lens.is_some()
            && !reset
            && self.valid.is_multiple_of(120)
            && self.probe.as_ref().is_some_and(counts::Probe::ready);
        self.draw(list, s, &c.depth, &c.vectors, current, out, reset);
        if self.collect
            && let Some(probe) = &mut self.probe
        {
            probe.record(list, &self.bounds, fence, until, self.valid);
        }
        self.collect = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        list: &ID3D12GraphicsCommandList7,
        s: &Said,
        depth: &ID3D12Resource,
        mv: &ID3D12Resource,
        current: &ID3D12Resource,
        out: &ID3D12Resource,
        reset: bool,
    ) {
        let prior = self.lens.filter(|_| !reset);
        let zoom = prior.map_or(1.0, |f| {
            ((f * 0.5).tan() / (s.fov * 0.5).tan()).clamp(0.9, 1.1)
        });
        let [w, h] = s.render;
        let [x, y] = self.of.size;
        let [vx, vy] = s.vectors_size;
        let [mx, my] = s.vectors_scale.map(|v| {
            if v == 0.0 {
                1.0f32.to_bits()
            } else {
                v.to_bits()
            }
        });
        let unit = 1.0 / w.max(h) as f32;
        let k = [
            w,
            h,
            vx,
            vy,
            mx,
            my,
            0x40,
            0x43,
            0x42,
            u32::from(s.inverted),
            u32::from(prior.is_some()),
            (0.49 * unit).to_bits(),
            unit.to_bits(),
            1,
            zoom.to_bits(),
            1,
            u32::from(self.collect),
        ];
        let (mark, before) = (&self.marks[self.write], &self.marks[1 - self.write]);
        let seen = [
            Some((depth, DXGI_FORMAT_X32_TYPELESS_G8X24_UINT)),
            Some((mv, VEC)),
            Some((depth, DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS)),
            Some((before, UINT)),
        ];
        let targets = [
            (mark, UINT),
            (&self.field, VEC),
            (&self.seed, UINT),
            (&self.bounds, UINT),
        ];
        for r in [depth, mv, before] {
            passes::turn(list, r, Is::Home, Is::Read);
        }
        for (r, _) in targets {
            passes::turn(list, r, Is::Home, Is::Written);
        }
        for (i, pass) in STEPS.into_iter().enumerate() {
            if i != 0 {
                // The previous pass updates a UAV read or modified by this one.
                // SAFETY: global UAV ordering only, no layout change.
                unsafe {
                    let sync = D3D12_BARRIER_SYNC_COMPUTE_SHADING;
                    let access = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
                    let all = D3D12_GLOBAL_BARRIER {
                        SyncBefore: sync,
                        SyncAfter: sync,
                        AccessBefore: access,
                        AccessAfter: access,
                    };
                    list.Barrier(&[D3D12_BARRIER_GROUP {
                        Type: D3D12_BARRIER_TYPE_GLOBAL,
                        NumBarriers: 1,
                        Anonymous: D3D12_BARRIER_GROUP_0 {
                            pGlobalBarriers: &all,
                        },
                    }]);
                }
            }
            let groups = match pass {
                2 => [h, 1],
                3 => [w, 1],
                _ => [w.div_ceil(8), h.div_ceil(8)],
            };
            self.mask[pass].run(&self.device, list, &k, &seen, &targets, groups);
        }
        for r in [depth, before] {
            passes::turn(list, r, Is::Read, Is::Home);
        }
        for (r, _) in targets {
            passes::turn(list, r, Is::Written, Is::Home);
        }
        if prior.is_some() {
            let r = [
                x,
                y,
                0,
                0,
                x,
                y,
                w,
                h,
                vx,
                vy,
                mx,
                my,
                1,
                1,
                2, // Native: handle half-frame coverage before the vehicle path.
                0,
                0,
                zoom.to_bits(),
                1,
                1,
                u32::from(self.collect),
            ];
            // t0 is unused by the in-place shader; t1 and t2 are always real pictures.
            let inputs = [
                Some((&self.previous, RGBA)),
                Some((&self.previous, RGBA)),
                Some((current, RGBA)),
                Some((current, RGBA)),
                Some((&self.field, VEC)),
                Some((mv, VEC)),
            ];
            for v in [current, &self.previous, &self.field] {
                passes::turn(list, v, Is::Home, Is::Read);
            }
            passes::turn(list, out, Is::Home, Is::Written);
            passes::turn(list, &self.bounds, Is::Home, Is::Written);
            self.resolve.run(
                &self.device,
                list,
                &r,
                &inputs,
                &[(out, RGBA), (&self.bounds, UINT)],
                [x.div_ceil(8), y.div_ceil(8)],
            );
            passes::turn(list, out, Is::Written, Is::Home);
            passes::turn(list, &self.bounds, Is::Written, Is::Home);
            for v in [current, &self.previous, &self.field] {
                passes::turn(list, v, Is::Read, Is::Home);
            }
            self.valid += 1;
            if self.valid == 1 || self.valid.is_multiple_of(1200) {
                tracing::info!(
                    "KN_NATIVE_CAR resolved={} provider=3.1.6 source=stencil+motion+depth generated_only=true",
                    self.valid
                );
            }
        }
        passes::turn(list, mv, Is::Read, Is::Home);
        // SAFETY: equally sized RGBA8 resources. COMMON is the handshake point
        // between the older SDK barriers and enhanced compute barriers.
        unsafe {
            let home = D3D12_RESOURCE_STATE_COMMON;
            let from = D3D12_RESOURCE_STATE_COPY_SOURCE;
            let to = D3D12_RESOURCE_STATE_COPY_DEST;
            old(list, &[current], home, from);
            old(list, &[&self.previous], home, to);
            list.CopyResource(&self.previous, current);
            old(list, &[&self.previous], to, home);
            old(list, &[current], from, home);
        }
        self.write = 1 - self.write;
        self.lens = Some(s.fov);
    }
}

#[cfg(test)]
#[path = "kn_car_tests.rs"]
mod kn_lab_car;

#[cfg(test)]
pub(super) fn edge_test(
    gpu: &super::testgpu::Gpu,
    s: &Said,
    current: &ID3D12Resource,
    mv: &ID3D12Resource,
    out: &ID3D12Resource,
    silhouette: Option<windows::Win32::Foundation::RECT>,
) {
    let mut car = Car::new(
        &gpu.device,
        For {
            size: s.render,
            render: s.render,
            format: RGBA,
        },
    )
    .unwrap();
    let depth = generate::texture(
        &gpu.device,
        &generate::plain(
            s.render,
            DXGI_FORMAT_R32G8X24_TYPELESS,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
        ),
    )
    .unwrap();
    // SAFETY: the private DSV is either empty or carries the known silhouette
    // of the camera-test car. Both probes use the exact same SDK output.
    unsafe {
        let heap: ID3D12DescriptorHeap = gpu
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                NumDescriptors: 1,
                ..Default::default()
            })
            .unwrap();
        let view = heap.GetCPUDescriptorHandleForHeapStart();
        gpu.device.CreateDepthStencilView(
            &depth,
            Some(&D3D12_DEPTH_STENCIL_VIEW_DESC {
                Format: DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
                ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
                ..Default::default()
            }),
            view,
        );
        gpu.run(|l| {
            old(
                l,
                &[&depth],
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
            );
            l.ClearDepthStencilView(
                view,
                D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL,
                0.01,
                0,
                None,
            );
            if let Some(rect) = silhouette {
                l.ClearDepthStencilView(
                    view,
                    D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL,
                    0.20,
                    0x42,
                    Some(&[rect]),
                );
            }
            old(
                l,
                &[&depth],
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
                D3D12_RESOURCE_STATE_COMMON,
            );
        });
    }
    gpu.run(|l| car.draw(l, s, &depth, mv, current, out, true));
    car.collect = true;
    gpu.run(|l| car.draw(l, s, &depth, mv, current, out, false));
}
