// Adapted for Kestrel-Next from Androtim/MiniXS v2.1.2 (GPL-3.0),
// https://github.com/Androtim/MiniXS/tree/bd01c3c1bf38f01c8ee3ce5c5198c5e37013c1b9/crates/larp-gpu/src
// Local changes: KN_* options, Kestrel's live RT state and host descriptor lifetimes.

// Keep the original scene, UI and tonemapper. Only the probe/light targets
// are updated, before the game composites them into its final picture.
use super::*;

/// Offsets in the program are dwords. A root table need not have room for
/// every optional view that a different permutation can bind.
fn view_slot(start: u64, end: u64, table: u64, offset: u32) -> Option<u64> {
    if table == 0 || !table.checked_sub(start)?.is_multiple_of(32) || !offset.is_multiple_of(8) {
        return None;
    }
    let handle = table.checked_add(u64::from(offset) * 4)?;
    (handle.checked_add(32)? <= end).then_some(handle)
}

impl State {
    pub(super) fn after_ambient_dispatch(&mut self, list: &HostList, p: &HostPipeline, indirect: bool) {
        let Some(role) = p.stages.first().and_then(|s| s.shader.ambient) else { return };
        if !crate::ambient::on() {
            return;
        }
        if indirect && !matches!(role, crate::ambient::Role::Miss)
            && !(role == crate::ambient::Role::Alpha && crate::ambient::alpha_on()) {
            return;
        }
        if self.ambient(list, p, role) {
            self.host_compute_lost();
        }
    }

    /// Which surfaces a dispatch of the reflections miss program (`CS_RayMiss`)
    /// targets: its first root constant (`MISS_OPAQUE`, `MISS_ALPHA`, then water),
    /// or `u32::MAX` if unknown.
    fn miss_layer(&self, p: &HostPipeline) -> u32 {
        p.stages
            .first()
            .map(|s| s.translated())
            .and_then(|t| t.used.iter().find(|u| u.root == RootType::Constants))
            .and_then(|u| match self.roots_ref(true).get(usize::from(u.slot)) {
                Some(Root::Constants(c)) => c.first().copied(),
                _ => None,
            })
            .unwrap_or(u32::MAX)
    }

    /// Kestrel's compact table layout differs from MiniXS. Materialize only
    /// these few SRV/UAVs in the current list's heap. Hold both the descriptor
    /// and resource to submission completion; never dispatch through a null view.
    fn ambient_handle(
        &mut self,
        heap_key: usize,
        host: &crate::descriptor::host::HostHeap,
        view: &View,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        let idx = self.single(heap_key, host)?;
        self.held.push(HeldResource(host.make_held(idx, view)?));
        let handle = host.gpu_handle(idx);
        (handle.ptr != 0).then_some(handle)
    }

