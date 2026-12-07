// fd46520032208bed, compute: bank-conflict-free auto-exposure luminance bilateral grid histogram.
// Interface: user data b0 space0 8 dwords [4:0/Table/0, 5:1/Table/0];
// raw SRVs t space1 [252, 253]; immediate samplers s0..s0 space0.

cbuffer UserData : register(b0, space0) {
    uint4 ud[2];
};

SamplerState samp0 : register(s0, space0);

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

static const uint NULL_SLOT = 999999u;
static const uint HEAP_VIEW_SLOT = 606783u;
static const uint MAX_BYTE = 2147483584u;

groupshared uint g_lds[64][33];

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

[numthreads(8, 8, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID) {
    uint tB = ud[1].x;
    uint tA = ud[1].y;

    Texture2D<float4> tex_a   = ResourceDescriptorHeap[min(table_entry(tA, 64u), NULL_SLOT)];
    Texture2D<float4> tex_b   = ResourceDescriptorHeap[min(table_entry(tA, 32u), NULL_SLOT)];
    Texture2D<float4> tex_lut = ResourceDescriptorHeap[min(table_entry(tA, 0u), NULL_SLOT)];

    uint e_exp = table_entry(tB, 128u);
    ByteAddressBuffer buf_exp = ResourceDescriptorHeap[min(e_exp, NULL_SLOT)];
    uint s_exp = view_shift(e_exp);

    uint e_cb = table_entry(tA, 128u);
    ByteAddressBuffer cb = cbv_view(e_cb);
    uint b_cb = cbv_base(e_cb);

    uint tid = (gtid.x << 3u) + gtid.y;

    [unroll]
    for (uint b = 0u; b < 32u; b++) {
        g_lds[tid][b] = 0u;
    }

    float4 lut4 = tex_lut.Load(int3(4, 0, 0));
    float3 lut2 = tex_lut.Load(int3(2, 0, 0)).xyz;
    float3 lut3 = tex_lut.Load(int3(3, 0, 0)).xyz;
    float exposure_scale = asfloat(buf_exp.Load(min(s_exp, MAX_BYTE)));

    float min_lum = lut4.y;
    float max_lum = lut4.z;

    uint2  u0   = cb.Load2(min(b_cb + 0u, MAX_BYTE));
    float4 c16  = asfloat(cb.Load4(min(b_cb + 16u, MAX_BYTE)));
    uint   u44  = cb.Load(min(b_cb + 44u, MAX_BYTE));
    float4 c48  = asfloat(cb.Load4(min(b_cb + 48u, MAX_BYTE)));
    float4 c64  = asfloat(cb.Load4(min(b_cb + 64u, MAX_BYTE)));
    float4 c80  = asfloat(cb.Load4(min(b_cb + 80u, MAX_BYTE)));
    float4 c96  = asfloat(cb.Load4(min(b_cb + 96u, MAX_BYTE)));
    float4 c112 = asfloat(cb.Load4(min(b_cb + 112u, MAX_BYTE)));
    float4 c128 = asfloat(cb.Load4(min(b_cb + 128u, MAX_BYTE)));
    float4 c144 = asfloat(cb.Load4(min(b_cb + 144u, MAX_BYTE)));
    float4 c160 = asfloat(cb.Load4(min(b_cb + 160u, MAX_BYTE)));
    float4 c176 = asfloat(cb.Load4(min(b_cb + 176u, MAX_BYTE)));
    float4 c192 = asfloat(cb.Load4(min(b_cb + 192u, MAX_BYTE)));
    float4 c208 = asfloat(cb.Load4(min(b_cb + 208u, MAX_BYTE)));
    float  c224 = asfloat(cb.Load(min(b_cb + 224u, MAX_BYTE)));
    uint4  u240 = cb.Load4(min(b_cb + 240u, MAX_BYTE));

    float inv_w = asfloat(u240.x);
    float inv_h = asfloat(u240.y);
    uint  img_w = u240.z;
    uint  img_h = u240.w;

    bool has_blend = (u0.x != 0u);
    bool has_vign  = (u44 != 0u);
    float f0_0 = asfloat(u0.x);
    float f0_1 = asfloat(u0.y);
    float f44  = asfloat(u44);

    float3 v_top  = max(c224.xxx, c144.x * lut2.z + c112.xyz);
    float3 v_bot  = max(c224.xxx, c128.z * lut2.x + c80.xyz);
    float3 v_mid0 = max(c224.xxx, c128.w * lut2.y + c96.xyz);
    float3 v_mid  = mad(c208.z, mad(0.5f, v_top + v_bot, -v_mid0), v_mid0);
    float3 dv_lo  = v_mid - v_bot;
    float3 dv_hi  = v_top - v_mid;

    float3 h_bot  = max(c224.xxx, c192.w * lut3.x + c144.yzw);
    float3 h_top  = max(c224.xxx, c208.y * lut3.z + c176.yzw);
    float3 h_mid0 = max(c224.xxx, c208.x * lut3.y + c160.yzw);
    float3 h_mid  = mad(c208.w, mad(0.5f, h_top + h_bot, -h_mid0), h_mid0);
    float3 dh_lo  = h_mid - h_bot;
    float3 dh_hi  = h_top - h_mid;

    const float EPS     = asfloat(0x322BCC77u);
    const float VIGN_K  = asfloat(0x3F7F8034u);
    const float3 LUMA_W = float3(asfloat(0x3E59999Au), asfloat(0x3F372474u), asfloat(0x3D93A92Au));

    float log_min       = log2(min_lum + EPS);
    float log_max       = log2(max_lum + EPS);
    float log_range     = max(EPS, log_max - log_min);
    float inv_log_range = 1.0f / log_range;

    uint base_x = (gid.x << 6u) + gtid.x;
    uint base_y = (gid.y << 6u) + gtid.y;

    for (uint dy = 0u; dy < 64u; dy += 8u) {
        uint py = base_y + dy;
        if (py >= img_h) {
            break;
        }
        float fy = float(py) + 0.5f;
        float v  = inv_h * fy;
        float vy_off = mad(inv_h, fy, -c16.y);

        float tv_lo = saturate(c80.w + saturate(c128.y * v));
        float tv_hi = saturate(saturate(c128.x * saturate(mad(inv_h, fy, -c96.w))) - c112.w);

        float3 v_a = mad(dv_lo, tv_lo, v_bot);
        float3 v_b = mad(dv_hi, tv_hi, v_mid);
        float3 v_col = mad(v_b - v_a, v, v_a);

        for (uint dx = 0u; dx < 64u; dx += 8u) {
            uint px = base_x + dx;
            if (px >= img_w) {
                break;
            }
            float fx = float(px) + 0.5f;
            float u  = inv_w * fx;

            float3 s_b = tex_b.SampleLevel(samp0, float2(u, v), 0.0f).rgb;

            float th_lo = saturate(c160.x + saturate(c192.z * u));
            float th_hi = saturate(saturate(c192.y * saturate(mad(inv_w, fx, -c176.x))) - c192.x);

            float3 h_a = mad(dh_lo, th_lo, h_bot);
            float3 h_b = mad(dh_hi, th_hi, h_mid);
            float3 h_col = mad(h_b - h_a, u, h_a);

            float3 col = (v_col * s_b) * h_col;

            if (has_blend) {
                float w_vign = 0.0f;
                if (has_vign) {
                    float ux = u - c16.x;
                    float rx = mad(c48.y, vy_off, c48.x * ux) * c16.z;
                    float ry = mad(c48.w, vy_off, c48.z * ux) * c16.w;
                    float d2 = mad(rx, rx, mad(ry, ry, -c64.x));
                    float t  = max(0.0f, c64.w * d2);
                    float w_raw;
                    if (t < 1.0f) {
                        w_raw = 1.0f - exp2(-10.0f * t);
                    } else {
                        float e = (t > 1.0f) ? exp2(10.0f * (t - 2.0f)) : 0.0f;
                        w_raw = VIGN_K + e;
                    }
                    w_vign = saturate(f44 * w_raw);
                }
                float3 s_a = tex_a.SampleLevel(samp0, float2(u, v), 0.0f).rgb;
                float alpha = saturate(mad(w_vign, f0_1, f0_0));
                col = mad(s_a - col, alpha, col);
            }

            float3 scaled = col * exposure_scale;
            float luma = dot(scaled, LUMA_W);
            float clamped = clamp(luma, min_lum, max_lum);
            float norm = saturate((log2(clamped + EPS) - log_min) * inv_log_range);

            float pos = norm * 31.0f;
            uint bin0 = min((uint)pos, 31u);
            uint bin1 = min(bin0 + 1u, 31u);
            float f_hi = frac(pos);
            float f_lo = 1.0f - f_hi;

            float norm512 = norm * 512.0f;
            uint w0 = (uint)(f_lo * 512.0f);
            uint s0 = (uint)(norm512 * f_lo);
            uint w1 = (uint)(f_hi * 512.0f);
            uint s1 = (uint)(norm512 * f_hi);

            g_lds[tid][bin0] += (s0 << 16u) | w0;
            g_lds[tid][bin1] += (s1 << 16u) | w1;
        }
    }

    GroupMemoryBarrierWithGroupSync();

    uint bin = (gtid.y << 3u) + gtid.x;
    if (bin < 32u) {
        uint sum_w_i = 0u;
        uint sum_s_i = 0u;
        [unroll(8)]
        for (uint t = 0u; t < 64u; t++) {
            uint packed = g_lds[t][bin];
            sum_w_i += packed & 0xFFFFu;
            sum_s_i += packed >> 16u;
        }
        float total_w = float(sum_w_i) * (1.0f / 512.0f);
        float total_l = mad(float(sum_s_i) * (1.0f / 512.0f), log_range, total_w * log_min);

        RWTexture3D<float4> out_tex = ResourceDescriptorHeap[min(table_entry(tA, 96u), NULL_SLOT)];
        out_tex[uint3(gid.x, gid.y, bin)] = float4(total_l, total_w, total_l, total_l);
    }
}
