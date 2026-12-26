//! Post-interpolation D3D12 compute pass (`resolve.hlsl`) for stock FSR 3.1
//! frame generation: applies car disocclusion anti-smear, car shadow edge
//! stabilization, and screen-edge / bottom-edge handover & fade directly to the
//! generated frame without requiring build-time FidelityFX SDK source patching.

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::mask::{Table, Tables, motion_view, sane_fov, uav_texture, zoom};
use crate::host::transition;

const SOURCE: &str = include_str!("resolve.hlsl");

/// t0-t5: gen_copy, prev_scene, curr_scene, curr_backbuffer, field, motion; u0: output.
const SRVS: u32 = 6;
const UAVS: u32 = 1;
const TABLE: u32 = 8;
const TABLES: u32 = 32;

const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct ResolveSettings {
    display_size: [u32; 2],
    rect_base: [u32; 2],
    rect_size: [u32; 2],
    render_size: [u32; 2],
    vectors_size: [u32; 2],
    motion_scale: [f32; 2],
    car_fix: u32,
    shadow_fix: u32,
    edge_fix: u32,
    has_hudless: u32,
    hud_in_picture: u32,
    zoom: f32,
    hold_rim: u32,
    chase_layer: u32,
}
const SETTINGS: u32 = (size_of::<ResolveSettings>() / 4) as u32;
const _: () = assert!(size_of::<ResolveSettings>() == 80);

struct Shared {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    tables: Tables,
    dummy_field: ID3D12Resource,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

fn shared(device: &ID3D12Device, inplace: bool) -> Result<&'static Shared, String> {
    static COPIED: OnceLock<Result<Shared, String>> = OnceLock::new();
    static IN_PLACE: OnceLock<Result<Shared, String>> = OnceLock::new();
    let slot = if inplace { &IN_PLACE } else { &COPIED };
    slot.get_or_init(|| Shared::new(device, inplace)).as_ref().map_err(Clone::clone)
}

const IN_PLACE_SOURCE: &str = concat!("#define KN_RESOLVE_IN_PLACE 1\n", include_str!("resolve.hlsl"));

impl Shared {
    fn new(device: &ID3D12Device, inplace: bool) -> Result<Shared, String> {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, SRVS, 0),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, UAVS, SRVS),
        ];
        let params = [
            crate::host::root_param_constants(0, SETTINGS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let root_desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: `root_desc` points at live stack data; blob bytes are consumed before drop.
        let root: ID3D12RootSignature = unsafe {
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&root_desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature ({e})"))?;
            let blob = blob.ok_or_else(|| "empty root signature blob".to_owned())?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            device.CreateRootSignature(0, bytes).map_err(|e| format!("its root signature ({e})"))?
        };
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: plain heap creation.
        let views: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: TABLE * TABLES,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        }
        .map_err(|e| format!("its heap ({e})"))?;
        let source = if inplace { IN_PLACE_SOURCE } else { SOURCE };
        let code = crate::host::compile(source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .map_err(|e| format!("resolve shader did not compile ({e})"))?;
        // SAFETY: live root signature and shader bytecode through the call.
        let pipeline = unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        }
        .map_err(|e| format!("resolve pipeline ({e})"))?;
        let dummy_field = uav_texture([1, 1], DXGI_FORMAT_R16G16_FLOAT, REST, "dummy car field")?;
        // SAFETY: plain queries on live heap and device.
        unsafe {
            Ok(Shared {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                root,
                pipeline,
                tables: Tables::new(TABLES, TABLE),
                dummy_field,
            })
        }
    }
}

fn non_srgb(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => DXGI_FORMAT_B8G8R8A8_UNORM,
        other => other,
    }
}

/// Whether shaders on the host can sample `format` and store to it through
/// a typed unordered access view.
fn usable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    // SAFETY: plain feature query into a struct of matching size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
        && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
}

fn srv_texture(size: [u32; 2], format: DXGI_FORMAT, what: &str) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0].max(1)),
        Height: size[1].max(1),
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_NONE,
        ..Default::default()
    };
    crate::dlssfg::texture(&desc, REST).ok_or_else(|| format!("{what} could not be made"))
}

pub(crate) struct Frame<'a> {
    /// Stock FSR 3.1's generated output texture, in `UNORDERED_ACCESS` state.
    pub output: &'a ID3D12Resource,
    /// Current real frame's full picture (`pictures.kept`), in `NON_PIXEL_SHADER_RESOURCE` state.
    pub backbuffer: &'a ID3D12Resource,
    /// Current real frame's HUD-less colour if captured, in `NON_PIXEL_SHADER_RESOURCE` state.
    pub hudless: Option<&'a ID3D12Resource>,
    /// Whether separate UI planes exist (`!over.is_empty()`), meaning `backbuffer` itself is HUD-free.
    pub separate_ui_planes: bool,
    /// Encoded car/shadow field from [`super::mask::Mask`], if car fix ran this frame.
    pub field: Option<&'a ID3D12Resource>,
    /// Current frame's motion vectors copy, in `NON_PIXEL_SHADER_RESOURCE` state.
    pub vectors: &'a ID3D12Resource,
    pub display_size: [u32; 2],
    pub rect: [i32; 4],
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub fov: f32,
    pub zoom: Option<f32>,
    pub reset: bool,
    pub car_fix: bool,
    pub shadow_fix: bool,
    pub edge_fix: bool,
    pub hold_rim: bool,
    pub chase_layer: bool,
}

