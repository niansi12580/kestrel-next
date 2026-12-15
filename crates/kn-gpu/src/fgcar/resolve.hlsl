// Runtime post-interpolation car anti-ghosting, car shadow stabilization, and
// screen-edge / bottom-edge fix for stock FSR 3.1 frame generation
// (crates/kn-gpu/src/fgcar).
//
// Runs on the generated frame right after stock amd_fidelityfx_framegeneration_dx12.dll
// writes it:
// 1. Car disocclusion (KN_FG_CAR_FIX): where one real frame's motion-vector
//    lookup lands on the player's car and the other sees road, takes the road
//    from the unoccluded real frame instead of smearing the car across the road.
// 2. Car shadow stabilization (KN_FG_CAR_SHADOW): next to the car, where road
//    samples disagree across the stationary shadow edge (or miss a narrow shadow
//    at low frame rates), leans toward the real frames at this screen spot
//    adjusted for FOV zoom.
// 3. Screen-edge & bottom-edge handover / fade (KN_FG_EDGE_FIX): where one
//    frame's lookup approaches or leaves the screen (such as the bottom road
//    band where stock FSR 3.1 drops depth and cuts to the current backbuffer
//    below a horizontal line), hands over smoothly to the other frame's valid
//    lookup, fading to the current backbuffer only where neither frame can
//    stand in.

Texture2D<float4> GenCopy : register(t0);
Texture2D<float4> PrevScene : register(t1);
Texture2D<float4> CurrScene : register(t2);
Texture2D<float4> CurrBackbuffer : register(t3);
Texture2D<float2> Field : register(t4);
Texture2D<float2> Motion : register(t5);
RWTexture2D<float4> Output : register(u0);
SamplerState LinearClamp : register(s0);

cbuffer ResolveSettings : register(b0)
{
    uint2 DisplaySize;
    uint2 RectBase;
    uint2 RectSize;
    uint2 RenderSize;
    uint2 VectorsSize;
    float2 MotionScale;
    uint CarFix;
    uint ShadowFix;
    uint EdgeFix;
    uint HasHudless;
    uint HudInPicture;
    float Zoom;
    uint HoldRim;
    uint Pad;
}

static const int ZoomBits = 16;
static const float BilinearWeightThreshold = 0.05f;
static const float InsideFeatherPx = 32.0f;
static const float ShadowAgree = 0.08f;
static const float ShadowApart = 0.3f;
static const float3 Luma = float3(0.2126f, 0.7152f, 0.0722f);

bool IsUvInside(float2 uv)
{
    return all(uv >= 0.0f) && all(uv <= 1.0f);
}

float FieldLevel(float fField)
{
    return fField * float(max(RenderSize.x, RenderSize.y));
}

float2 LoadField(int2 iPxPos)
{
    return (iPxPos.y == 0 && iPxPos.x < ZoomBits) ? float2(0.0f, 0.0f) : Field.Load(int3(iPxPos, 0));
}

// How much of the car a field value is: 1 the body, 0 to 1 the underside strip.
float Carness(float fField)
{
    const float fLevel = FieldLevel(fField);
    float result = 0.0f;
    if (fLevel > 0.47f)
    {
        result = 1.0f;
    }
    else if (fLevel > 0.435f)
    {
        result = saturate((fLevel - 0.44f) / 0.02f);
    }
    else if (fLevel > 0.4f)
    {
        result = saturate((fLevel - 0.41f) / 0.02f);
    }
    return result;
}

// The shadow zone's weight at a render pixel: 0 outside it.
float ShadowZoneAt(int2 iPxPos)
{
    const float fLevel = FieldLevel(LoadField(iPxPos).x);
    float result = 0.0f;
    if (fLevel > 0.435f && fLevel < 0.47f)
    {
        result = 1.0f;
    }
    else if (fLevel > 0.25f && fLevel < 0.39f)
    {
        result = saturate((fLevel - 0.26f) / 0.12f);
    }
    return result;
}

