"""Compile the project's existing v0.30.2 vehicle shaders for the PC backend."""
import os
from pathlib import Path
import subprocess
import tempfile
from chase import overlay

HERE=Path(__file__).resolve().parent
SOURCE=HERE.parent/"crates/kn-gpu/src/fgcar"


def programs():
    default=Path(os.environ.get("ProgramFiles(x86)",r"C:\Program Files (x86)"))/"Windows Kits/10/bin/10.0.26100.0/x64/dxc.exe"
    dxc=Path(os.environ.get("DXC") or default)
    if not dxc.is_absolute() or not dxc.is_file():
        raise ValueError("Choose the Windows SDK's x64 dxc.exe with DXC")
    out={}
    with tempfile.TemporaryDirectory(prefix="kn-vehicle-") as tmp:
        for file in ("mask.hlsl","resolve.hlsl"):
            overlay(SOURCE/file,Path(tmp)/file)
        for n in range(8):
            shader,macro=("mask.hlsl",f"PASS={n}") if n<7 else ("resolve.hlsl","KN_RESOLVE_IN_PLACE=1")
            key=f"kn-car-{n}.dxil"
            to=Path(tmp)/key
            subprocess.run([str(dxc),"-T","cs_6_0","-E","main","-HV","2018","-O3","-Ges","-D",macro,
                    "-Qstrip_debug","-Qstrip_reflect","-Fo",str(to),str(Path(tmp)/shader)],
                    check=True,timeout=40,creationflags=subprocess.CREATE_NO_WINDOW)
            code=to.read_bytes()
            if not code.startswith(b"DXBC") or not b"DXIL" in code:
                raise ValueError("Invalid SDK output")
            out[key]=code
    return out


def adapt(result,lib,change):
    for filename,code in programs().items():
        result["native/crates/darner-pc/shaders/"+filename]=code
    result[lib+"render/kn_car.rs"]=(HERE/"kn_car.rs").read_bytes()
    result[lib+"render/kn_car_tests.rs"]=(HERE/"kn_car_tests.rs").read_bytes()
    result[lib+"render/kn_counts.rs"]=(HERE/"kn_counts.rs").read_bytes()
    change("render/mod.rs","mod kn_meter;","mod kn_meter;\nmod kn_car;")
    # A D32S8 typed stencil view must name plane 1, not the default depth plane.
    passes="render/passes.rs"
    change(passes,"Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() }",
           """Texture2D: D3D12_TEX2D_SRV { MipLevels: 1,
                        PlaneSlice: u32::from(read.is_some_and(|r| matches!(r.1, DXGI_FORMAT_X32_TYPELESS_G8X24_UINT | DXGI_FORMAT_X24_TYPELESS_G8_UINT))),
                        ..Default::default() }""")
    key="render/fsr_generated.rs"
    change(key,"pub(super) unsafe fn old(","pub(in crate::render) unsafe fn old(")
    change(key,"    distances: Mutex<Distances>,","    distances: Mutex<Distances>,\n    pub(in crate::render) kn_car: Option<Mutex<crate::render::kn_car::Car>>,")
    change(key,"let made = Generation { library, context: context as usize, format: of.format, size: of.size, next: AtomicU64::new(0), distances: Mutex::default() };",
           "let mut made = Generation { library, context: context as usize, format: of.format, size: of.size, next: AtomicU64::new(0), distances: Mutex::default(), kn_car: None };")
    tag='        tracing::info!("frame generation: FSR\'s is made for'
    change(key,tag,"        made.kn_car = crate::render::kn_car::Car::for_frame(device, of, &name).map(Mutex::new);\n"+tag)
    screen="render/screen_generated.rs"
    change(screen,"                        feature.record(&list, &fsrg::Work { swap_chain, picture, into, inputs, view, earlier: before, milliseconds, reset, bright })",
           """                        let work = fsrg::Work { swap_chain, picture, into, inputs, view, earlier: before, milliseconds, reset, bright };
                        let result = feature.record(&list, &work);
                        if let Some(guard) = &feature.kn_car {
                            let mut car = guard.lock().unwrap_or_else(|e| e.into_inner());
                            car.record(&list, &work, result.is_ok() && of.over.is_some(), &self.air.fence, self.air.n+1);
                        }
                        result""")
    change(screen, "struct Feature {", """// The most-used car descriptor table wraps after 64/4 frames.
const _: () = assert!(super::IN_THE_AIR * 4 <= 64);
struct Feature {""")
    result[lib+"render/screen_tests.rs"]+=("\n"+(HERE/"kn_uhd_test.rs").read_text("utf8")+"\n").encode()
    result[lib+"render/kn_car.rs"]+=b"\n#[cfg(test)]\nimpl Car { pub(super) fn resolved(&self)->u64 { self.valid } pub(super) fn samples(&self)->u64 { self.samples } }\n"
    result[lib+screen]+=b"""
#[cfg(test)]
impl Generated {
    pub(super) fn kn_samples(&self)->u64{
        match self.feature.as_deref().map(|f|&f.library) {
            Some(Library::Fsr(f))=>f.kn_car.as_ref().map_or(0,|car|car.lock().unwrap().samples()),
            _=>0,
        }
    }
    pub(super) fn kn_resolved(&self)->u64{
        match self.feature.as_deref().map(|f|&f.library) {
            Some(Library::Fsr(f))=>f.kn_car.as_ref().map_or(0,|car|car.lock().unwrap().resolved()),
            _=>0,
        }
    }
}
"""
    change("render/kn_preflight.rs","    let ok = ready(places);",
           """    let ok = ready(places);
    tracing::info!("KN_NATIVE_CAR build=chase-v2 program_count=8 title_started=false");
    tracing::info!("KN_NATIVE_EDGE build=warp-v1 enabled={} title_started=false", crate::engine::budget::kn_hud());""")
