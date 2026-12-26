//! Runtime D3D12 / HLSL fixes for FSR 3.1 frame generation:
//!
//! - `KN_FG_CAR_FIX` (`LARP_FG_CAR_FIX` fallback): in a chase camera the car
//!   stays still on screen while the road streams under it, and stock FSR 3.1
//!   drags the car's colour across the road. [`mask`] marks the player's car
//!   each frame (retaining seeds up to `HeldPx` across steering and bumps), and
//!   [`resolve`] replaces single-frame car disocclusions with the unoccluded
//!   real frame's road colour.
//! - `KN_FG_CAR_SHADOW` (`LARP_FG_CAR_SHADOW` fallback, with the car fix): the
//!   shadow stays with the car while the road moves, so its edge is drawn twice
//!   or missed at low frame rates. [`resolve`] leans toward the real frames at
//!   this spot next to the car, adjusted for camera FOV zoom.
//! - `KN_FG_CAR_LAYER` (FSR 3.1 proxy only): at speed, track the chassis
//!   separately from the road. Use the two real HUD-free frames for agreement,
//!   keep moving road detail where visible and reject other traffic. Uses the
//!   existing mask and resolve; no additional passes or history images.
//! - `KN_FG_EDGE_FIX` (`LARP_FG_EDGE_FIX` fallback): hands over smoothly to the
//!   other real frame where one lookup approaches or leaves the screen (fixing
//!   both the smeared edge band and the bottom-edge horizontal cutoff line),
//!   fading to the current frame only where neither lookup can stand in.
//!
//! Runs cleanly on top of stock `amd_fidelityfx_framegeneration_dx12.dll` 3.1.x
//! via runtime `D3DCompile` (`cs_5_1`), with no build-time SDK source patching;
//! FSR 4's ML generator is left alone.

pub(crate) mod mask;
pub(crate) mod resolve;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) car: bool,
    pub(crate) edge: bool,
}

impl Wanted {
    pub(crate) fn any(self) -> bool {
        self.car || self.edge
    }

    // The chase resolve can terminate a pixel before the generic edge/HUD
    // path. Never request it for a composited scene or a standalone pass.
    fn permits_chase(self, proxy: bool, clean_scene: bool) -> bool {
        self.car && !self.edge && proxy && clean_scene
    }
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch("KN_FG_CAR_FIX", "car fix"))
}

pub(crate) fn edge_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch("KN_FG_EDGE_FIX", "screen-edge fade"))
}

pub(crate) fn shadow_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on() && switch("KN_FG_CAR_SHADOW", "car fix's shadow"))
}

fn chase_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch("KN_FG_CAR_LAYER", "chase-layer resolve"))
}

pub(crate) fn wanted() -> Wanted {
    Wanted { car: on(), edge: edge_on() }
}

fn switch(variable: &str, what: &str) -> bool {
    let on = kn_core::env_var(variable)
        .map_or(true, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
    tracing::info!("FSR frame generation {what}: {}", if on { "on" } else { "off" });
    on
}

/// The field's value for a marked pixel: under half a pixel once scaled by the
/// render size, so levels stay distinct in half-float storage.
pub(crate) fn field_unit(size: [u32; 2]) -> f32 {
    0.49 / size[0].max(size[1]).max(1) as f32
}

/// One pixel in the field; the shadow's zone is 0.26 to 0.38 of it.
pub(crate) fn zone_unit(size: [u32; 2]) -> f32 {
    1.0 / size[0].max(size[1]).max(1) as f32
}

/// Per-frame state kept on `dlssfg`'s `Presenting` side across frames.
#[derive(Default)]
pub(crate) struct State {
    mask: Option<mask::Mask>,
    resolve: Option<resolve::Resolve>,
}

/// In-flight descriptor tables and replaced textures kept alive until the
/// command list's fence value completes.
#[derive(Default)]
pub(crate) struct Flight {
    _old_mask: Option<mask::Mask>,
    _old_resolve: Option<resolve::Resolve>,
    _mask_table: Option<mask::Table>,
    _resolve_table: Option<mask::Table>,
}

pub(crate) struct RecordInputs<'a> {
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    pub output: &'a ID3D12Resource,
    pub backbuffer: &'a ID3D12Resource,
    pub hudless: Option<&'a ID3D12Resource>,
    pub separate_ui_planes: bool,
    pub display_size: [u32; 2],
    pub format: DXGI_FORMAT,
    pub rect: [i32; 4],
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub depth_inverted: bool,
    pub fov: f32,
    pub reset: bool,
}