    /// The stand-in for the indirect light after a dispatch of `p`
    /// (`crate::ambient`). Whether it recorded anything.
    fn ambient(&mut self, list: &HostList, p: &HostPipeline, role: crate::ambient::Role) -> bool {
        use crate::ambient::{AIR, ALPHA, DEPTH, LIGHT, MISS_DEPTH, MISS_LIGHT, MissNote, RADIANCE, Role, Views};
        let Some(t) = p.stages.first().map(|s| s.translated()) else {
            return false;
        };
        // Which surfaces the miss program's rays are of (its first root
        // constant): water's reflections are left as they are (the depth
        // here is of what lies under it).
        let layer = match role {
            Role::Miss => self.miss_layer(p),
            _ => 0,
        };
        // Alpha reflections are enabled unless `KN_AMBIENT_SPECULAR_ALPHA=0`.
        static ALPHA_TOO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let alpha_too = *ALPHA_TOO.get_or_init(|| {
            !kn_core::env_var("KN_AMBIENT_SPECULAR_ALPHA").is_ok_and(|v| v.trim() == "0")
        });
        if role == Role::Miss
            && !(layer == crate::ambient::MISS_OPAQUE || (alpha_too && layer == crate::ambient::MISS_ALPHA))
        {
            crate::ambient::note_miss(MissNote::Water);
            return false;
        }
        let Some(title_heap) = (self.heaps[0] != 0).then(|| crate::descriptor::heap(self.heaps[0] as This))
        else {
            return false;
        };
        let Some(host_heap) = title_heap.host() else {
            return false;
        };
        let heap_key = std::ptr::from_ref(title_heap) as usize;
        let view_at = |table, offset| {
            let handle = view_slot(title_heap.start, title_heap.end(), table, offset)?;
            if let Some(record) = crate::descriptor::staged_record(handle)
                && let Some(taken) = crate::descriptor::stage::find(&record, &self.live)
            {
                return Some(taken.view().clone());
            }
            crate::descriptor::view(handle)
        };
        let inspect_entry = |kind: ResourceType, (slot, offset): (u8, u32)| {
            t.used.iter().find(|u| {
                u.kind == kind && u.root == RootType::Table && (u.slot, u.table_offset_dwords) == (slot, offset)
            })?;
            let Some(&Root::Table(table)) = self.roots_ref(true).get(usize::from(slot)) else {
                return None;
            };
            let view = view_at(table, offset)?;
            let view = crate::descriptor::host::placed_texture(&view).unwrap_or(view);
            let resource = match (kind, &view) {
                (ResourceType::Srv, View::Shader(r, _)) | (ResourceType::Uav, View::Unordered(r, ..)) => *r,
                _ => return None,
            };
            let host_res = crate::resource::host_resource(resource as This)?;
            // SAFETY: a live resource.
            let desc = unsafe { host_res.GetDesc() };
            Some((desc, slot, offset, table, resource, view))
        };
        let at = match role {
            Role::Resolve => LIGHT,
            Role::Radiance => RADIANCE,
            Role::Air => AIR,
            Role::Alpha => ALPHA,
            Role::Miss => MISS_LIGHT,
        };
        // A depth-stencil texture's view of its stencil plane (formats
        // X32_TYPELESS_G8X24_UINT, X24_TYPELESS_G8_UINT, or a 2D view of plane
        // 1) is no depth: the estimate made of it puts every point far away
        // with its normal to the camera.
        fn stencil_view(view: Option<View>) -> bool {
            let view = view.map(|v| crate::descriptor::host::placed_texture(&v).unwrap_or(v));
            match view {
                Some(View::Shader(_, Some(d))) => {
                    matches!(crate::resource::pc_format(d[0]), 22 | 47) || (d[1] == 4 && d[6] == 1)
                }
                _ => false,
            }
        }
        let stencil_at = |(slot, offset): (u8, u32)| {
            let Some(&Root::Table(table)) = self.roots_ref(true).get(usize::from(slot)) else {
                return false;
            };
            stencil_view(view_at(table, offset))
        };
        let depth_like = |d: &D3D12_RESOURCE_DESC| {
            use windows::Win32::Graphics::Dxgi::Common::{
                DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
                DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32G8X24_TYPELESS,
            };
            d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && matches!(
                    d.Format,
                    DXGI_FORMAT_R32_TYPELESS
                        | DXGI_FORMAT_D32_FLOAT
                        | DXGI_FORMAT_R32G8X24_TYPELESS
                        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                        | DXGI_FORMAT_R24G8_TYPELESS
                        | DXGI_FORMAT_D24_UNORM_S8_UINT
                )
        };
        let scan = |kind: ResourceType, fits: &dyn Fn(&D3D12_RESOURCE_DESC) -> bool| {
            t.used
                .iter()
                .filter(|u| u.kind == kind && u.root == RootType::Table)
                .filter(|u| kind != ResourceType::Srv || !stencil_at((u.slot, u.table_offset_dwords)))
                .filter_map(|u| inspect_entry(kind, (u.slot, u.table_offset_dwords)))
                .find(|(desc, ..)| fits(desc))
        };
        let image_cand = match role {
            Role::Miss => inspect_entry(ResourceType::Uav, at).or_else(|| {
                scan(ResourceType::Uav, &|d| {
                    d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.Format.0 == 26
                })
            }),
            _ => inspect_entry(ResourceType::Uav, at),
        };
        let image_size = image_cand.as_ref().map(|(d, ..)| (d.Width, d.Height));
        let usual_depth = |at: (u8, u32)| {
            if stencil_at(at) {
                static STENCIL: AtomicU64 = AtomicU64::new(0);
                if STENCIL.fetch_add(1, Ordering::Relaxed) == 0 {
                    tracing::info!(?role, ?at, "stand-in: the depth place names a stencil plane; another depth view of the tables is taken (counted once)");
                }
                None
            } else {
                inspect_entry(ResourceType::Srv, at)
            }
        };
        let depth_cand = match role {
            Role::Resolve => usual_depth(DEPTH).or_else(|| {
                scan(ResourceType::Srv, &|d| depth_like(d) && image_size == Some((d.Width, d.Height)))
            }),
            Role::Miss => usual_depth(MISS_DEPTH)
                .filter(|(d, ..)| {
                    image_size.is_some_and(|(w, h)| {
                        d.Width.abs_diff(w * 2) <= 1 && u64::from(d.Height).abs_diff(u64::from(h) * 2) <= 1
                    })
                })
                .or_else(|| {
                    scan(ResourceType::Srv, &|d| {
                        use windows::Win32::Graphics::Dxgi::Common::{
                            DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R32_TYPELESS,
                            DXGI_FORMAT_R32G8X24_TYPELESS,
                        };
                        depth_like(d)
                            && matches!(
                                d.Format,
                                DXGI_FORMAT_R32_TYPELESS
                                    | DXGI_FORMAT_D32_FLOAT
                                    | DXGI_FORMAT_R32G8X24_TYPELESS
                                    | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                            )
                            && image_size.is_some_and(|(w, h)| {
                                d.Width.abs_diff(w * 2) <= 1 && u64::from(d.Height).abs_diff(u64::from(h) * 2) <= 1
                            })
                    })
                })
                .or_else(|| {
                    // Cutscenes and some variants hold scene depth in table 0 outside the slots `t.used` names.
                    use windows::Win32::Graphics::Dxgi::Common::{
                        DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R32_TYPELESS,
                        DXGI_FORMAT_R32G8X24_TYPELESS,
                    };
                    let (w, h) = image_size?;
                    let &Root::Table(table) = self.roots_ref(true).first()? else { return None };
                    let mut plain = None;
                    for offset in (0..1600u32).step_by(8) {
                        let Some(raw_view) = view_at(table, offset) else { continue };
                        if stencil_view(Some(raw_view.clone())) {
                            continue;
                        }
                        let view = crate::descriptor::host::placed_texture(&raw_view).unwrap_or(raw_view);
                        let View::Shader(resource, _) = view else { continue };
                        let Some(host_res) = crate::resource::host_resource(resource as This) else { continue };
                        // SAFETY: a live resource.
                        let d = unsafe { host_res.GetDesc() };
                        let fits = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                            && d.Width.abs_diff(w * 2) <= 1
                            && u64::from(d.Height).abs_diff(u64::from(h) * 2) <= 1;
                        if !fits {
                            continue;
                        }
                        let cand = (d, 0u8, offset, table, resource, view);
                        match d.Format {
                            DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => {
                                static WIDE: AtomicU64 = AtomicU64::new(0);
                                if WIDE.fetch_add(1, Ordering::Relaxed) == 0 {
                                    tracing::info!(offset, "reflections stand-in: the picture's depth taken from the frame's table, a place the miss program does not read (counted once)");
                                }
                                return Some(cand);
                            }
                            DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT if plain.is_none() => plain = Some(cand),
                            _ => {}
                        }
                    }
                    plain
                }),
            Role::Radiance | Role::Air | Role::Alpha => None,
        };
        let depth_res = depth_cand.as_ref().map(|(_, _, _, _, resource, _)| *resource);
        let miss_held = if role == Role::Miss && (image_cand.is_none() || depth_cand.is_none()) {
            // Once per program: what its tables hold, so one run names
            // the place of the rays' image and of the depth.
            static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
            let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
            if seen.len() < 16 && !seen.contains(&p.name) {
                seen.push(p.name.clone());
                let held: Vec<String> = t
                    .used
                    .iter()
                    .filter(|u| u.root == RootType::Table && matches!(u.kind, ResourceType::Uav | ResourceType::Srv))
                    .map(|u| {
                        let at = (u.slot, u.table_offset_dwords);
                        match inspect_entry(u.kind, at) {
                            Some((d, ..)) => format!(
                                "{:?}{:?} {}x{} f{} dim{}{}",
                                u.kind,
                                at,
                                d.Width,
                                d.Height,
                                d.Format.0,
                                d.Dimension.0,
                                if stencil_at(at) { " stencil" } else { "" }
                            ),
                            None => format!("{:?}{:?} -", u.kind, at),
                        }
                    })
                    .collect();
                Some(held.join("; "))
            } else {
                None
            }
        } else {
            None
        };
        // Locate a matching scene stencil plane (`Texture2D<uint2>`) for
        // stencil-aware `place_stencil`/`gather_stencil` passes (`Role::Resolve`),
        // preferring the view whose underlying resource matches `depth_res`.
        // Adapted from `ReTerryDavis/ReVIctory` (`cac3d3c`, GPL-3.0).
        let stencil_cand = if role == Role::Resolve
            && let Some((of, ..)) = &image_cand
            && let Some((seen, ..)) = &depth_cand
            && of.Format.0 == 42
            && (seen.Width, seen.Height) == (of.Width, of.Height)
            && of.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE3D
        {
            let resolve_stencil_at = |(slot, offset): (u8, u32)| {
                let Some(&Root::Table(table)) = self.roots_ref(true).get(usize::from(slot)) else {
                    return false;
                };
                is_resolve_stencil_view(view_at(table, offset).as_ref())
            };
            let used_matching: Vec<_> = t
                .used
                .iter()
                .filter(|u| u.kind == ResourceType::Srv && u.root == RootType::Table)
                .filter(|u| resolve_stencil_at((u.slot, u.table_offset_dwords)))
                .filter_map(|u| inspect_entry(ResourceType::Srv, (u.slot, u.table_offset_dwords)))
                .filter(|(d, ..)| is_resolve_stencil_resource(d, seen.Width, seen.Height))
                .collect();
            used_matching
                .iter()
                .find(|(_, _, _, _, res, _)| Some(*res) == depth_res)
                .or_else(|| used_matching.first())
                .cloned()
                .or_else(|| {
                    let &Root::Table(table) = self.roots_ref(true).first()? else { return None };
                    let mut fallback = None;
                    for offset in (0..1600u32).step_by(8) {
                        let Some(raw_view) = view_at(table, offset) else { continue };
                        if !is_resolve_stencil_view(Some(&raw_view)) {
                            continue;
                        }
                        let view = crate::descriptor::host::placed_texture(&raw_view).unwrap_or(raw_view);
                        let View::Shader(resource, _) = view else { continue };
                        let Some(host_res) = crate::resource::host_resource(resource as This) else { continue };
                        // SAFETY: a live resource.
                        let d = unsafe { host_res.GetDesc() };
                        if !is_resolve_stencil_resource(&d, seen.Width, seen.Height) {
                            continue;
                        }
                        let cand = (d, 0u8, offset, table, resource, view);
                        if Some(resource) == depth_res {
                            return Some(cand);
                        }
                        if fallback.is_none() {
                            fallback = Some(cand);
                        }
                    }
                    fallback
                })
        } else {
            None
        };
        let image = image_cand.and_then(|(d, slot, offset, _, _, view)| {
            let h = self.ambient_handle(heap_key, host_heap, &view)?;
            Some((d, h, (slot, offset)))
        });
        let depth = match role {
            Role::Radiance | Role::Air | Role::Alpha => image,
            Role::Resolve | Role::Miss => depth_cand.and_then(|(d, slot, offset, _, _, view)| {
                let h = self.ambient_handle(heap_key, host_heap, &view)?;
                Some((d, h, (slot, offset)))
            }),
        };
        let without_depth = |of: &D3D12_RESOURCE_DESC, image: D3D12_GPU_DESCRIPTOR_HANDLE| {
            role == Role::Miss
                && of.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && of.Format.0 == 26
                && crate::ambient::without_depth(list, image, [of.Width as u32, of.Height])
        };
        let (Some((of, image, image_at)), Some((seen, depth, depth_at))) = (image, depth) else {
            once!(?role, "no stand-in for the indirect light: other tables");
            let bound = image.is_some_and(|(of, image, _)| without_depth(&of, image));
            if role == Role::Miss {
                crate::ambient::note_miss(if bound { MissNote::Bound } else { MissNote::NotReady });
                if let Some(tables) = miss_held {
                    tracing::info!(program = %p.name, tables = %tables, "reflections stand-in: a miss program whose rays' image or depth was not found");
                }
            }
            return bound;
        };
        // (R32_UINT holding R9G9B9E5; R11G11B10_FLOAT.)
        let format = if role == Role::Resolve { 42 } else { 26 };
        let volume = of.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        // The miss program's image is of half the picture's size, its depth
        // (32-bit) of the whole.
        let sizes = match role {
            Role::Miss => {
                use windows::Win32::Graphics::Dxgi::Common::{
                    DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R32_FLOAT,
                    DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32G8X24_TYPELESS,
                };
                matches!(
                    seen.Format,
                    DXGI_FORMAT_R32_TYPELESS
                        | DXGI_FORMAT_R32_FLOAT
                        | DXGI_FORMAT_D32_FLOAT
                        | DXGI_FORMAT_R32G8X24_TYPELESS
                        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                ) && seen.Width >= of.Width
                    && seen.Height >= of.Height
                    && seen.Width <= of.Width * 4
            }
            _ => (seen.Width, seen.Height) == (of.Width, of.Height),
        };
        if of.Format.0 != format || !sizes || volume != matches!(role, Role::Air | Role::Alpha) {
            once!(?role, format = of.Format.0, "no stand-in for the indirect light: another image");
            if without_depth(&of, image) {
                crate::ambient::note_miss(MissNote::Bound);
                return true;
            }
            if role == Role::Miss {
                crate::ambient::note_miss(MissNote::NotReady);
            }
            return false;
        }
        let stencil_resolved = stencil_cand.and_then(|(_, slot, offset, _, _, view)| {
            let h = self.ambient_handle(heap_key, host_heap, &view)?;
            Some((h, (slot, offset)))
        });
        let stencil = stencil_resolved.map(|(h, _)| h);
        let stencil_at = stencil_resolved.map(|(_, at)| at);
        let ran = crate::ambient::after(list, role, &Views {
            image,
            depth,
            stencil,
            size: [of.Width as u32, of.Height],
            slices: u32::from(of.DepthOrArraySize),
            depth_size: [seen.Width as u32, seen.Height],
            image_at,
            depth_at,
            stencil_at,
        });
        if ran && role == Role::Miss {
            crate::ambient::note_miss(MissNote::Ran(layer));
        }
        ran
    }
}

