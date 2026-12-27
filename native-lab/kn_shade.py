"""Local render.pack change for the road newly revealed by moving objects.

Based on the material distinction confirmed by VictorGabb and TrustNo1:
https://git.gtahub.st/TrustNo1/Darner/issues/1252#issuecomment-1221688
https://git.gtahub.st/TrustNo1/Darner/issues/1280#issuecomment-1224732
"""
from pathlib import Path

HERE = Path(__file__).resolve().parent
RESOLVE = "34fb51b8a0312e82"


def uncovered(source):
    begin = "        if (!(wSum > 0.0f))\n        {\n"
    end = "        }\n        else\n        {\n            lightFound = true;"
    if source.count(begin) != 1 or source.count(end) != 1:
        raise ValueError("Indirect light history test changed")
    left, rest = source.split(begin)
    middle, right = rest.split(end)
    if (middle.count("float4 nearby = light_nearby(") != 1 or
            "lightFound = lightNearby;" not in middle or
            "if ((enableReproj != 0u) & !lightFound)" not in right or
            right.count("light_released(light_round(") != 1):
        raise ValueError("Expected a single nearby fallback followed by current-frame smoothing")
    # The else must continue to belong to the validity test: don't divide by
    # wSum on a disoccluded, non-foliage pixel. No changes to valid history.
    body = "".join("    " + line for line in middle.splitlines(keepends=True))
    return (left + begin +
            "            // KN: a newly revealed road must not inherit the bumper's old light.\n"
            "            if (surfaceClass == LEAVES) // KN_LEAF_HISTORY\n"
            "            {\n" + body + "            }\n" + end + right)


def heap_fixture(change, test):
    """Support both the tabled reference and the real AMD pack in the GPU test.

    The stock fixture binds NVIDIA's register layout only. AMD uses descriptor
    indices from t252 and byte offsets from t253. All synthetic raw views start
    at byte zero. This affects the offscreen test, never a runtime signature.
    """
    change(test, '''        let mut list = vec![0u32; 64];
        LISTED.iter().zip(28..).for_each(|(&entry, at)| list[entry] = at);
        let raw = [camera, exposures.clone(), exposures, list].map(|w| buffer(&w));''',
           '''        // KN: two disjoint table lists in t252. See 34fb51b8a0312e82.compute.tabled.
        let mut list = vec![0u32; 192];
        const S: usize = 128;
        let reads = [S+5,S+9,S+13,80,S+7,S+14,56,58,65,86,S+1,S+2,S+3,S+4,S+6,S+8,S+10,S+11,S+12,S+15];
        let writes = [20,21,16,18,17,19,24,25,LISTED[0],LISTED[1],LISTED[2]];
        for (i,k) in reads.into_iter().enumerate() { list[k]=i as u32; }
        for (i,k) in writes.into_iter().enumerate() { list[S+k]=20+i as u32; }
        for (i,k) in [S+28,120,123,S+27,S,38,23].into_iter().enumerate() { list[k]=31+i as u32; }
        let raw = [camera, exposures.clone(), exposures, list, vec![0;64]].map(|w| buffer(&w));''')
    change(test, 'raw: &[ID3D12Resource; 4],', 'raw: &[ID3D12Resource; 5],')
    change(test, 'NumDescriptors: 32, Flags:', 'NumDescriptors: 40, Flags:')
    anchor = '        let range = |kind, count, at|'
    change(test, anchor, '''        for (i,view) in constants.iter().chain(&raw[..3]).enumerate() {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV {
                    NumElements: (view.GetDesc().Width / 4) as u32,
                    Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() } },
            };
            gpu.device.CreateShaderResourceView(view, Some(&desc), place(31+i));
        }
''' + anchor)
    change(test, '[128, 129, 130, 252].map', '[128, 129, 130, 252, 253].map')
    change(test, 'SetComputeRootDescriptorTable(9,', 'SetComputeRootDescriptorTable(10,')
    change(test, 'SetComputeRoot32BitConstants(0, 8, [0u32; 8].as_ptr()',
           'SetComputeRoot32BitConstants(0, 8, [0u32,0,0,0,0,128*32,0,0].as_ptr()')


def adapt(result, change, add):
    for form in ("", ".rooted"):
        key = f"shaders/replace/{RESOLVE}.compute{form}.hlsl"
        result[key] = uncovered(result[key].decode()).encode()
    test = "render/renewed/nearby.rs"
    heap_fixture(change, test)
    change(test, "fn a_point_whose_own_light_is_gone_takes_it_from_nearby()",
           "fn only_leaves_whose_own_light_is_gone_take_it_from_nearby()")
    change(test, 'about(s.says(&said, [x, 10]), mixed(8.0), 8, "beside what was in front");',
           '''// Only columns 20 and 21 lost depth correspondence, 19 and 22 keep valid history.
            let (light,n)=if kind==LEAVES || x/2!=10 {(mixed(8.0),8)}else{(NOW.light,1)};
            about(s.says(&said, [x, 10]),light,n,"beside what was in front");''')
    change(test,'about(s.says(&said, [20, 25]), mixed(8.0), 4, "a mirroring one");',
           '''let (light,n)=if kind==LEAVES{(mixed(8.0),4)}else{(NOW.light,1)};
        about(s.says(&said, [20, 25]),light,n,"a mirroring one");''')
    add(test, (HERE / "kn_light_test.rs").read_text("utf8"))
    add("render/fsr_generated_tests.rs", (HERE / "kn_edge_test.rs").read_text("utf8"))
    change("render/kn_preflight.rs", "    let ok = ready(places);",
           '''    let ok = ready(places);
    tracing::info!("KN_NATIVE_SHADE build=leaf-road-v1 shader=34fb51b8a0312e82 title_started=false");''')