pub(crate) struct Resolve {
    size: [u32; 2],
    format: DXGI_FORMAT,
    gen_copy: Option<ID3D12Resource>,
    prev_scene: ID3D12Resource,
    prev_valid: bool,
    fov_before: Option<f32>,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Resolve {}

impl Resolve {
    pub(crate) fn new(size: [u32; 2], format: DXGI_FORMAT) -> Result<Resolve, String> {
        Self::make(size, format, false)
    }

    pub(crate) fn new_proxy(size: [u32; 2], format: DXGI_FORMAT) -> Result<Resolve, String> {
        Self::make(size, format, true)
    }

    fn make(size: [u32; 2], format: DXGI_FORMAT, inplace: bool) -> Result<Resolve, String> {
        let host = crate::host::host().ok_or("no host device")?;
        let view_format = non_srgb(format);
        if !usable(&host.device, view_format) {
            return Err(format!("format {} does not support shader sample + typed UAV store", view_format.0));
        }
        if inplace {
            let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: view_format, ..Default::default() };
            // SAFETY: feature query writes the given structure only.
            let result = unsafe {
                host.device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
            };
            if result.is_err() || support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD.0 == 0 {
                return Err("proxy format does not support typed UAV load".into());
            }
        }
        shared(&host.device, inplace)?;
        Ok(Resolve {
            size,
            format: view_format,
            gen_copy: if inplace { None } else { Some(srv_texture(size, view_format, "generated frame copy")?) },
            prev_scene: srv_texture(size, view_format, "previous scene copy")?,
            prev_valid: false,
            fov_before: None,
        })
    }

    pub(crate) fn matches(&self, size: [u32; 2], format: DXGI_FORMAT) -> bool {
        self.size == size && self.format == non_srgb(format)
    }

    pub(crate) fn reset(&mut self) {
        self.prev_valid = false;
        self.fov_before = None;
    }

