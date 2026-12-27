// Native FSR 3.1 only. At half time, testing the two reprojected locations
// is equivalent to reducing each margin by half the absolute displacement.
// An expanding road leaves the display at the sides AND the bottom. Fade
// the unsupported sample to the real, hudless image before any car-mask
// early exit, including the "no car" and fast chase paths. No SDK patch.
bool KnGuardEdge(uint2 pixel, float2 uv, int2 rp)
{
    const float2 size = float2(RectSize);
    const float2 margin = min(uv,1.0f-uv)*size;
    const float2 limit = size*0.245f;
    if (all(margin >= limit))
        return false;
    const float2 flow = LoadHalfMvUv(uv);
    const float2 stepPx = abs(flow*size);
    if (!all(isfinite(stepPx)) || any(stepPx > size))
        return false;
    // Coverage is computed per axis: horizontal motion must not affect the
    // bottom edge and vice versa. No solid border or fixed-size scissor.
    const float2 amount = smoothstep(0.7f,3.0f,stepPx);
    // On a road expanding away from the vanishing point, the sample at the
    // visible pixel understates how fast the *incoming* texel moves. FSR's
    // dilated vectors can therefore cross the edge just inside the nominal
    // boundary. Extend only in the direction of expansion, never at rest.
    const float2 inward = -flow * sign(uv-0.5f);
    const float2 stretch = smoothstep(0.008f,0.11f,inward);
    const float2 pad = min(size*0.068f,stepPx*stretch*0.50f);
    const float2 taper = clamp(stepPx,2.0f,clamp(size.y*0.047f,12.0f,112.0f));
    const float2 outside = 1.0f-smoothstep(0.0f,taper,margin-stepPx-pad);
    const float2 coverage = outside*amount*(1.0f-smoothstep(0.79f*limit,limit,margin));
    const float weight = max(coverage.x,coverage.y);
    if (weight < 1.0f/512.0f)
        return false;
    // Don't paint through a silhouette already tracked by the car resolver.
    const float2 field = LoadField(rp)*float(max(RenderSize.x, RenderSize.y));
    if (any(abs(field)>0.40f))
        return false;
    const float4 raw = Generated(pixel);
    const float3 now = CurrScene.Load(int3(pixel,0)).rgb;
    const float3 result = lerp(raw.rgb,now,weight);
    if (Peak(abs(result-raw.rgb)) > 0.5f/255.0f)
    {
        KnCount(15u,pixel);
        Output[pixel]=float4(result,raw.a);
    }
    return true;
}
