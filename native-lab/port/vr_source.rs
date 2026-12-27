// Native: use a single direct queue for the monitor and OpenXR. Every
// input to the headset is a private texture, never the swapchain or the
// upscaler's reusable scratch. A lease spans picking a picture and
// submitting its eye draw; flight and the eye renderers keep individual
// COM references until their own fences pass. No GPU readback or wait.
use super::generate as native;
use native::Lie;

pub(crate) fn receives() -> bool {
    active() && SHOWING.load(Ordering::Acquire)
}

struct Camera {
    matrix: [[f32; 4]; 4],
    near: f32,
    fov_degrees: f32,
}

#[derive(Default)]
struct NativeSlot {
    lease: Arc<()>,
    surfaces: [Option<Surface>; 4],
}
struct Surface {
    texture: ID3D12Resource,
    key: (u64, u32, i32, u16, u32),
}
static SLOTS: Mutex<Vec<NativeSlot>> = Mutex::new(Vec::new());
static DROPPED: AtomicU64 = AtomicU64::new(0);

fn like(
    device: &ID3D12Device,
    slot: &mut Option<Surface>,
    source: &ID3D12Resource,
    format: DXGI_FORMAT,
) -> Result<ID3D12Resource, String> {
    // SAFETY: the source lives through this call.
    let desc = unsafe { source.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || desc.Width == 0
        || desc.Height == 0
        || desc.Width > 16384
        || desc.Height > 16384
    {
        return Err("unsupported OpenXR input shape".into());
    }
    let flags = desc.Flags & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
    let key = (desc.Width, desc.Height, format.0, desc.MipLevels, flags.0 as u32);
    if let Some(s) = slot.as_ref().filter(|s| s.key == key) {
        return Ok(s.texture.clone());
    }
    let make = D3D12_RESOURCE_DESC1 {
        MipLevels: desc.MipLevels,
        ..native::plain([desc.Width as u32, desc.Height], format, flags)
    };
    let texture = native::texture(device, &make)?;
    *slot = Some(Surface {
        texture: texture.clone(),
        key,
    });
    Ok(texture)
}

/// The completed buffer is COPY_SOURCE, the optional planes at home.
/// Allocate everything first: no half-recorded copy on allocation failure.
pub(super) fn record(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList7,
    buffer: &ID3D12Resource,
    clean: Option<&ID3D12Resource>,
    hud: Option<(&ID3D12Resource, DXGI_FORMAT)>,
    inputs: Option<&native::Inputs>,
    keeps: &mut Vec<Box<dyn std::any::Any + Send>>,
) -> Option<Picture> {
    if !receives() {
        return None;
    }
    let mut slots = held(&SLOTS);
    let index = slots
        .iter()
        .position(|s| Arc::strong_count(&s.lease) == 1)
        .unwrap_or(slots.len());
    // The last complete pair, one pending eye, two readers and this write.
    if index >= 6 {
        if DROPPED.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::warn!("KN_VR: all 6 picture sets busy, repeating last submitted frame");
        }
        return None;
    }
    if index == slots.len() {
        slots.push(NativeSlot::default());
    }
    let slot = &mut slots[index];
    // SAFETY: the back buffer and the two optional planes stay with the flight.
    let desc = unsafe { buffer.GetDesc() };
    let (ty, format) = colour_formats(desc.Format)?;
    let [colour, world, interface, z] = &mut slot.surfaces;
    let texture = match like(device, colour, buffer, ty) {
        Ok(t) => t,
        Err(e) => {
            static ONCE: AtomicBool = AtomicBool::new(false);
            said_once(&ONCE, || tracing::warn!("KN_VR: could not copy colour: {e}"));
            return None;
        }
    };
    let mut copies = vec![(&texture, buffer)];
    let mut frame = None;
    let depth = inputs.and_then(|i| {
        let mut sampled = i.kn_frame?;
        let source = &i.copies.depth;
        // SAFETY: kept first by inputs, then by the flight.
        let d = unsafe { source.GetDesc() };
        let (ty, view_format) = depth_formats(d.Format)?;
        if sampled.render.contains(&0) || u64::from(sampled.render[0]) > d.Width || sampled.render[1] > d.Height
        {
            return None;
        }
        let t = like(device, z, source, ty).ok()?;
        if i.said.reset {
            sampled.motion = None;
        }
        frame = Some(sampled);
        Some(DepthView {
            texture: t,
            view_format,
        })
    });
    if let (Some(i), Some(d)) = (inputs, &depth) {
        copies.push((&d.texture, &i.copies.depth));
        keeps.push(Box::new(i.copies.clone()));
    }
    let bare = clean.filter(|_| depth.is_some()).and_then(|s| {
        // SAFETY: same present list as the draw.
        let d = unsafe { s.GetDesc() };
        if (d.Width, d.Height, colour_formats(d.Format)?.1) != (desc.Width, desc.Height, format) {
            return None;
        }
        like(device, world, s, ty).ok()
    });
    if let (Some(b), Some(s)) = (&bare, clean) {
        copies.push((b, s));
    }
    // Use the real premultiplied UI when available. If native panels are
    // over it, the composited-minus-world path also includes those panels.
    let ui = hud
        .filter(|_| bare.is_some() && interface_wanted())
        .and_then(|(s, f)| {
            // SAFETY: the title's visible UI plane.
            let d = unsafe { s.GetDesc() };
            let (t, _) = colour_formats(d.Format)?;
            let (expected, _) = colour_formats(f)?;
            if t != expected {
                return None;
            }
            Some((like(device, interface, s, t).ok()?, f))
        });
    if let (Some((dst, _)), Some((s, _))) = (&ui, hud) {
        copies.push((dst, s));
    }
    let dsts: Vec<_> = copies.iter().map(|&(dst, _)| dst).collect();
    // SAFETY: these private COMMON textures cannot be selected by another
    // present while leased. Native's COMMON sources allow copy reads. The
    // presenter brackets the swapchain separately and restores PRESENT.
    unsafe {
        native::turn(list, &dsts, Lie::Home, Lie::CopiedInto);
        for &(to, from) in &copies {
            list.CopyResource(to, from);
        }
        native::turn(list, &dsts, Lie::CopiedInto, Lie::Home);
    }
    keeps.push(Box::new(dsts.into_iter().cloned().collect::<Vec<_>>()));
    static FIRST: AtomicBool = AtomicBool::new(false);
    static DEEP: AtomicBool = AtomicBool::new(false);
    let flag = if depth.is_some() { &DEEP } else { &FIRST };
    said_once(flag, || {
        tracing::info!(
            "KN_VR submitted source={}x{} format={} depth={} bare={} hud={} fg=off",
            desc.Width,
            desc.Height,
            format.0,
            depth.is_some(),
            bare.is_some(),
            ui.is_some()
        )
    });
    Some(Picture {
        texture,
        width: desc.Width as u32,
        height: desc.Height,
        format,
        bare,
        interface: ui,
        depth,
        frame,
        serial: 0,
        _native: slot.lease.clone(),
    })
}

fn clear_pairs() {
    *held(&PAIR_LEFT) = None;
    *held(&EYE_PICTURES) = [None, None];
}
fn stopped() {
    SHOWING.store(false, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    IMMERSIVE.store(false, Ordering::Release);
    *held(&PUBLISHED) = None;
    clear_pairs();
    held(&SLOTS).clear();
}
