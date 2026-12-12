//! Standalone preflight for support reports. No game image, settings,
//! graphics window, shader pipeline preparation or live swap chain.
use super::*;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIDevice, IDXGIFactory4,
};

/// Test the selected render adapter and production DLLs, not game output.
/// Only called by the standalone command, before the host exists.
pub fn diagnose() -> Result<(), String> {
    if CORE.get().is_some() || API.get().is_some() {
        return Err("Run nvidia-check in a fresh process".to_owned());
    }
    println!("NVIDIA Streamline 2.14.16 / DLSS Frame Generation / Reflex");
    let installed = selection::verified_production();
    match &installed {
        Ok(_) => println!("Runtime: OK (7 exact production files, all signatures verified)"),
        Err(why) => println!("Runtime: unavailable ({why}); extract the full bin/streamline directory"),
    }
    let request = selection::requested();
    // As for normal launches, slInit precedes the very first DXGI call.
    let core = request.and_then(|_| installed.is_ok().then(load));
    let result = inspect(core.as_ref());
    if let Some(Ok(core)) = core {
        // SAFETY: inspect has dropped any temporary device and proxies;
        // no submit threads were ever started in this process.
        unsafe { (core.shutdown)() };
    }
    result.map_err(|e| format!("D3D12 adapter check failed: {e}"))
}

fn inspect(core: Option<&Result<Core, String>>) -> windows::core::Result<()> {
    // SAFETY: normal high-performance selection, then look up this exact
    // device rather than enumerating a second, possibly different, GPU.
    let (device, adapter, desc) = unsafe {
        let device = crate::host::create_host_device()?;
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid())?;
        let desc = adapter.GetDesc1()?;
        (device, adapter, desc)
    };
    let end = desc
        .Description
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(desc.Description.len());
    let name = String::from_utf16_lossy(&desc.Description[..end]);
    println!(
        "D3D12 adapter: {name} [{:04x}:{:04x}], {} MiB dedicated",
        desc.VendorId,
        desc.DeviceId,
        desc.DedicatedVideoMemory >> 20
    );
    // SAFETY: querying the local adapter; no profile or driver changes.
    if let Ok(version) = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) } {
        println!("Driver: {}", crate::amdgen::driver_version(version));
    }
    if desc.VendorId != 0x10de {
        if desc.VendorId == 0x1002 {
            println!("Route: AMD; FidelityFX pacing on eligible RDNA 3 setups. No NVIDIA proxy.");
        } else {
            println!("Route: existing non-NVIDIA backend. No NVIDIA proxy.");
        }
    } else {
        match core {
            None => println!("Route: built-in backend (runtime missing, disabled or no NVIDIA PnP candidate)."),
            Some(Err(reason)) => println!("Route: built-in backend ({reason})"),
            Some(Ok(core)) => match attach(core, &device) {
                Err(reason) => println!("Route: built-in backend ({reason})"),
                Ok(_) => println!(
                    "Route: eligible for Streamline DLSS-G + Reflex. Final selection needs a compatible upscaler, F10 settings and a working swap chain."
                ),
            },
        }
    }
    println!("No game was started. This checks eligibility, not generated FPS.");
    Ok(())
}