// How much of the car the bilinear footprint at fUv touches (max of its taps):
// iChannel 0 in the current frame, 1 in the previous frame.
float CarAt(float2 fUv, uint iChannel)
{
    const float2 fPx = fUv * float2(RenderSize) - 0.5f;
    const int2 iBase = int2(floor(fPx));
    const float2 fFrac = fPx - float2(iBase);
    const float w[4] = {
        (1.0f - fFrac.x) * (1.0f - fFrac.y),
        fFrac.x * (1.0f - fFrac.y),
        (1.0f - fFrac.x) * fFrac.y,
        fFrac.x * fFrac.y
    };
    const int2 offs[4] = { int2(0, 0), int2(1, 0), int2(0, 1), int2(1, 1) };
    float fCar = 0.0f;
    [unroll]
    for (int i = 0; i < 4; ++i)
    {
        const int2 iTap = iBase + offs[i];
        if (w[i] > BilinearWeightThreshold && all(iTap >= 0) && all(iTap < int2(RenderSize)))
        {
            const float2 fField = LoadField(iTap);
            fCar = max(fCar, Carness(iChannel == 0u ? fField.x : fField.y));
        }
    }
    return fCar;
}

// Half of the full-frame motion vector (current -> previous) in [0, 1] UV space.
float2 LoadHalfMvUv(float2 uv)
{
    const int2 v = clamp(int2(uv * float2(VectorsSize)), int2(0, 0), int2(VectorsSize) - 1);
    return 0.5f * (Motion.Load(int3(v, 0)) * MotionScale / float2(VectorsSize));
}

float Inside(float2 fUv)
{
    const float2 fMarginPx = min(fUv, 1.0f - fUv) * float2(RectSize);
    return saturate(min(fMarginPx.x, fMarginPx.y) / InsideFeatherPx);
}

float ComputeGenerationEdgeFade(float2 fRectMarginPx, float2 fOffsetPx)
{
    const float2 fMotionPx = abs(fOffsetPx);
    const float2 fWarpMarginPx = fRectMarginPx - fMotionPx;
    const float2 fFeatherPx = clamp(2.0f * fMotionPx, float2(1e-3f, 1e-3f), float2(128.0f, 128.0f));
    const float2 fFade = 1.0f - smoothstep(float2(0.0f, 0.0f), fFeatherPx, fWarpMarginPx);
    return max(fFade.x, fFade.y);
}

float Disagreement(float3 a, float3 b)
{
    const float la = max(dot(a, Luma), 0.0f);
    const float lb = max(dot(b, Luma), 0.0f);
    const float fShare = abs(la - lb) / max(max(la, lb), 1e-4f);
    return saturate((fShare - ShadowAgree) / (ShadowApart - ShadowAgree));
}

void ShadowOffsets(uint2 iPxPos, out float2 fToPrevious, out float2 fToCurrent)
{
    const float fHalf = sqrt(max(Zoom, 0.5f));
    const float2 fMiddle = float2(RectBase) + 0.5f * float2(RectSize);
    const float2 fFromMiddle = float2(iPxPos) + 0.5f - fMiddle;
    fToPrevious = fFromMiddle * (1.0f / fHalf - 1.0f) / float2(DisplaySize);
    fToCurrent  = fFromMiddle * (fHalf - 1.0f) / float2(DisplaySize);
}

void ShadowSide(
    float3 fHerePrev,
    float3 fHereCurr,
    float3 fPrev,
    float3 fCurr,
    float fZone,
    inout float3 fInterpolatedColor)
{
    const float3 fHere = 0.5f * (fHerePrev + fHereCurr);
    const float fMissed = dot(fHere, Luma) < dot(fInterpolatedColor, Luma)
        ? (1.0f - Disagreement(fHerePrev, fHereCurr)) * Disagreement(fInterpolatedColor, fHere)
        : 0.0f;
    fInterpolatedColor = lerp(fInterpolatedColor, fHere, max(Disagreement(fPrev, fCurr), fMissed) * fZone);
}

void ShadowOneSide(float3 fHere, float3 fSample, float fZone, inout float3 fInterpolatedColor)
{
    fInterpolatedColor = lerp(fInterpolatedColor, fHere, Disagreement(fSample, fHere) * fZone);
}