/// Strict inclusion predicate for `Role::Resolve` scene stencil SRVs
/// (`Texture2D<uint2>`): requires a 2D texture SRV (`ViewDimension == TEXTURE2D`)
/// whose PC format is a stencil-plane format (`X32_TYPELESS_G8X24_UINT` = 22 or
/// `X24_TYPELESS_G8_UINT` = 47).
fn is_resolve_stencil_view(view: Option<&View>) -> bool {
    let resolved = view.map(|v| crate::descriptor::host::placed_texture(v).unwrap_or_else(|| v.clone()));
    match resolved {
        Some(View::Shader(_, Some(d))) => {
            d[1] == 4 && matches!(crate::resource::pc_format(d[0]), 22 | 47)
        }
        _ => false,
    }
}

/// Strict host-resource predicate for `Role::Resolve` scene stencil targets:
/// non-MSAA 2D depth-stencil texture matching the depth buffer's dimensions.
fn is_resolve_stencil_resource(d: &D3D12_RESOURCE_DESC, width: u64, height: u32) -> bool {
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
        DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R32G8X24_TYPELESS,
    };
    d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.SampleDesc.Count == 1
        && d.Width == width
        && d.Height == height
        && matches!(
            d.Format,
            DXGI_FORMAT_R32G8X24_TYPELESS
                | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                | DXGI_FORMAT_R24G8_TYPELESS
                | DXGI_FORMAT_D24_UNORM_S8_UINT
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_probe_views_must_be_whole_slots_in_the_bound_heap() {
        assert_eq!(view_slot(32, 128, 32, 16), Some(96));
        assert_eq!(view_slot(32, 128, 96, 8), None);
        assert_eq!(view_slot(32, 128, 0, 8), None);
        assert_eq!(view_slot(32, 128, 16, 8), None);
        assert_eq!(view_slot(32, 128, 48, 0), None);
        assert_eq!(view_slot(32, 128, 32, 4), None);
        assert_eq!(view_slot(32, 127, 32, 16), None);
        assert_eq!(view_slot(0, u64::MAX, u64::MAX - 31, 0), None);
        assert_eq!(view_slot(0, u64::MAX, u64::MAX - 31, 8), None);
    }

    #[test]
    fn resolve_stencil_view_and_resource_predicates_are_strict() {
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
            DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32G8X24_TYPELESS,
            DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
        };

        for fmt in [22u32, 47, 120] {
            let mut d = [0u32; 10];
            d[0] = fmt;
            d[1] = 4; // D3D12_SRV_DIMENSION_TEXTURE2D
            assert!(is_resolve_stencil_view(Some(&View::Shader(0x1000, Some(d)))));
        }

        let mut plane1_non_stencil = [0u32; 10];
        plane1_non_stencil[0] = 28; // R8G8B8A8_UNORM
        plane1_non_stencil[1] = 4; // TEXTURE2D
        plane1_non_stencil[6] = 1; // PlaneSlice = 1
        assert!(!is_resolve_stencil_view(Some(&View::Shader(0x1000, Some(plane1_non_stencil)))));

        for dim in [1u32, 2, 3, 5, 6, 8] {
            let mut d = [0u32; 10];
            d[0] = 22;
            d[1] = dim;
            assert!(!is_resolve_stencil_view(Some(&View::Shader(0x1000, Some(d)))));
        }

        assert!(!is_resolve_stencil_view(Some(&View::Shader(0x1000, None))));
        assert!(!is_resolve_stencil_view(Some(&View::Unordered(0x1000, 0, None))));
        assert!(!is_resolve_stencil_view(None));

        let make_desc = |dim, width, height, samples, format| D3D12_RESOURCE_DESC {
            Dimension: dim,
            Width: width,
            Height: height,
            SampleDesc: DXGI_SAMPLE_DESC { Count: samples, Quality: 0 },
            Format: format,
            ..Default::default()
        };
        for fmt in [
            DXGI_FORMAT_R32G8X24_TYPELESS,
            DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
            DXGI_FORMAT_R24G8_TYPELESS,
            DXGI_FORMAT_D24_UNORM_S8_UINT,
        ] {
            let ok = make_desc(D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1920, 1080, 1, fmt);
            assert!(is_resolve_stencil_resource(&ok, 1920, 1080));
        }

        let msaa = make_desc(D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1920, 1080, 4, DXGI_FORMAT_R32G8X24_TYPELESS);
        assert!(!is_resolve_stencil_resource(&msaa, 1920, 1080));

        let wrong_size = make_desc(D3D12_RESOURCE_DIMENSION_TEXTURE2D, 960, 540, 1, DXGI_FORMAT_R32G8X24_TYPELESS);
        assert!(!is_resolve_stencil_resource(&wrong_size, 1920, 1080));

        let tex3d = make_desc(D3D12_RESOURCE_DIMENSION_TEXTURE3D, 1920, 1080, 1, DXGI_FORMAT_R32G8X24_TYPELESS);
        assert!(!is_resolve_stencil_resource(&tex3d, 1920, 1080));

        for bad_fmt in [DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM] {
            let bad = make_desc(D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1920, 1080, 1, bad_fmt);
            assert!(!is_resolve_stencil_resource(&bad, 1920, 1080));
        }
    }
}
