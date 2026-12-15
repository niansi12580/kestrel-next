//! Guarded FSR 3.1.6 car-only resolve in the AMD *generation* callback.
//! AMD's non-async interpolation list executes on the wrapping graphics
//! queue in Present. The present callback is a different, asynchronous UI
//! operation: never give it a borrowed picture, descriptor, or reference.
//! No changes to the provider DLL, app input images or presentation cadence.
use super::{Generate, Header, ffx};
use crate::{fgcar, host::Host};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const MAX_FLIGHTS: usize = 8;
const MIB: u64 = 1 << 20;

pub(crate) struct Inputs {
    pub frame: u64,
    pub depth: ID3D12Resource,
    pub vectors: ID3D12Resource,
    pub back: ID3D12Resource,
    pub hudless: Option<ID3D12Resource>,
    pub separate_ui: bool,
    pub display: [u32; 2],
    pub rect: [i32; 4],
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub inverted: bool,
    pub fov: f32,
    pub reset: bool,
    pub exact_picture: bool,
}

#[derive(Clone, Copy)]
struct Layout {
    display: [u32; 2],
    render: [u32; 2],
}

impl Layout {
    fn fits(self, room: u64) -> bool {
        let [w, h] = self.display;
        let [rw, rh] = self.render;
        if !(1..=4096).contains(&w)
            || !(1..=4096).contains(&h)
            || !(1..=w).contains(&rw)
            || !(1..=h).contains(&rh)
        {
            return false;
        }
        // One full-size history + two marks and one RG16F mask. Leave
        // space for allocation alignment, upload bursts and the UI ring.
        let bytes = 4 * u64::from(w) * u64::from(h) + 12 * u64::from(rw) * u64::from(rh);
        room >= bytes + 256 * MIB
    }

    fn accepts(self, f: &Inputs) -> bool {
        // Guard CopyResource and typed views, including a HUD-free input
        // that disappeared or changed layout mid-scene.
        let picture = |r: &ID3D12Resource| {
            // SAFETY: retained COM resource for the duration of Present.
            let d = unsafe { r.GetDesc() };
            d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && d.DepthOrArraySize == 1
                && d.MipLevels == 1
                && d.SampleDesc.Count == 1
                && d.Width == u64::from(self.display[0])
                && d.Height == self.display[1]
                && !d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
                && matches!(d.Format, FORMAT | DXGI_FORMAT_R8G8B8A8_TYPELESS)
        };
        f.exact_picture && f.render == self.render && f.display == self.display
            && picture(&f.back) && f.hudless.as_ref().is_none_or(picture)
            && f.rect == [0,0,self.display[0] as i32,self.display[1] as i32]
            && (f.hudless.is_some() || f.separate_ui)
            && !f.vectors_size.contains(&0) && f.vectors_scale.iter().all(|x| x.is_finite())
            && fgcar::mask::sane_fov(f.fov)
            // SAFETY: these are retained, non-null input copies.
            && fgcar::State::has_stencil(unsafe { f.depth.GetDesc() }.Format)
            && fgcar::mask::motion_view(unsafe { f.vectors.GetDesc() }.Format).is_some()
    }
}

fn supported(provider: &str, format: DXGI_FORMAT, native_rdna3: bool, car: bool) -> bool {
    provider == "3.1.6" && format == FORMAT && native_rdna3 && car
}

fn contiguous(last: Option<u64>, frame: u64) -> bool {
    last.and_then(|n| n.checked_add(1)) == Some(frame)
}

/// One frame only, owned by the thread inside Present. Keeping a separate
/// SDK handle in the token protects against a stale callback after resize.
struct Ticket {
    owner: usize,
    inputs: Inputs,
    state: fgcar::State,
    flight: Option<fgcar::Flight>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Ticket>> = const { RefCell::new(None) };
}

fn accepts(
    owner: usize,
    frame: u64,
    called: bool,
    ctx: usize,
    id: u64,
    count: u32,
    state: u32,
) -> bool {
    !called
        && owner != 0
        && owner == ctx
        && frame == id
        && count == 1
        && state == ffx::STATE_UNORDERED_ACCESS
}

