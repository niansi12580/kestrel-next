// 8dd8d739047fe557, compute: wave-coalesced shader bin prefix and bucket list generator.
// Interface: user data b0 space0 12 dwords [4:0/Table/0, 5:1/Table/0, 6..9:2/Constants/0..3, 10:0/Other(260)/0];
// raw SRVs t space1 [252, 253].

cbuffer UserData : register(b0, space0) {
    uint4 ud[3];
};

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

static const uint NULL_SLOT = 999999u;
static const uint MAX_BYTE = 2147483584u;

groupshared uint gs_sum0[2];
groupshared uint gs_sum1[2];
groupshared uint gs_base0;
groupshared uint gs_base1;

uint table_entry(uint table_ud, uint byte_off) {
    return table_lists.Load(((table_ud + byte_off) >> 5u) << 2u);
}

uint view_shift(uint e) {
    return view_shifts.Load(min(e, 2097151u) << 2u);
}

uint shifted_off(uint shift, uint off) {
    uint at = off + shift;
    return min(at < shift ? off : at, MAX_BYTE);
}

[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID) {
    uint tid = ((gid.x + ud[2].z) << 6u) + gtid.x;

    uint tB = ud[1].x;
    uint tA = ud[1].y;
    uint max_bucket = ud[1].z;
    uint denom = max(ud[1].w, 1u);
    uint mode = ud[2].x;
    uint count = ud[2].y;

    uint val0 = 0u;
    uint val1 = 0u;
    bool in_bounds = tid < count;
    if (in_bounds) {
        Buffer<float4> in0 = ResourceDescriptorHeap[min(table_entry(tA, 32u), NULL_SLOT)];
        val0 = asuint(in0[tid].x);
        if (mode != 0u) {
            Buffer<float4> in1 = ResourceDescriptorHeap[min(table_entry(tA, 0u), NULL_SLOT)];
            val1 = asuint(in1[tid].x);
        }
    }

    uint prefix0 = WavePrefixSum(val0);
    uint prefix1 = (mode != 0u) ? WavePrefixSum(val1) : 0u;
    uint w_sum0 = WaveActiveSum(val0);
    uint w_sum1 = (mode != 0u) ? WaveActiveSum(val1) : 0u;

    uint e_cnt = table_entry(tA, 64u);
    RWByteAddressBuffer counter = ResourceDescriptorHeap[min(e_cnt, NULL_SLOT)];
    uint s_cnt = view_shift(e_cnt);

    uint out0;
    uint out1;
    if (WaveGetLaneCount() == 64u) {
        uint base0 = 0u;
        uint base1 = 0u;
        if (WaveIsFirstLane()) {
            if (w_sum0 != 0u) {
                counter.InterlockedAdd(s_cnt, w_sum0, base0);
            }
            if (mode != 0u && w_sum1 != 0u) {
                counter.InterlockedAdd(s_cnt + 4u, w_sum1, base1);
            }
        }
        out0 = WaveReadLaneFirst(base0) + prefix0;
        out1 = (mode != 0u) ? (WaveReadLaneFirst(base1) + prefix1) : 0u;
    } else {
        uint w_idx = gtid.x >> 5u;
        if (WaveIsFirstLane()) {
            gs_sum0[w_idx] = w_sum0;
            if (mode != 0u) {
                gs_sum1[w_idx] = w_sum1;
            }
        }
        GroupMemoryBarrierWithGroupSync();
        if (gtid.x == 0u) {
            uint tot0 = gs_sum0[0] + gs_sum0[1];
            uint base0 = 0u;
            if (tot0 != 0u) {
                counter.InterlockedAdd(s_cnt, tot0, base0);
            }
            gs_base0 = base0;
            if (mode != 0u) {
                uint tot1 = gs_sum1[0] + gs_sum1[1];
                uint base1 = 0u;
                if (tot1 != 0u) {
                    counter.InterlockedAdd(s_cnt + 4u, tot1, base1);
                }
                gs_base1 = base1;
            }
        }
        GroupMemoryBarrierWithGroupSync();
        out0 = gs_base0 + ((w_idx != 0u) ? gs_sum0[0] : 0u) + prefix0;
        out1 = (mode != 0u) ? (gs_base1 + ((w_idx != 0u) ? gs_sum1[0] : 0u) + prefix1) : 0u;
    }

    if (!in_bounds) {
        return;
    }

    RWBuffer<float4> prefix_out0 = ResourceDescriptorHeap[min(table_entry(tA, 224u), NULL_SLOT)];
    float f_out0 = asfloat(out0);
    prefix_out0[tid] = float4(f_out0, f_out0, f_out0, f_out0);

    uint bucket;
    if (tid == count - 1u) {
        bucket = max_bucket - 1u;
    } else if (tid == count - 2u) {
        bucket = max_bucket - 2u;
    } else {
        uint e_meta = table_entry(tB, 1152u);
        ByteAddressBuffer meta = ResourceDescriptorHeap[min(e_meta, NULL_SLOT)];
        uint s_meta = view_shift(e_meta);
        bucket = meta.Load(shifted_off(s_meta, tid * 116u)) >> 22u;
    }

    float f_tid = asfloat(tid);

    if (val0 != 0u) {
        uint e_bu0 = table_entry(tA, 128u);
        RWByteAddressBuffer b_uav0 = ResourceDescriptorHeap[min(e_bu0, NULL_SLOT)];
        uint s_bu0 = view_shift(e_bu0);
        RWBuffer<float4> list_out0 = ResourceDescriptorHeap[min(table_entry(tA, 256u), NULL_SLOT)];
        uint slot0 = 0u;
        [loop]
        for (;;) {
            uint cur = WaveReadLaneFirst(bucket);
            if (bucket == cur) {
                uint max_v = WaveActiveMax(val0);
                uint n_lanes = WaveActiveCountBits(true);
                uint l_off = WavePrefixCountBits(true);
                uint b_base = 0u;
                if (WaveIsFirstLane()) {
                    uint max_b = (max_v + denom - 1u) / denom;
                    uint ignored;
                    uint byte_at = shifted_off(s_bu0, cur << 5u);
                    b_uav0.InterlockedMax(byte_at, max_b, ignored);
                    b_uav0.InterlockedAdd(shifted_off(s_bu0, (cur << 5u) + 4u), n_lanes, b_base);
                }
                slot0 = WaveReadLaneFirst(b_base) + l_off;
                break;
            }
        }
        list_out0[slot0 + bucket * count] = float4(f_tid, f_tid, f_tid, f_tid);
    }

    if (mode != 0u) {
        RWBuffer<float4> prefix_out1 = ResourceDescriptorHeap[min(table_entry(tA, 160u), NULL_SLOT)];
        float f_out1 = asfloat(out1);
        prefix_out1[tid] = float4(f_out1, f_out1, f_out1, f_out1);

        if (val1 != 0u) {
            uint e_bu1 = table_entry(tA, 192u);
            RWByteAddressBuffer b_uav1 = ResourceDescriptorHeap[min(e_bu1, NULL_SLOT)];
            uint s_bu1 = view_shift(e_bu1);
            RWBuffer<float4> list_out1 = ResourceDescriptorHeap[min(table_entry(tA, 96u), NULL_SLOT)];
            uint slot1 = 0u;
            [loop]
            for (;;) {
                uint cur = WaveReadLaneFirst(bucket);
                if (bucket == cur) {
                    uint max_v = WaveActiveMax(val1);
                    uint n_lanes = WaveActiveCountBits(true);
                    uint l_off = WavePrefixCountBits(true);
                    uint b_base = 0u;
                    if (WaveIsFirstLane()) {
                        uint max_b = (max_v + denom - 1u) / denom;
                        uint ignored;
                        uint byte_at = shifted_off(s_bu1, cur << 5u);
                        b_uav1.InterlockedMax(byte_at, max_b, ignored);
                        b_uav1.InterlockedAdd(shifted_off(s_bu1, (cur << 5u) + 4u), n_lanes, b_base);
                    }
                    slot1 = WaveReadLaneFirst(b_base) + l_off;
                    break;
                }
            }
            list_out1[slot1 + bucket * count] = float4(f_tid, f_tid, f_tid, f_tid);
        }
    }
}
