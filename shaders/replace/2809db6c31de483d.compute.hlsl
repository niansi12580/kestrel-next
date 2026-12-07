// 2809db6c31de483d, compute: coalesced wave-wide ray bin chunk offset generator.
// Interface: user data b0 space0 8 dwords [5:1/Table/0, 6:0/Other(260)/0];
// raw SRVs t space1 [252, 253].

cbuffer UserData : register(b0, space0) {
    uint4 ud[2];
};

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

static const uint NULL_SLOT = 999999u;
static const uint HEAP_VIEW_SLOT = 606783u;
static const uint MAX_BYTE = 2147483584u;

uint table_entry(uint table_ud, uint byte_off) {
    return table_lists.Load(((table_ud + byte_off) >> 5u) << 2u);
}

uint view_shift(uint e) {
    return view_shifts.Load(min(e, 2097151u) << 2u);
}

ByteAddressBuffer cbv_view(uint e) {
    return ResourceDescriptorHeap[min((e >> 31u) != 0u ? HEAP_VIEW_SLOT : e, NULL_SLOT)];
}

uint cbv_base(uint e) {
    return (e >> 31u) != 0u ? (e << 4u) : 0u;
}

[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID) {
    uint tid = ((gid.x + ud[1].z) << 6u) + gtid.x;
    uint base = ud[1].y;

    uint e_par = table_entry(base, 128u);
    ByteAddressBuffer params = cbv_view(e_par);
    uint b_par = cbv_base(e_par);

    uint2 dims = params.Load2(min(b_par + 144u, MAX_BYTE));
    if (tid >= dims.x * dims.y) {
        return;
    }

    uint stride = params.Load(min(b_par + 500u, MAX_BYTE));
    Buffer<float4> srv_counts = ResourceDescriptorHeap[min(table_entry(base, 0u), NULL_SLOT)];
    RWBuffer<float4> uav_chunks = ResourceDescriptorHeap[min(table_entry(base, 32u), NULL_SLOT)];

    uint e_cnt = table_entry(base, 64u);
    RWByteAddressBuffer uav_counter = ResourceDescriptorHeap[min(e_cnt, NULL_SLOT)];
    uint s_cnt = view_shift(e_cnt);

    RWBuffer<float4> uav_offsets = ResourceDescriptorHeap[min(table_entry(base, 96u), NULL_SLOT)];

    uint cell_base = (tid * stride) << 15u;
    uint idx_base = tid << 3u;

    uint cnt[8];
    uint prefix[8];
    uint chunks[8];
    uint running = 0u;
    uint total_chunks = 0u;

    [unroll]
    for (uint j = 0u; j < 8u; ++j) {
        uint c = asuint(srv_counts[idx_base + j].x);
        float f_run = asfloat(running);
        uav_offsets[idx_base + j] = float4(f_run, f_run, f_run, f_run);
        cnt[j] = c;
        prefix[j] = running;
        uint n = (c + 31u) >> 5u;
        chunks[j] = n;
        total_chunks += n;
        running += c;
    }

    uint wave_total = WaveActiveSum(total_chunks);
    if (wave_total == 0u) {
        return;
    }

    uint wave_base = 0u;
    if (WaveIsFirstLane()) {
        uav_counter.InterlockedAdd(s_cnt, wave_total, wave_base);
    }
    uint out_idx = WaveReadLaneFirst(wave_base) + WavePrefixSum(total_chunks);

    if (total_chunks == 0u) {
        return;
    }

    [unroll]
    for (uint j = 0u; j < 8u; ++j) {
        uint n = chunks[j];
        if (n != 0u) {
            uint last_tag = cnt[j] << 27u;
            uint base_val = cell_base + prefix[j];
            uint last_k = n - 1u;
            [loop]
            for (uint k = 0u; k < n; ++k) {
                uint packed = ((base_val + (k << 5u)) & 0x07FFFFFFu) | ((k == last_k) ? last_tag : 0u);
                float f_packed = asfloat(packed);
                uav_chunks[out_idx] = float4(f_packed, f_packed, f_packed, f_packed);
                out_idx += 1u;
            }
        }
    }
}