impl Flight {
    pub(crate) fn marked(&self) -> bool { self._mask_table.is_some() }
    pub(crate) fn resolved(&self) -> bool { self._resolve_table.is_some() }
}

impl State {
    /// Committed resources and shared pipelines are prepared off the Present
    /// thread. The generation callback will not compile shaders or resize.
    pub(crate) fn for_proxy(render: [u32; 2], size: [u32; 2], format: DXGI_FORMAT) -> Result<Self, String> {
        Ok(Self {
            mask: Some(mask::Mask::new(render)?),
            resolve: Some(resolve::Resolve::new_proxy(size, format)?),
        })
    }

    pub(crate) fn has_stencil(format: DXGI_FORMAT) -> bool {
        mask::plane_views(format).is_some()
    }

    pub(crate) fn reset(&mut self) {
        if let Some(m) = &mut self.mask {
            m.reset();
        }
        if let Some(r) = &mut self.resolve {
            r.reset();
        }
    }

    /// Records the car mark (`mask.hlsl`) and post-interpolation resolve
    /// (`resolve.hlsl`) passes onto `list` after stock FSR 3.1 `generate` has
    /// written `inputs.output`.
    pub(crate) fn record(&mut self, list: &ID3D12GraphicsCommandList, inputs: &RecordInputs) -> Flight {
        self.record_wanted(list, inputs, wanted(), false)
    }

    /// The proxy already owns screen edges and its UI. Limit the experiment
    /// to the masked car and its shadow, never apply the general edge fade.
    pub(crate) fn record_proxy(&mut self, list: &ID3D12GraphicsCommandList, inputs: &RecordInputs) -> Flight {
        self.record_wanted(list, inputs, Wanted { car: true, edge: false }, true)
    }

