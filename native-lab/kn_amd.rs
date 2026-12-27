//! Small D3D12 binding to the already loaded AMD display driver. ABI and call
//! order: GPUOpen-LibrariesAndSDKs/AntiLag2-SDK, ffx_antilag2_dx12.h,
//! 390aa4a8c8655d0ae6e90079db2c85e103a96da3. No DLL search or installation.
//!
//! Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//! The above copyright notice and this permission notice shall be included in
//! all copies or substantial portions of the Software.
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
//! THE SOFTWARE.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, s};

const ID: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);
type Factory = unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;

#[repr(C)]
struct Table {
    _base: IUnknown_Vtbl,
    update: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct Mode {
    bytes: u32,
    version: u32,
    enabled: u32,
    pad: u32,
    text: *const u8,
    length: u32,
    max_fps: u32,
}

#[repr(C)]
struct Signal {
    bytes: u32,
    version: u32,
    flags: u32,
    pad: u32,
    index: u64,
    reserved: [u64; 19],
}

const _: () = {
    assert!(size_of::<Mode>() == 32 && std::mem::offset_of!(Mode, text) == 16);
    assert!(size_of::<Signal>() == 176 && std::mem::offset_of!(Signal, index) == 16);
    assert!(std::mem::offset_of!(Table, update) == 3 * size_of::<usize>());
};

#[derive(Clone, Copy)]
pub(super) enum Marker {
    Submitted,
    Present { generated: bool },
}

impl Marker {
    fn flags(self) -> u32 {
        match self {
            Self::Submitted => 1 << 5,
            Self::Present { generated } => (1 << 2) | ((generated as u32) << 3),
        }
    }
}

pub(super) struct Driver {
    interface: IUnknown,
    enabled: AtomicBool,
}

// SAFETY: The SDK specifies one device context shared by input, render and
// present threads. Only the input thread changes mode. The two delivery
// callbacks send stack-local marker structures. An Arc retains the interface
// through each call, including a possibly blocking input wait.
unsafe impl Send for Driver {}
unsafe impl Sync for Driver {}

impl Driver {
    pub(super) fn open(device: &ID3D12Device) -> Result<Self, String> {
        // SAFETY: resolve only the documented AMD extension on the module
        // already loaded by the owner of this live D3D12 device.
        let import = unsafe {
            let dll = GetModuleHandleA(s!("amdxc64.dll")).map_err(|_| "no AMD D3D12 module")?;
            GetProcAddress(dll, s!("AmdExtD3DCreateInterface")).ok_or("no AMD extension factory")?
        };
        let mut ptr = std::ptr::null_mut();
        // SAFETY: PFNAmdExtD3DCreateInterface, with a real ID3D12Device.
        let hr = unsafe {
            let create: Factory = std::mem::transmute(import);
            create(device.as_raw(), &ID, &mut ptr)
        };
        if hr.0 != 0 || ptr.is_null() {
            return Err(format!("Anti-Lag 2 interface unavailable ({hr:?})"));
        }
        let ctx = Self {
            // SAFETY: the factory handed us exactly one owned COM reference.
            interface: unsafe { IUnknown::from_raw(ptr) },
            enabled: AtomicBool::new(false),
        };
        // Initialize in the disabled state, never pace preflight or compilation.
        let hr = ctx.mode(false);
        if hr.0 != 0 {
            return Err(format!("Anti-Lag 2 initialization refused ({hr:?})"));
        }
        Ok(ctx)
    }

    fn call(&self, data: *mut c_void) -> HRESULT {
        let ptr = self.interface.as_raw();
        // SAFETY: the returned object has the IAmdExtAntiLagApi IID and this
        // exact vtable. Callers pass a live v1/v2 structure or SDK null tick.
        unsafe { ((**ptr.cast::<*const Table>()).update)(ptr, data) }
    }

    fn mode(&self, on: bool) -> HRESULT {
        let mut msg = Mode {
            bytes: size_of::<Mode>() as u32,
            version: 1,
            enabled: if on { 1 } else { 2 },
            pad: 0,
            text: std::ptr::null(),
            length: 0,
            max_fps: 0,
        };
        let hr = self.call((&raw mut msg).cast());
        if hr.is_ok() {
            self.enabled.store(on, Ordering::Release);
        }
        hr
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub(super) fn update(&self, run: bool) -> Result<(), HRESULT> {
        if self.enabled() != run {
            let hr = self.mode(run);
            if hr.is_err() {
                return Err(hr);
            }
        }
        // A mode packet does NOT replace the per-frame delay. Do not send
        // another state packet each frame. S_FALSE is accepted by the SDK.
        let hr = self.call(std::ptr::null_mut());
        if hr.0 == 0 || hr.0 == 1 {
            Ok(())
        } else {
            Err(hr)
        }
    }

    pub(super) fn mark(&self, what: Marker) -> Result<(), HRESULT> {
        let mut msg = Signal {
            bytes: size_of::<Signal>() as u32,
            version: 2,
            flags: what.flags(),
            pad: 0,
            index: 0,
            reserved: [0; 19],
        };
        let hr = self.call((&raw mut msg).cast());
        if hr.is_ok() { Ok(()) } else { Err(hr) }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        if self.enabled() {
            let _ = self.mode(false);
        }
        // The IUnknown releases the factory reference exactly once.
    }
}

#[test]
fn kn_lab_amd_sdk_flags_do_not_confuse_a_present_with_a_tick() {
    assert_eq!(Marker::Submitted.flags(), 32);
    assert_eq!(Marker::Present { generated: false }.flags(), 4);
    assert_eq!(Marker::Present { generated: true }.flags(), 12);
}
