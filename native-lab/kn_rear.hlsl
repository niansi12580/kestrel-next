    // The original path only reached the bottom 47% of the box and faded
    // away on a bend or while coasting. Use the two real endpoints in the
    // moving car's coordinates; never copy a whole frame or the HUD.
    const float lowMark = min(oldMark,newMark);
    const float highMark = max(oldMark,newMark);
    const bool metal = lowMark > 0.47f && highMark > 0.485f;
    const bool trim = lowMark > 0.40f && highMark > 0.47f && local.y > 0.64f;
    const bool lower = ShadowFix != 0 && local.x > -0.065f && local.x < 1.065f
        && local.y >= 0.78f && local.y < 1.43f;
    // An expanding road has a second, much smaller unsupported area right
    // behind the car. The screen-edge guard must not reach this far in.
    // Only lift a *dark* residual on otherwise stable, low-detail pavement
    // if a backward road projection meets the actual earlier body. Do not
    // infer coverage from the car's bounding rectangle alone.
    [branch]
    if (ShadowFix != 0 && !metal && !trim && highMark < 0.47f
        && local.y > 0.70f && local.y < 1.64f && local.x > -0.22f && local.x < 1.22f
        && slip > 0.02f*h && error < 0.040f)
    {
        const float3 base = Generated(p).rgb;
        const float loss = dot(min(a,b)-base,Luma);
        const float2 drift = LoadHalfMvUv(uv);
        const float2 past = uv + drift*1.56f;
        const float2 seen = uv - drift;
        if (loss > 0.009f && loss < 0.13f && drift.y < -0.008f && IsUvInside(past)
            && IsUvInside(seen) && AtField(past).y > 0.485f && abs(AtField(seen).x) < 0.40f)
        {
            const float2 vis = uvScreen-drift*scale;
            const float2 side = float2(max(2.0f,0.04f*extent.x)/float(RenderSize.x),0.0f)*scale;
            const float2 along = float2(0.0f,-0.21f*drift.y)*scale;
            const float3 surface = CurrScene.SampleLevel(LinearClamp,vis,0).rgb;
            const float light = dot(surface,Luma);
            // Don't erase a tyre mark, crack or moving strip of paint that
            // really exists at the visible end of the road vector.
            const float detail = max(abs(LocalLight(CurrScene,vis,side,light)-light),
                                     abs(LocalLight(CurrScene,vis,along,light)-light));
            // A generic shadow fallback below can overwrite a correctly
            // moving stripe too. In this case keep the SDK value explicitly.
            if (detail > 0.020f && Peak(abs(surface-base)) < 0.012f)
            {
                KnCount(11u,p);
                KnCount(14u,p);
                speed = 1.0f;
                return;
            }
            const float contrast = abs(dot(tracked,Luma)-light);
            float weight = (1.0f-smoothstep(0.010f,0.040f,error))
                         * (1.0f-smoothstep(0.008f,0.026f,detail))
                         * (1.0f-smoothstep(0.070f,0.15f,contrast))
                         * smoothstep(0.009f,0.032f,loss) * (1.0f-smoothstep(0.070f,0.13f,loss));
            if (weight > 0.05f)
            {
                KnCount(11u,p);
                if (weight*loss > 0.008f) KnCount(13u,p);
                speed = 1.0f;
                layer = float4(min(1.0f,base + min(loss,0.065f)),weight);
                return;
            }
        }
    }
    bool under = lower && lowMark > 0.4f;
    // The adaptive fringe gets short at low speeds. Only reach outside it
    // if both motion-aligned columns have an actual car immediately above.
    if (!under && lower && local.y < 1.24f && ShadowZoneAt(rp) > 0.55f)
    {
        const float2 back = float2(0.0f, 0.24f * extent.y / h);
        under = AtField(ap-back).y > 0.485f && AtField(ac-back).x > 0.485f;
    }
    if (metal || trim || under)
    {
        const float3 base = Generated(p).rgb;
        const float3 bounded = clamp(base, min(a,b), max(a,b));
        const float outlier = Peak(abs(base - bounded));
        const float agree = 1.0f - smoothstep(0.10f,0.23f,error);
        const float3 joined = lerp(bounded,tracked,1.0f-smoothstep(0.027f,0.13f,error));
        if (metal || trim)
        {
            KnCount(10u,p);
            const float plausible = metal ? 1.0f : agree;
            const float mixAmount = plausible * smoothstep(0.006f,0.040f,outlier);
            if (mixAmount > 0.0f)
            {
                // If one real frame contains a specular highlight, preserve
                // its range. A stripe absent from BOTH cannot be such a light.
                speed = 1.0f;
                layer = float4(joined,mixAmount);
                if (outlier*mixAmount > 0.008f) KnCount(12u,p);
                return;
            }
            if (metal && error < 0.075f && outlier < 0.006f) {
                speed = 1.0f;
                return;
            }
        }
        if (under && !metal && !trim)
        {
            KnCount(11u,p);
            // A narrow road marking may straddle one of the two warped samples.
            // Protect an intact line *before* falling back to legacy shadowing,
            // even when disagreement makes the new shadow weight zero.
            if (Peak(abs(PrevScene.Load(int3(p,0)).rgb-base)) < 0.018f
                && Peak(abs(CurrScene.Load(int3(p,0)).rgb-base)) < 0.018f)
            {
                speed = 1.0f;
                if (error > 0.10f || outlier > 0.025f) KnCount(14u,p);
                return;
            }
            const float shade = 1.0f - smoothstep(0.28f,0.52f,max(dot(a,Luma),dot(b,Luma)));
            const float amount = shade * agree * smoothstep(0.009f,0.052f,outlier);
            // A bright stripe can legitimately pass through the shadow
            // between the two frames. Confirm it in the street coordinates
            // before rejecting it. A bright flat road is NOT a stripe.
            if (amount > 0.0f)
            {
                const float2 roadStep = 0.5f * street / float2(RenderSize);
                const float2 d = roadStep * scale;
                const float2 side = float2(max(2.0f,0.055f*extent.x)/float(RenderSize.x),0.0f)*scale;
                bool lane = false;
                if (IsUvInside(uv + roadStep) && AtField(uv + roadStep).y < 0.40f)
                {
                    const float3 r = PrevScene.SampleLevel(LinearClamp,uvScreen+d,0).rgb;
                    const float l = dot(r,Luma);
                    lane = Peak(abs(base-r)) < 0.05f && l > LocalLight(PrevScene,uvScreen+d,side,l) + 0.095f;
                }
                if (!lane && IsUvInside(uv - roadStep) && AtField(uv - roadStep).x < 0.40f)
                {
                    const float3 r = CurrScene.SampleLevel(LinearClamp,uvScreen-d,0).rgb;
                    const float l = dot(r,Luma);
                    lane = Peak(abs(base-r)) < 0.05f && l > LocalLight(CurrScene,uvScreen-d,side,l) + 0.095f;
                }
                speed = 1.0f;
                if (lane) {KnCount(14u,p);return;}
                layer = float4(joined,amount);
                if (outlier*amount > 0.008f) KnCount(13u,p);
                return;
            }
            if (error < 0.05f && outlier < 0.009f) {
                speed = 1.0f;
                return;
            }
        }
    }