    fn record_wanted(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        inputs: &RecordInputs,
        wanted: Wanted,
        hold_rim: bool,
    ) -> Flight {
        let mut flight = Flight::default();
        if !wanted.any() {
            return flight;
        }
        let shadow = shadow_on();
        let clean_scene = inputs.hudless.is_some() || inputs.separate_ui_planes;
        let chase_layer = wanted.permits_chase(hold_rim, clean_scene) && chase_on();

        let mut field_and_zoom: Option<(&ID3D12Resource, f32)> = None;
        if wanted.car {
            static SAID_MASK: AtomicBool = AtomicBool::new(false);
            let warn_mask = |why: &String| {
                if !SAID_MASK.swap(true, Relaxed) {
                    tracing::warn!("FSR frame generation car fix: no car mask ({why})");
                }
            };
            if self.mask.as_ref().is_some_and(|m| m.size() != inputs.render) {
                flight._old_mask = self.mask.take();
            }
            if self.mask.is_none() {
                self.mask = mask::Mask::new(inputs.render).inspect_err(warn_mask).ok();
            }
            if let Some(m) = &mut self.mask {
                let mask_in = mask::Inputs {
                    depth: inputs.depth,
                    vectors: inputs.vectors,
                    render: inputs.render,
                    vectors_size: inputs.vectors_size,
                    vectors_scale: inputs.vectors_scale,
                    depth_inverted: inputs.depth_inverted,
                    reset: inputs.reset,
                    shadow,
                    chase_layer,
                    fov: inputs.fov,
                };
                if let Ok((field, table, zoom)) = m.record(list, &mask_in).inspect_err(warn_mask) {
                    flight._mask_table = Some(table);
                    field_and_zoom = Some((field, zoom));
                }
            }
        }

        static SAID_RESOLVE: AtomicBool = AtomicBool::new(false);
        let warn_resolve = |why: &String| {
            if !SAID_RESOLVE.swap(true, Relaxed) {
                tracing::warn!("FSR frame generation fixes: post-interpolation pass inactive ({why})");
            }
        };
        if self.resolve.as_ref().is_some_and(|r| !r.matches(inputs.display_size, inputs.format)) {
            flight._old_resolve = self.resolve.take();
        }
        if self.resolve.is_none() {
            self.resolve = resolve::Resolve::new(inputs.display_size, inputs.format).inspect_err(warn_resolve).ok();
        }
        if let Some(r) = &mut self.resolve {
            let frame = resolve::Frame {
                output: inputs.output,
                backbuffer: inputs.backbuffer,
                hudless: inputs.hudless,
                separate_ui_planes: inputs.separate_ui_planes,
                field: field_and_zoom.map(|(f, _)| f),
                vectors: inputs.vectors,
                display_size: inputs.display_size,
                rect: inputs.rect,
                render: inputs.render,
                vectors_size: inputs.vectors_size,
                vectors_scale: inputs.vectors_scale,
                fov: inputs.fov,
                zoom: field_and_zoom.map(|(_, z)| z),
                reset: inputs.reset,
                car_fix: wanted.car && field_and_zoom.is_some(),
                hold_rim,
                chase_layer,
                shadow_fix: shadow,
                edge_fix: wanted.edge,
            };
            if let Ok(table) = r.record(list, &frame).inspect_err(warn_resolve) {
                flight._resolve_table = table;
            }
        }
        flight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `x` rounded to a half float's 10 mantissa bits (normal halves only).
    fn as_half(x: f32) -> f32 {
        assert!(x >= 6.2e-5, "below the half floats' normal range");
        f32::from_bits((x.to_bits() + 0x1000) & !0x1fff)
    }

    #[test]
    fn chase_requires_a_clean_proxy_without_edge_fade() {
        let proxy = Wanted { car: true, edge: false };
        assert!(proxy.permits_chase(true, true));
        assert!(!proxy.permits_chase(false, true));
        assert!(!proxy.permits_chase(true, false));
        assert!(!Wanted { edge: true, ..proxy }.permits_chase(true, true));
        assert!(!Wanted::default().permits_chase(true, true));
    }

    #[test]
    fn proxy_field_distinguishes_traffic_from_the_bumper_and_its_rim() {
        for size in [[640, 360], [2224, 1248], [1920, 1080], [3840, 2160], [4096, 4096]] {
            let scale = size[0].max(size[1]) as f32;
            let body = as_half(field_unit(size)) * scale;
            let rim = as_half(zone_unit(size) * 0.48) * scale;
            let traffic = -body;
            assert!((-0.5..-0.4).contains(&traffic), "{size:?}");
            assert!((0.47..0.485).contains(&rim), "{size:?}");
            assert!((0.485..0.5).contains(&body), "{size:?}");
        }
    }

    /// Stored as half floats, the field's levels still move no lookup
    /// (`int(field * size)`) and read apart in the resolve pass.
    #[test]
    fn the_field_marks_without_moving_lookups() {
        for size in [[640, 360], [1280, 720], [1920, 1080], [1920, 1088], [2560, 1440], [3840, 2160], [4096, 4096]] {
            let unit = field_unit(size);
            let stored = as_half(unit);
            for axis in size {
                assert_eq!((stored * axis as f32) as i32, 0, "{size:?} moves a lookup");
            }
            let biggest = size[0].max(size[1]) as f32;
            assert!(stored * biggest > 0.4 && stored * biggest < 0.5, "{size:?} reads as unmarked");
            for level in [0.41, 0.43, 0.44, 0.46] {
                let strip = as_half(unit * level / 0.49) * biggest;
                assert!((strip - level).abs() < 0.002, "{size:?}: the strip's {level} reads as {strip}");
            }
            for (weight, low, high) in [(0.26, 0.25, 0.265), (0.38, 0.375, 0.39)] {
                let zone = as_half(zone_unit(size) * weight) * biggest;
                assert!(zone > low && zone < high, "{size:?}: the shadow's zone reads as {zone}");
            }
        }
    }
}