/// Called after the runtime has recorded the stock interpolation, before
/// the command list is closed. A late callback, a different thread or a
/// different provider sees no ticket and does exactly the stock dispatch.
///
/// # Safety
/// `params` is a live FidelityFX generation callback descriptor.
pub(super) unsafe fn generated(context: usize, params: *const Header) {
    let _ = ACTIVE.try_with(|cell| {
        let Ok(mut active) = cell.try_borrow_mut() else {
            return;
        };
        let Some(job) = active.as_mut() else { return };
        // SAFETY: first field of every FFX API descriptor. Only the tested
        // type has the layout asserted by fsrfg.rs.
        if params.is_null() || unsafe { (*params).kind } != ffx::DISPATCH_FRAMEGENERATION {
            return;
        }
        let desc = unsafe { &*params.cast::<Generate>() };
        let f = &mut job.inputs;
        if !accepts(
            job.owner,
            f.frame,
            job.flight.is_some(),
            context,
            desc.frame,
            desc.count,
            desc.outputs[0].state,
        ) || desc.rect != f.rect
        {
            return;
        }
        // SAFETY: borrow only through the SDK callback. A missing resource
        // cannot have a postpass and must not poison the next frame.
        let (Some(list), Some(out)) = (unsafe {
            (
                ID3D12GraphicsCommandList::from_raw_borrowed(&desc.list),
                ID3D12Resource::from_raw_borrowed(&desc.outputs[0].resource),
            )
        }) else {
            return;
        };
        let d = unsafe { out.GetDesc() };
        if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || d.DepthOrArraySize != 1
            || d.MipLevels != 1
            || d.Width != u64::from(f.display[0])
            || d.Height != f.display[1]
            || d.SampleDesc.Count != 1
            || d.Format != FORMAT
            || !d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
            || unsafe { list.GetType() } != D3D12_COMMAND_LIST_TYPE_DIRECT
            || out == &f.back
            || f.hudless.as_ref() == Some(out)
        {
            return;
        }
        // The SDK can request an independent reset when enabling its
        // context. Seed history on this frame; do not treat it as a failure.
        f.reset |= desc.reset;
        let src = crate::dlssfg::PICTURE_REST;
        let dst = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        // SAFETY: the preceding show list leaves the private back copy in
        // PICTURE_REST. All the other copies are already COMPUTE_READ. The
        // postpass writes only the generated UAV and restores all states.
        unsafe { list.ResourceBarrier(&[crate::host::transition(&f.back, src, dst)]) };
        job.flight = Some(job.state.record_proxy(
            list,
            &fgcar::RecordInputs {
                depth: &f.depth,
                vectors: &f.vectors,
                output: out,
                backbuffer: &f.back,
                hudless: f.hudless.as_ref(),
                separate_ui_planes: f.separate_ui,
                display_size: f.display,
                format: FORMAT,
                rect: f.rect,
                render: f.render,
                vectors_size: f.vectors_size,
                vectors_scale: f.vectors_scale,
                depth_inverted: f.inverted,
                fov: f.fov,
                reset: f.reset,
            },
        ));
        unsafe { list.ResourceBarrier(&[crate::host::transition(&f.back, dst, src)]) };
    });
}

struct Runner {
    layout: Layout,
    state: fgcar::State,
    last: Option<u64>,
    fence: ID3D12Fence,
    sent: u64,
    // A prepare fence is too early. Hold the input copies and both table
    // leases until a signal *after* Present on the interpolation queue.
    pending: VecDeque<(u64, Inputs, fgcar::Flight)>,
    disabled: bool,
    recorded: u64,
    resolved: u64,
    skipped: u64,
    resets: u64,
}

