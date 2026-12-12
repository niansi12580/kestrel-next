use super::*;

mod contract;

#[test]
fn adapter_and_telemetry_gates_are_conservative() {
    assert!(supported_adapter(Some(0x10de), false));
    for vendor in [None, Some(0x1002), Some(0x8086), Some(0x1414)] {
        assert!(!supported_adapter(vendor, false));
    }
    assert!(!supported_adapter(Some(0x10de), true));
    assert!(dlssg_result_ok(0));
    assert!(dlssg_result_ok(39));
    assert!(!dlssg_result_ok(4));
    assert!(!dlssg_result_ok(24));
    assert_eq!(SDK_VERSION, 0x0002_000e_0010_fedc);
    assert_eq!(DISABLE_DEBUG_TEXT, 2);
    assert_eq!(USE_DXGI_FACTORY_PROXY, 32);
}

#[test]
#[ignore = "run by itself with the official runtime installed next to the test executable"]
fn signed_sdk_on_current_adapter() {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::D3D12CreateDevice;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
    let dir = selection::folder().unwrap();
    verify_signature(&dir.join("sl.interposer.dll")).unwrap();
    let init = CORE.get_or_init(load);
    match init {
        Ok(_) => eprintln!("slInit: OK"),
        Err(reason) => eprintln!("slInit: {reason}"),
    }
    // SAFETY: query our own test device, not any game process.
    let (device, vendor, id) = unsafe {
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
        let device = device.unwrap();
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).unwrap();
        let desc = adapter.GetDesc1().unwrap();
        (device, desc.VendorId, desc.DeviceId)
    };
    eprintln!("D3D12 selected adapter {vendor:04x}:{id:04x}");
    if let Ok(core) = init {
        let result = check_support(core.supported, &device);
        eprintln!("slIsFeatureSupported(DLSS-G, active LUID): {result:?}");
    } else {
        assert!(init.as_ref().err().unwrap().starts_with("slInit:"));
    }
    bind(&device, Some(vendor));
    if vendor != 0x10de {
        assert!(!ready());
        assert!(!active());
        assert!(models().is_none());
        assert!(api().is_none());
        assert!(!reflex_sleep(1));
    }
    eprintln!("ready={}, proxy={}, refusing non-NVIDIA takeover", ready(), active());
}
