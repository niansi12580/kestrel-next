//! Only calls listed by the Streamline manual integration guide use
//! proxies. Return native queues for all of Kestrel's command submissions,
//! vendor features, resource uploads and cross-queue fences.
use super::*;
use windows::Win32::Graphics::Direct3D12::{D3D12_COMMAND_QUEUE_DESC, ID3D12CommandQueue};
use windows::Win32::Graphics::Dxgi::{IDXGIFactory2, IDXGISwapChain3};
use windows::core::IUnknown;

/// For a native ID3D12Device or IDXGIFactory only. The 2.14.16 proxy
/// constructor takes its own AddRef. The input reference remains borrowed.
/// An interposer in pass-through mode can return OK without a proxy.
pub(super) fn upgrade<T: Interface>(base: &T, upgrade: Upgrade) -> Result<T, String> {
    let mut raw = base.as_raw();
    // SAFETY: a live COM interface and an in/out slot on the startup thread.
    let rc = unsafe { upgrade(&mut raw) };
    if rc != RESULT_OK || raw.is_null() || raw == base.as_raw() {
        return Err(format!("no proxy from slUpgradeInterface (result {rc})"));
    }
    // SAFETY: a new owned proxy of the input type. Restricted to the
    // device/factory interfaces above, not a cast between interface versions.
    Ok(unsafe { T::from_raw(raw) })
}

fn native(proxy: &impl Interface, get: Native) -> Option<IUnknown> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: slGetNativeInterface returns one AddRef even for pass-through.
    let result = unsafe { get(proxy.as_raw(), &mut raw) };
    if result != RESULT_OK || raw.is_null() {
        return None;
    }
    // SAFETY: take that reference; only the IUnknown slots are assumed.
    Some(unsafe { IUnknown::from_raw(raw) })
}

pub(crate) fn create_queue(
    device: &ID3D12Device,
    graphics: bool,
    desc: &D3D12_COMMAND_QUEUE_DESC,
) -> windows::core::Result<ID3D12CommandQueue> {
    if let Some(api) = api() {
        // SAFETY: startup on the host's selected adapter, with the exact
        // same description that the native backend would use.
        if let Ok(proxy) = unsafe { api.queue_device.CreateCommandQueue::<ID3D12CommandQueue>(desc) }
            && let Some(base) = native(&proxy, api.native)
            && let Ok(queue) = base.cast::<ID3D12CommandQueue>()
        {
            if graphics {
                let _ = api.graphics_proxy.set(proxy);
            }
            return Ok(queue);
        }
        fallback("proxy command queue unavailable");
    }
    // SAFETY: ordinary queue on the host device.
    unsafe { device.CreateCommandQueue(desc) }
}

/// A successful factory call alone doesn't guarantee a proxy. Verify the
/// chain itself. When the SDK returned an unwrapped chain, keep that native
/// chain instead of creating a second flip-model swap chain on the HWND.
pub(crate) fn make_swap(
    factory: &IDXGIFactory2,
    make: impl FnOnce(&IDXGIFactory2, &ID3D12CommandQueue) -> windows::core::Result<IDXGISwapChain3>,
) -> Option<IDXGISwapChain3> {
    if PHASE.load(Acquire) != PREPARED {
        return None;
    }
    let api = api()?;
    if !crate::dlssfg::streamline_candidate() {
        fallback("not selected for the active upscaler or generator");
        return None;
    }
    let Some(queue) = api.graphics_proxy.get() else {
        fallback("no graphics proxy");
        return None;
    };
    let proxy = match upgrade(factory, api.upgrade_interface) {
        Ok(f) => f,
        Err(e) => {
            fallback(&e);
            return None;
        }
    };
    let swap = match make(&proxy, queue) {
        Ok(swap) => swap,
        Err(e) => {
            fallback(&format!("proxy swap chain creation failed: {e}"));
            return None;
        }
    };
    if native(&swap, api.native).is_some_and(|base| base.as_raw() != swap.as_raw()) {
        PHASE.store(PRESENTING, Release);
        tracing::info!("presentation backend: NVIDIA Streamline DLSS-G + Reflex (FG follows F10)");
    } else {
        fallback("swap chain proxy not confirmed");
    }
    Some(swap)
}