impl Runner {
    fn new(layout: Layout) -> Result<Self, String> {
        let host = crate::host::host().ok_or("no device")?;
        let state = fgcar::State::for_proxy(layout.render, layout.display, FORMAT)?;
        // SAFETY: the fence belongs to this generation context alone.
        let fence = unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }
            .map_err(|e| e.to_string())?;
        Ok(Self {
            layout,
            state,
            fence,
            last: None,
            pending: VecDeque::with_capacity(MAX_FLIGHTS),
            sent: 0,
            disabled: false,
            recorded: 0,
            resolved: 0,
            skipped: 0,
            resets: 0,
        })
    }

    fn reset(&mut self) {
        self.state.reset();
        self.last = None;
    }

    fn skip(&mut self, why: &'static str) {
        self.reset();
        self.skipped += 1;
        if self.skipped == 1 || self.skipped.is_multiple_of(240) {
            tracing::info!(why, skipped = self.skipped, "FSR proxy car: skipped");
        }
    }

    fn present<T>(
        &mut self,
        owner: usize,
        host: &Host,
        mut f: Inputs,
        show: impl FnOnce() -> T,
    ) -> T {
        // SAFETY: the fence stays live as long as this runner.
        let done = unsafe { self.fence.GetCompletedValue() };
        if done == u64::MAX || self.disabled {
            return show();
        }
        while self.pending.front().is_some_and(|(n, ..)| *n <= done) {
            self.pending.pop_front();
        }
        if self.pending.len() >= MAX_FLIGHTS {
            self.skip("queue busy");
            return show();
        }
        if !self.layout.accepts(&f) {
            if self.skipped == 0 {
                // SAFETY: retained copies.
                let depth_format = unsafe { f.depth.GetDesc() }.Format.0;
                let motion_format = unsafe { f.vectors.GetDesc() }.Format.0;
                tracing::info!(depth_format,motion_format, hudless=f.hudless.is_some(),
                    separate_ui=f.separate_ui,exact=f.exact_picture,render=?f.render,display=?f.display,
                    "FSR proxy car: unsupported input");
            }
            self.skip("inputs");
            return show();
        }
        f.reset |= !contiguous(self.last, f.frame);
        let job = Ticket {
            owner,
            inputs: f,
            state: std::mem::take(&mut self.state),
            flight: None,
        };
        if let Some(job) = ACTIVE.with(|cell| {
            let Ok(mut slot) = cell.try_borrow_mut() else {
                return Some(job);
            };
            if slot.is_some() {
                return Some(job);
            }
            *slot = Some(job);
            None
        }) {
            self.state = job.state;
            self.skip("nested present");
            return show();
        }
        let result = show();
        let Some(job) = ACTIVE.with(|c| c.take()) else {
            self.disabled = true;
            return result;
        };
        self.state = job.state;
        if let Some(flight) = job.flight {
            self.recorded += 1;
            self.resets += u64::from(job.inputs.reset);
            self.resolved += u64::from(flight.resolved() && flight.marked());
            if flight.marked() && (flight.resolved() || job.inputs.reset) {
                self.last = Some(job.inputs.frame);
            } else {
                self.skip("mask or resolve unavailable");
            }
            self.sent += 1;
            self.pending.push_back((self.sent, job.inputs, flight));
            if let Err(e) = host.after_proxy(&self.fence, self.sent) {
                // Hold all leases until the SDK drain; never retry with a
                // lost device or return a slot while its GPU owner is unknown.
                self.disabled = true;
                tracing::warn!(error=%e,"FSR proxy car: disabled after queue signal failure");
            }
            if self.recorded <= 2 || self.recorded.is_multiple_of(120) {
                tracing::info!(
                    recorded = self.recorded,
                    resolved = self.resolved,
                    skipped = self.skipped,
                    resets = self.resets,
                    in_flight = self.pending.len(),
                    "FSR proxy car: progress"
                );
            }
        } else {
            self.skip("no matching generation callback");
        }
        result
    }
}

/// Creates the seven mask PSOs and the in-place resolve on a background
/// worker. FSR keeps presenting normally while they warm up.
pub(crate) struct Driver {
    owner: usize,
    ready: Arc<Mutex<Option<Runner>>>,
}

impl Driver {
    pub(super) fn start(
        owner: usize,
        provider: &str,
        display: [u32; 2],
        render: [u32; 2],
        format: DXGI_FORMAT,
    ) -> Option<Self> {
        if !crate::drive::allowed("KN_PROXY_CAR") || !super::proxy() {
            return None;
        }
        let native_rdna3 = !crate::host::on_wine()
            && !crate::vr::enabled()
            && crate::host::host_amd_gen() == Some(crate::amdgen::AmdGen::Rdna3);
        if !super::tested_proxy()
            || !supported(provider, format, native_rdna3, fgcar::on())
        {
            tracing::info!(
                provider,
                ?format,
                native_rdna3,
                "FSR proxy car: stock path, unsupported configuration"
            );
            return None;
        }
        // Do not replace a handler whose async retirement could not be
        // confirmed. Retry only after its own graphics fence has advanced.
        if !previous_retired() {
            tracing::warn!("FSR proxy car: previous context still pending, staying on stock");
            return None;
        }
        let layout = Layout { display, render };
        let room = crate::cardmem::figures().map_or(0, |f| f.target().saturating_sub(f.used));
        if !layout.fits(room) {
            tracing::info!(
                room_mib = room >> 20,
                "FSR proxy car: not armed, budget or dimensions"
            );
            return None;
        }
        let ready = Arc::new(Mutex::new(None));
        let publish = ready.clone();
        let warm = std::thread::Builder::new()
            .name("kn-car-prepare".into())
            .spawn(move || match Runner::new(layout) {
                Ok(runner) => {
                    *publish.lock().unwrap_or_else(|e| e.into_inner()) = Some(runner);
                    tracing::info!(?render, output=?layout.display, "FSR proxy car: ready, in-place resolve");
                }
                Err(why) => tracing::warn!(%why,"FSR proxy car: using stock generation"),
            });
        if let Err(e) = warm {
            tracing::warn!(error=%e,"FSR proxy car: warmup unavailable");
            return None;
        }
        Some(Self { owner, ready })
    }