[numthreads(8, 8, 1)]
void main(uint2 iPxPos : SV_DispatchThreadID)
{
    if (any(iPxPos >= DisplaySize))
        return;
    if (any(int2(iPxPos) < int2(RectBase)) || any(int2(iPxPos) >= int2(RectBase + RectSize)))
        return;

    const float2 fUv = (float2(iPxPos - RectBase) + 0.5f) / float2(RectSize);
    const float2 fUvScreen = (float2(iPxPos) + 0.5f) / float2(DisplaySize);
    const float2 fLetterBoxScale = float2(RectSize) / float2(DisplaySize);
    const int2 iRenderPx = clamp(int2(fUv * float2(RenderSize)), int2(0, 0), int2(RenderSize) - 1);

    float2 halfMv = LoadHalfMvUv(fUv);
    float onCarAtHalf = 0.0f;
    float fPreviousCar = 0.0f;
    float fCurrentCar = 0.0f;
    float fOnlyPrevious = 0.0f;
    float fOnlyCurrent = 0.0f;
    float fShadowZone = 0.0f;
    float rim = 0.0f;

    if (CarFix != 0u)
    {
        const float2 fieldHere = LoadField(iRenderPx);
        const float carNowHere = Carness(fieldHere.x);
        const float carPrevHere = Carness(fieldHere.y);
        // The low-resolution stencil and the full-resolution silhouette can
        // disagree by a row. Both fields must mark this location, and the
        // local vector must actually move: leave static interiors alone.
        if (HoldRim != 0u && carNowHere > 0.0f && carPrevHere > 0.0f)
        {
            const float2 deltaPx = abs(halfMv * float2(RectSize));
            rim = smoothstep(1.0f, 4.0f, max(deltaPx.x, deltaPx.y));
        }
        onCarAtHalf = min(
            IsUvInside(fUv + halfMv) ? CarAt(fUv + halfMv, 1u) : 0.0f,
            IsUvInside(fUv - halfMv) ? CarAt(fUv - halfMv, 0u) : 0.0f);

        // Trailing edge of a steering/bumping car: test nearby current-frame car
        // vectors to preserve the forward-splatted car silhouette at t = 0.5.
        if (onCarAtHalf < 0.5f && carPrevHere > 0.0f && carNowHere == 0.0f)
        {
            const int stepPx = int(max(1u, RenderSize.y / 180u));
            [unroll]
            for (int dy = -1; dy <= 1; ++dy)
            {
                [unroll]
                for (int dx = -1; dx <= 1; ++dx)
                {
                    if (dx == 0 && dy == 0)
                        continue;
                    const int2 q = clamp(iRenderPx + int2(dx, dy) * stepPx, int2(0, 0), int2(RenderSize) - 1);
                    if (Carness(LoadField(q).x) > 0.5f)
                    {
                        const float2 carMv = LoadHalfMvUv((float2(q) + 0.5f) / float2(RenderSize));
                        const float hit = min(
                            IsUvInside(fUv + carMv) ? CarAt(fUv + carMv, 1u) : 0.0f,
                            IsUvInside(fUv - carMv) ? CarAt(fUv - carMv, 0u) : 0.0f);
                        onCarAtHalf = max(onCarAtHalf, hit);
                    }
                }
            }
        }

        // Next to or in the underside rim of the car, recover the road's motion
        // vector straight below where the car is absent.
        if (onCarAtHalf < 0.99f && carNowHere > 0.0f)
        {
            const int iStep = int(max(1u, RenderSize.y / 270u));
            for (int k = 1; k <= 64; ++k)
            {
                const int y = iRenderPx.y + k * iStep;
                if (y >= int(RenderSize.y))
                    break;
                if (Carness(LoadField(int2(iRenderPx.x, y)).x) == 0.0f)
                {
                    halfMv = LoadHalfMvUv((float2(iRenderPx.x, y) + 0.5f) / float2(RenderSize));
                    break;
                }
            }
        }

        const bool bPosOut = !IsUvInside(fUv + halfMv);
        const bool bNegOut = !IsUvInside(fUv - halfMv);
        fPreviousCar = bPosOut ? 0.0f : CarAt(fUv + halfMv, 1u);
        fCurrentCar  = bNegOut ? 0.0f : CarAt(fUv - halfMv, 0u);
        const float notCar = saturate(1.0f - onCarAtHalf);
        fOnlyPrevious = fPreviousCar * (1.0f - fCurrentCar) * notCar;
        fOnlyCurrent  = fCurrentCar  * (1.0f - fPreviousCar) * notCar;
        if (ShadowFix != 0u)
        {
            fShadowZone = ShadowZoneAt(iRenderPx) * notCar;
        }
    }

    const bool bPosOutside = !IsUvInside(fUv + halfMv);
    const bool bNegOutside = !IsUvInside(fUv - halfMv);
    float fPrevInside = 1.0f;
    float fCurrInside = 1.0f;
    float fEdgeToPrev = 0.0f;
    float fEdgeToCurr = 0.0f;
    float fEdgeFade = 0.0f;

    if (EdgeFix != 0u)
    {
        if (HudInPicture == 0u)
        {
            fPrevInside = Inside(fUv + halfMv);
            fCurrInside = Inside(fUv - halfMv);
            const float prevValid = (1.0f - fPreviousCar) * fPrevInside * (bPosOutside ? 0.0f : 1.0f);
            const float currValid = (1.0f - fCurrentCar)  * fCurrInside * (bNegOutside ? 0.0f : 1.0f);
            const float notCar = saturate(1.0f - onCarAtHalf);
            fEdgeToPrev = (1.0f - fCurrInside) * prevValid * notCar;
            fEdgeToCurr = (1.0f - fPrevInside) * currValid * notCar;
            const float fUsable = max(prevValid, currValid);
            fEdgeFade = (1.0f - min(fPrevInside, fCurrInside)) * (1.0f - saturate(fUsable));
        }
        else
        {
            const float2 fPxCenter = float2(iPxPos) + 0.5f;
            const float2 fRectMin = float2(RectBase);
            const float2 fRectMax = fRectMin + float2(RectSize);
            const float2 fRectMarginPx = min(fPxCenter - fRectMin, fRectMax - fPxCenter);
            fEdgeFade = ComputeGenerationEdgeFade(fRectMarginPx, halfMv * float2(RectSize));
        }
    }

    // Leave interior non-car pixels bit-identical to stock FSR 3.1's output.
    if (rim <= 0.0f && fOnlyPrevious <= 0.0f && fOnlyCurrent <= 0.0f && fShadowZone <= 0.0f
        && fEdgeToPrev <= 0.0f && fEdgeToCurr <= 0.0f && fEdgeFade <= 0.0f)
    {
        return;
    }

#ifdef KN_RESOLVE_IN_PLACE
    // Exactly this thread's pixel; every neighbour read uses a different,
    // immutable input texture. Ordering against the SDK is a UAV barrier.
    const float4 base4 = Output[iPxPos];
#else
    const float4 base4 = GenCopy.Load(int3(iPxPos, 0));
#endif
    const float3 baseColor = base4.rgb;
    float3 color = baseColor;

    const float2 prevScreenUv = fUvScreen + halfMv * fLetterBoxScale;
    const float2 currScreenUv = fUvScreen - halfMv * fLetterBoxScale;
    const float3 fPrevColor = PrevScene.SampleLevel(LinearClamp, prevScreenUv, 0.0f).rgb;
    const float3 fCurrColor = CurrScene.SampleLevel(LinearClamp, currScreenUv, 0.0f).rgb;

    const float toCurr = bNegOutside ? 0.0f : saturate(max(fOnlyPrevious, fEdgeToCurr));
    const float toPrev = bPosOutside ? 0.0f : saturate(max(fOnlyCurrent, fEdgeToPrev));
    if (toCurr > 0.0f)
        color = lerp(color, fCurrColor, toCurr);
    if (toPrev > 0.0f)
        color = lerp(color, fPrevColor, toPrev);

    if (fShadowZone > 0.0f && fEdgeFade < 1.0f)
    {
        const float fPrev = bPosOutside ? 0.0f : saturate((1.0f - fPreviousCar) * fPrevInside);
        const float fCurr = bNegOutside ? 0.0f : saturate((1.0f - fCurrentCar)  * fCurrInside);
        const float3 fAsIs = color;
        float2 fToPrevious;
        float2 fToCurrent;
        ShadowOffsets(iPxPos, fToPrevious, fToCurrent);
        const float2 herePrevUv = fUvScreen + fToPrevious;
        const float2 hereCurrUv = fUvScreen + fToCurrent;
        const bool herePrevIn = IsUvInside(herePrevUv);
        const bool hereCurrIn = IsUvInside(hereCurrUv);
        const float3 fHerePrev = PrevScene.SampleLevel(LinearClamp, herePrevUv, 0.0f).rgb;
        const float3 fHereCurr = CurrScene.SampleLevel(LinearClamp, hereCurrUv, 0.0f).rgb;
        float3 fBoth = fAsIs;
        float3 fPrevOnly = fAsIs;
        float3 fCurrOnly = fAsIs;
        if (fPrev * fCurr > 0.0f && herePrevIn && hereCurrIn)
        {
            ShadowSide(fHerePrev, fHereCurr, fPrevColor, fCurrColor, fShadowZone, fBoth);
        }
        if (fPrev * (1.0f - fCurr) > 0.0f && herePrevIn)
        {
            ShadowOneSide(fHerePrev, fPrevColor, fShadowZone, fPrevOnly);
        }
        if (fCurr * (1.0f - fPrev) > 0.0f && hereCurrIn)
        {
            ShadowOneSide(fHereCurr, fCurrColor, fShadowZone, fCurrOnly);
        }
        const float3 fShadowed = fBoth * (fPrev * fCurr)
            + fPrevOnly * (fPrev * (1.0f - fCurr))
            + fCurrOnly * (fCurr * (1.0f - fPrev))
            + fAsIs * ((1.0f - fPrev) * (1.0f - fCurr));
        color = lerp(fShadowed, fAsIs, fEdgeFade);
    }

    // Chase-camera occlusion: a bumper row can be assigned the road's
    // vector. Trust it at its actual display pixel only when BOTH real
    // scenes agree, an opposing warp crosses a colour edge, and at least
    // one warp confirms that colour. Do not freeze moving road detail.
    if (rim > 0.0f && !bPosOutside && !bNegOutside)
    {
        const float3 a = PrevScene.Load(int3(iPxPos, 0)).rgb;
        const float3 b = CurrScene.Load(int3(iPxPos, 0)).rgb;
        const float3 diff = abs(a - b);
        const float same = 1.0f - smoothstep(0.008f, 0.035f, max(diff.x, max(diff.y, diff.z)));
        const float3 stable = 0.5f * (a + b);
        const float3 p = abs(fPrevColor - stable);
        const float3 c = abs(fCurrColor - stable);
        const float oldError = max(p.x, max(p.y, p.z));
        const float newError = max(c.x, max(c.y, c.z));
        const float best = min(oldError, newError);
        const float crossing = smoothstep(0.04f, 0.14f, max(oldError, newError) - best);
        const float confirmed = 1.0f - smoothstep(0.04f, 0.12f, best);
        color = lerp(color, stable, rim * same * crossing * confirmed);
    }

    // Protect composited HUD pixels where Backbuffer differs from HUDLess.
    if (HasHudless != 0u)
    {
        const float3 keptRgb = CurrBackbuffer.Load(int3(iPxPos, 0)).rgb;
        const float3 sceneRgb = CurrScene.Load(int3(iPxPos, 0)).rgb;
        const float3 diff = abs(keptRgb - sceneRgb);
        const float peak = max(1.0f, max(abs(sceneRgb.r), max(abs(sceneRgb.g), abs(sceneRgb.b))));
        const float hudWeight = saturate((max(diff.r, max(diff.g, diff.b)) / peak - 0.004f) * 32.0f);
        color = lerp(color, baseColor, hudWeight);
    }

    if (fEdgeFade > 0.0f)
    {
        const float3 currentRgb = CurrBackbuffer.Load(int3(iPxPos, 0)).rgb;
        color = lerp(color, currentRgb, saturate(fEdgeFade));
    }

    Output[iPxPos] = float4(color, base4.a);
}
