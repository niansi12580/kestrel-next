# Kestrel-Next 0.20 — graphics integration notices

## VODKA and Larp contributors

The optional Streamline bindings and parts of the DLSS-G and Reflex integration
adapt code from [VODKA v0.7.0](https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d)
by skuza-oss and the VODKA and Larp contributors (GPL-3.0-or-later). Upstream
sources: [streamline.rs](https://github.com/skuza-oss/vodka/blob/ad61e45734ef790fe2de3f16e425eb566e48fc2d/crates/larp-gpu/src/streamline.rs),
[dlssfg.rs](https://github.com/skuza-oss/vodka/blob/ad61e45734ef790fe2de3f16e425eb566e48fc2d/crates/larp-gpu/src/dlssfg.rs)
and [reflex.rs](https://github.com/skuza-oss/vodka/blob/ad61e45734ef790fe2de3f16e425eb566e48fc2d/crates/larp-gpu/src/reflex.rs).
The unused mip retention policy draws on the target/24 idea from VODKA.

Modified by Kestrel-Next contributors on 2026-12-13: separate preflight and
adapter selection, pinned production files, manual device/queue and DXGI
integration, ordered input copies and resource tagging on Kestrel's present
list, original NGX fallback, lifecycle and frame accounting, and a
pressure-sensitive NVIDIA-only cache policy. The source and build scripts for
this release are available [at v0.20.0](https://github.com/niansi12580/kestrel-next/tree/v0.20.0)
under [GPL-3.0-or-later](LICENSE). No game content is provided.

## NVIDIA® Streamline, NVIDIA DLSS, NVIDIA NGX and NVIDIA Reflex

This software contains source code provided by NVIDIA Corporation.

The optional Windows production components in `bin/streamline/` are taken
unmodified from [NVIDIA Streamline 2.14.16](https://github.com/NVIDIA-RTX/Streamline/releases/tag/v2.14.16).
They are provided for use with this application. They are separate from the
Kestrel-Next source and are not relicensed under the GPL. The applicable terms
and notices are included alongside those files:

- `license.txt` and `3rd-party-licenses.md` — Streamline and third-party notices.
- `nvngx_dlss.license.txt` — NVIDIA DLSS / NGX runtime.
- `reflex.license.txt` — NVIDIA Reflex.

The legacy `bin/dlss/` path remains separate. All other bundled components
retain their respective notices. NVIDIA and the NVIDIA names above are
trademarks or registered trademarks of NVIDIA Corporation. This independent
community integration does not imply endorsement.