    pub(crate) fn present<T>(&self, host: &Host, f: Inputs, show: impl FnOnce() -> T) -> T {
        let runner = self.ready.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(mut runner) = runner else {
            return show();
        };
        let result = runner.present(self.owner, host, f, show);
        *self.ready.lock().unwrap_or_else(|e| e.into_inner()) = Some(runner);
        result
    }

    /// Called only after a successful AMD WAIT_FOR_PRESENTS, never while
    /// the proxy is dispatching.
    pub(super) fn drained(&self) {
        let mut guard = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = guard.as_mut() {
            r.pending.clear();
            r.reset();
            tracing::info!(
                recorded = r.recorded,
                resolved = r.resolved,
                skipped = r.skipped,
                resets = r.resets,
                "FSR proxy car: drained"
            );
        }
    }
}

// The application's one proxy can outlive a failed drain. Do not recycle
// its input copies, mask/resolve resources or tables on this error path.
// A new handler cannot arm while any of these are still in use.
static OUTSTANDING: Mutex<Vec<Runner>> = Mutex::new(Vec::new());

fn previous_retired() -> bool {
    let mut jobs = OUTSTANDING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: each runner owns the fence. MAX indicates a removed device.
    jobs.retain(|r| unsafe { r.fence.GetCompletedValue() } < r.sent);
    jobs.is_empty()
}
impl Drop for Driver {
    fn drop(&mut self) {
        let mut guard = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = guard.take()
            && !r.pending.is_empty()
            // SAFETY: the runner owns this fence. MAX means a lost device.
            && unsafe { r.fence.GetCompletedValue() } < r.sent
        {
            tracing::warn!(
                pending = r.pending.len(),
                "FSR proxy car: keeping outstanding resources after failed drain"
            );
            OUTSTANDING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gate_and_history() {
        assert!(supported("3.1.6", FORMAT, true, true));
        assert!(!supported("4.0.2", FORMAT, true, true));
        assert!(!supported("3.1.6", FORMAT, false, true));
        assert!(!supported("3.1.6", FORMAT, true, false));
        assert!(!supported(
            "3.1.6",
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            true,
            true
        ));
        assert!(contiguous(Some(77), 78));
        for last in [None, Some(0), Some(78), Some(u64::MAX)] {
            assert!(!contiguous(last, 78));
        }
    }
    #[test]
    fn no_duplicate_or_stale_generation() {
        let valid = |owner, id, called, n, state| accepts(8, 99, called, owner, id, n, state);
        let u = ffx::STATE_UNORDERED_ACCESS;
        assert!(valid(8, 99, false, 1, u));
        assert!(!valid(8, 98, false, 1, u));
        assert!(!valid(7, 99, false, 1, u));
        assert!(!valid(8, 99, true, 1, u));
        assert!(!valid(8, 99, false, 0, u));
        assert!(!valid(8, 99, false, 1, ffx::STATE_COMPUTE_READ));
        assert!(!valid(8, 99, false, 2, u));
    }
    #[test]
    fn admission_reserves_real_texture_cost_and_streaming_slack() {
        let full = Layout {
            display: [3840, 2160],
            render: [2224, 1248],
        };
        assert!(full.fits(320 * MIB));
        assert!(!full.fits(319 * MIB));
        assert!(
            !Layout {
                display: [0, 2160],
                ..full
            }
            .fits(u64::MAX)
        );
        assert!(
            !Layout {
                render: [4096, 2160],
                ..full
            }
            .fits(u64::MAX)
        );
        assert!(
            !Layout {
                display: [u32::MAX, u32::MAX],
                ..full
            }
            .fits(u64::MAX)
        );
    }
}
