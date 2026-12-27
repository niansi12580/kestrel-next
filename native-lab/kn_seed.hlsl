// Motion is current -> previous. With ~30 real frames/s lateral drift can
// exceed the 4 px static threshold even though this is our chase vehicle.
float KnHeld()
{
    return max(HeldPx, min(52.0f, 0.0375f * float(RenderSize.y)));
}

bool Held(int2 p, float2 mv)
{
    if (BeforeValid == 0 || length(mv) > KnHeld() + ZoomPx(p)) return false;
    const int2 q = p + int2(round(mv));
    return (all(q >= 0) && all(q < int2(RenderSize)) && MarkBefore.Load(int3(q,0)) == 1u)
        || MarkBefore.Load(int3(p,0)) == 1u;
}

// Recover after a cut, or a turn that made the old seed disappear. Require
// a contiguous patch of vehicle stencil, similar depth, and a separate,
// faster road velocity. No colour-only guesses on ordinary dark scenes.
bool KnRecover(int2 p, float2 mv)
{
    const float h = float(RenderSize.y);
    if (FromAnchor(p) > 0.105f*h || length(mv) > KnHeld()) return false;
    const int dx = max(2, int(round(0.026f*h)));
    const int2 left = p-int2(dx,0);
    const int2 right = p+int2(dx,0);
    const int2 road = p+int2(0, max(4,int(round(0.18f*h))));
    if (left.x < 0 || right.x >= int(RenderSize.x) || road.y >= int(RenderSize.y)) return false;
    if (!Body(left) || !Body(right) || Body(road)) return false;
    const float nearZ = Nearness(p);
    if (!Joined(nearZ,Nearness(left)) || !Joined(nearZ,Nearness(right))) return false;
    const float2 drift = MotionVectorPx(road);
    const float tolerance = max(2.0f,h*0.004f);
    return all(isfinite(drift)) && length(drift) > max(2.0f,1.4f * length(mv))
        && length(drift-mv) > 0.7f * length(drift)
        && length(MotionVectorPx(left)-mv) < tolerance && length(MotionVectorPx(right)-mv) < tolerance;
}

bool Candidate(uint2 p)
{
    if (FromAnchor(p) > AnchorReach * float(RenderSize.y) || !Body(int2(p))) return false;
    const float2 mv = MotionVectorPx(p);
    if (!all(isfinite(mv))) return false;
    if (length(mv) <= StillPx + ZoomPx(p) || Held(p,mv)) return true;
    return KnRecover(p,mv);
}
