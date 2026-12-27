"""Native-only additions to Kestrel's vehicle pass. Stable shaders are read-only."""
from pathlib import Path

HERE = Path(__file__).resolve().parent


def overlay(source, path):
    text = source.read_text(encoding="utf8")

    def change(old, new):
        nonlocal text
        if text.count(old) != 1:
            raise RuntimeError(f"Chase source drift: {source.name} {old[:40]}")
        text = text.replace(old, new)

    def between(a, b, replacement):
        begin = text.index(a)
        end = text.index(b, begin)
        change(text[begin:end], replacement)

    if source.name == "mask.hlsl":
        change("    uint ChaseLayer;", "    uint ChaseLayer;\n    uint KnProbe;")
        # Reproject the previous mark, rather than looking at the same pixel after a turn.
        between("bool Held(int2 p)", "// Distance from Anchor",
                (HERE / "kn_seed.hlsl").read_text("utf8") + "\n")
        change("dot(residual, residual) <= HeldPx * HeldPx",
               "dot(residual, residual) <= KnHeld() * KnHeld()")
        change("        Box[uint2(3, 0)] = 0u;", """        Box[uint2(3, 0)] = 0u;
        if (KnProbe != 0)
            [unroll] for (uint j=4; j<16; ++j) Box[uint2(j, 0)]=0;""")
        change("    Mark[p] = seed ? 1u : 0u;", """    Mark[p] = seed ? 1u : 0u;
    if (KnProbe != 0 && all((p & 7u) == 4u) && FromAnchor(p) <= AnchorReach * float(RenderSize.y))
    {
        uint ignored;
        if (StencilAt(p) != 0) InterlockedAdd(Box[uint2(4,0)], 1u, ignored);
        if (Body(p)) InterlockedAdd(Box[uint2(5,0)], 1u, ignored);
        if (seed) InterlockedAdd(Box[uint2(6,0)], 1u, ignored);
    }""")
        change("        ChaseInfo(p.x, box, info);", """        ChaseInfo(p.x, box, info);
        if (KnProbe != 0 && (p.x==2u || p.x==3u))
            Box[uint2(p.x+6u,0)] = all(isfinite(info)) && all(abs(info)<65000.0f)
                ? 1u + uint(min(1.0e6f, round(10.0f * length(info)))) : 0u;""")
        change("    Field[p] = field;", """    if (KnProbe != 0 && Mark[p]==1u && all((p & 7u)==4u)) {
        uint ignored;
        InterlockedAdd(Box[uint2(7,0)], 1u, ignored);
    }
    Field[p] = field;""")
    elif source.name == "resolve.hlsl":
        # EdgeFix=2 is an independent, native-only policy. The legacy path
        # lives after early returns so just enabling its old flag is insufficient.
        change("    if (EdgeFix != 0u)", "    if (EdgeFix == 1u)")
        change("    uint ChaseLayer;", "    uint ChaseLayer;\n    uint KnProbe;")
        change("RWTexture2D<float4> Output : register(u0);", """RWTexture2D<float4> Output : register(u0);
RWTexture2D<uint> KnCounters : register(u1);
void KnCount(uint n, uint2 px) {
    if (KnProbe != 0 && all((px & 7u)==4u)) {
        uint unused;
        InterlockedAdd(KnCounters[uint2(n,0)],1u,unused);
    }
}""")
        # Move the function below the constant declarations, before first use.
        a=text.index("void KnCount(")
        b=text.index("\n}",a)+2
        func=text[a:b]
        change(func,"")
        change("bool IsUvInside(float2 uv)",func+"\n\nbool IsUvInside(float2 uv)")
        change("// The chassis and the shadow move together",
               (HERE/"kn_edge.hlsl").read_text("utf8")+"\n// The chassis and the shadow move together")
        change("    float speed = 0.0f;", """    [branch]
    if (EdgeFix == 2u && KnGuardEdge(iPxPos, fUv, iRenderPx)) return;
    float speed = 0.0f;""")
        change("any(abs(car) > 24.0f)", "any(abs(car) > max(24.0f, min(52.0f, 0.0375f * float(RenderSize.y))))")
        change("if (speed <= 0.0f || any(local < float2(-0.8f, 0.53f)) || any(local > float2(1.8f, 2.05f)))",
               """if (slip < max(0.5f, 0.00045f * h) || any(local < float2(-0.8f, 0.14f)) || any(local > float2(1.8f, 2.05f)))
        return;
    if ((local.y < 0.53f || speed <= 0.0f) && (local.x < -0.10f || local.x > 1.10f))""")
        change("    const float band = smoothstep(0.53f, 0.69f, local.y);",
               (HERE / "kn_rear.hlsl").read_text("utf8") + """
    if (local.y < 0.53f || speed <= 0.0f) return;
    const float band = smoothstep(0.53f, 0.69f, local.y);""")
    else:
        raise ValueError(source)
    path.write_text(text,encoding="utf8")
    return path