    /// Records the post-interpolation car/shadow/edge resolve pass onto `list`
    /// (when a valid previous frame exists and `!f.reset`), then updates
    /// `prev_scene` with the current frame's scene colour for the next frame.
    pub(crate) fn record(&mut self, list: &ID3D12GraphicsCommandList, f: &Frame) -> Result<Option<Table>, String> {
        let host = crate::host::host().ok_or("no host device")?;
        let device = &host.device;
        let shared = shared(device, self.gen_copy.is_none())?;
        if f.display_size != self.size {
            return Err(format!("display size {:?} does not match resolve {:?}", f.display_size, self.size));
        }
        let curr_scene = f.hudless.unwrap_or(f.backbuffer);
        // SAFETY: live D3D12 resources.
        let (out_desc, back_desc, scene_desc, vec_desc) = unsafe {
            (f.output.GetDesc(), f.backbuffer.GetDesc(), curr_scene.GetDesc(), f.vectors.GetDesc())
        };
        let same_dims = |d: &D3D12_RESOURCE_DESC| d.Width == u64::from(self.size[0]) && d.Height == self.size[1];
        if !same_dims(&out_desc) || !same_dims(&back_desc) || !same_dims(&scene_desc) {
            return Err("picture dimensions do not match resolve textures".to_owned());
        }
        let motion_format =
            motion_view(vec_desc.Format).ok_or_else(|| format!("motion vectors of format {}", vec_desc.Format.0))?;
        if vec_desc.Width < u64::from(f.vectors_size[0]) || vec_desc.Height < f.vectors_size[1] {
            return Err("motion vectors smaller than vectors_size".to_owned());
        }

        if f.reset {
            self.prev_valid = false;
            self.fov_before = None;
        }
        let computed_zoom = self.fov_before.map_or(1.0, |before| zoom(before, f.fov));
        self.fov_before = sane_fov(f.fov).then_some(f.fov);
        let frame_zoom = f.zoom.unwrap_or(computed_zoom);

        let rx = f.rect[0].clamp(0, self.size[0] as i32) as u32;
        let ry = f.rect[1].clamp(0, self.size[1] as i32) as u32;
        let rw = f.rect[2].max(0) as u32;
        let rh = f.rect[3].max(0) as u32;
        let rw = rw.min(self.size[0].saturating_sub(rx));
        let rh = rh.min(self.size[1].saturating_sub(ry));

        let mut held_table = None;
        if self.prev_valid && !f.reset && rw > 0 && rh > 0 && (f.car_fix || f.edge_fix) {
            let car_active = f.car_fix && f.field.is_some();
            let field_res = f.field.unwrap_or(&shared.dummy_field);
            let has_hudless = f.hudless.is_some();
            let hud_in_picture = !has_hudless && !f.separate_ui_planes;
            let settings = ResolveSettings {
                display_size: self.size,
                rect_base: [rx, ry],
                rect_size: [rw, rh],
                render_size: [f.render[0].max(1), f.render[1].max(1)],
                vectors_size: [f.vectors_size[0].max(1), f.vectors_size[1].max(1)],
                motion_scale: f.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
                car_fix: u32::from(car_active),
                shadow_fix: u32::from(car_active && f.shadow_fix),
                edge_fix: u32::from(f.edge_fix),
                has_hudless: u32::from(has_hudless),
                hud_in_picture: u32::from(hud_in_picture),
                zoom: frame_zoom,
                hold_rim: u32::from(car_active && f.hold_rim && !hud_in_picture),
                chase_layer: u32::from(car_active && f.chase_layer && !hud_in_picture),
            };

            let held = shared.tables.take().ok_or("every resolve descriptor table is still in flight")?;
            let slot = held.slot;
            let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: shared.cpu + ((slot + at) * shared.step) as usize };
            let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: shared.gpu + u64::from(slot * shared.step) };
            let srv = |resource: &ID3D12Resource, format: DXGI_FORMAT, at: u32| {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: 0, ..Default::default() },
                    },
                };
                // SAFETY: live resource and descriptor slot owned by `held`.
                unsafe { device.CreateShaderResourceView(resource, Some(&desc), cpu(at)) };
            };
            let uav = |resource: &ID3D12Resource, format: DXGI_FORMAT, at: u32| {
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
                };
                // SAFETY: live resource and descriptor slot owned by `held`.
                unsafe { device.CreateUnorderedAccessView(resource, None::<&ID3D12Resource>, Some(&desc), cpu(at)) };
            };
            srv(self.gen_copy.as_ref().unwrap_or(&self.prev_scene), self.format, 0);
            srv(&self.prev_scene, self.format, 1);
            srv(curr_scene, self.format, 2);
            srv(f.backbuffer, self.format, 3);
            srv(field_res, DXGI_FORMAT_R16G16_FLOAT, 4);
            srv(f.vectors, motion_format, 5);
            uav(f.output, self.format, 6);

            let uav_barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
            // SAFETY: open command list; resources start and end in their documented states.
            unsafe {
                if let Some(copy) = self.gen_copy.as_ref() {
                    list.ResourceBarrier(&[
                        transition(f.output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
                        transition(copy, REST, D3D12_RESOURCE_STATE_COPY_DEST),
                    ]);
                    list.CopyResource(copy, f.output);
                    list.ResourceBarrier(&[
                        transition(f.output, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                        transition(copy, D3D12_RESOURCE_STATE_COPY_DEST, REST),
                    ]);
                } else {
                    // The SDK wrote this UAV immediately before this pass.
                    list.ResourceBarrier(std::slice::from_ref(&uav_barrier));
                }
                list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
                list.SetComputeRootSignature(&shared.root);
                list.SetPipelineState(&shared.pipeline);
                list.SetComputeRoot32BitConstants(0, SETTINGS, (&raw const settings).cast(), 0);
                list.SetComputeRootDescriptorTable(1, table);
                list.Dispatch(self.size[0].div_ceil(8), self.size[1].div_ceil(8), 1);
                list.ResourceBarrier(std::slice::from_ref(&uav_barrier));
            }
            held_table = Some(held);
        }

        // Save this real frame's scene colour for the next generated frame.
        // SAFETY: `curr_scene` is in `NON_PIXEL_SHADER_RESOURCE` and restored to it;
        // `self.prev_scene` is no longer read after the dispatch barrier above.
        unsafe {
            list.ResourceBarrier(&[
                transition(curr_scene, REST, D3D12_RESOURCE_STATE_COPY_SOURCE),
                transition(&self.prev_scene, REST, D3D12_RESOURCE_STATE_COPY_DEST),
            ]);
            list.CopyResource(&self.prev_scene, curr_scene);
            list.ResourceBarrier(&[
                transition(curr_scene, D3D12_RESOURCE_STATE_COPY_SOURCE, REST),
                transition(&self.prev_scene, D3D12_RESOURCE_STATE_COPY_DEST, REST),
            ]);
        }
        self.prev_valid = true;
        Ok(held_table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D3DCompile needs no GPU device, so this verifies `resolve.hlsl` compiles
    /// cleanly under `cs_5_1`.
    #[test]
    fn resolve_pass_compiles() {
        let inplace = crate::host::compile(IN_PLACE_SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .unwrap_or_else(|e| panic!("in-place resolve shader did not compile: {e}"));
        assert!(!inplace.is_empty());
        let code = crate::host::compile(SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .unwrap_or_else(|e| panic!("resolve shader did not compile: {e}"));
        assert!(!code.is_empty(), "resolve shader compiled to nothing");
    }
}
