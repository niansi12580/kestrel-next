# Kestrel-Next 0.40.0 — third-party notices

## Windows Native

The v0.40.0 portable runtime uses [Darner v2026.12.26.01](https://git.gtahub.st/TrustNo1/Darner/releases/tag/v2026.12.26.01),
commit `152ae6a23800b91e039241df7e32b7eddcfc1a79`, including the Windows Native
work from Hustler by CoinTosser, larp by CNF and LarpCity, under GPL-3.0-or-later.
The Windows ZIP preserves Darner's LICENSE, NOTICE.md, CREDITS.md and
THIRD-PARTY-NOTICES.md in `licenses/darner/`. See also the bundled
`licenses/opus-1.5.2/COPYING` and `licenses/libdeflate-1.27/COPYING`. The
TrueKeys components by FiveNine are GPL-3.0-only; see `licenses/truekeys/`
for their license and the separate credits for the input symbols. The three
MIT-licensed Menyoo DX12 dependencies by joeplenty retain their LICENSE-MIT
files under `licenses/darner-coop/`, `licenses/darner-mp/` and
`licenses/darner-mp-relay/`. Native does not enable online play.

Corresponding source: [Kestrel v0.40.0](https://github.com/niansi12580/kestrel-next/tree/v0.40.0),
including the [overlay and build instructions](https://github.com/niansi12580/kestrel-next/blob/v0.40.0/native-lab/BUILD.md),
and the [exact underlying Darner source archive](https://git.gtahub.st/TrustNo1/Darner/archive/v2026.12.26.01.zip)
(SHA-256 `dfd050240dc9271c846865db71269375d1160a9e9580cdf9624ddee84dce55ee`).
Kestrel changes include the Windows setup and adapter checks, offline profiles,
menus and translations, HUD and vehicle compositing, road shading, latency
options, desktop story tools and OpenXR integration. No locally generated
title program or game renderer pack is part of this distribution.

OpenXR uses the Khronos loader and openxr-rs. Microsoft Direct3D 12 Agility SDK,
AMD FidelityFX, NVIDIA runtime files and the optional story SDK remain subject
to their respective licenses. No GPU driver is bundled. The optional Anti-Lag 2
binding calls the installed driver, following the
[GPUOpen Anti-Lag 2 SDK D3D12 interface](https://github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK/tree/390aa4a8c8655d0ae6e90079db2c85e103a96da3).

```text
Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:
The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.
THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
```

## Offline F10 story tools

Kestrel-Next · F10 Training (Xbox 1.0.2.1, offline)
Reference for the guest's physique layout and workout rewards:
Kerosene v0.14.5-alpha, Daniel210191 (#134), codeApe-7 (#160), Syarx (#100)
https://github.com/ACDevkit/Kerosene/blob/b7c889337af42b31fd467815cd65faa8f42b17cd/research/training/NOTES.md
Adapted for Kestrel in Rust: checked current-lead model, bounded discovery,
single-transaction changes, monotonic training floor and verified backups.
Focus capacity attribute: also documented by the VIper Max Fitness Stats
contributors (https://github.com/viper-mods/mod-max-fitness-stats, 50ca78d).
No community mod binaries are included.

MIT License

Copyright (c) 2026 ACDevkit and the Kerosene contributors (https://github.com/ACDevkit/Kerosene, https://kerosene.gg)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.


The optional F10 story integration targets the public
[ViceHook 0.15.0 SDK](https://github.com/0x000NULL/vicehook/tree/b1ac3a08b071a6f25ce2f0845652244e07f32f73),
MIT, copyright (c) 2026 Ethan Aldrich. Its SDK declarations, sample menu,
inventory and vehicle lists informed the Rust ABI bindings, identifier
tables and story actions. The accompanying licence and third-party
notices are in [licenses/vicehook](licenses/vicehook/). The Windows release
includes a second copy of LICENSE and NOTICE.md beside the DLL in
story-tools/. The standard desktop launcher can load the original
unmodified ViceHook.dll for supported offline story builds from the
[official release](https://github.com/0x000NULL/vicehook/releases/tag/v0.15.0);
no replacement console, plugin manager or game files are included.

The native names, IDs and argument types in crates/kn-hle/src/story/native.rs
are adapted from the GTA VI NativeDB, ScriptHook VI (modpapi/scripthook-vi,
commit 505c54a, nativedb/db/1794606036/native_table_full.json), via
[ViceHook sdk/inc/natives.h](https://github.com/0x000NULL/vicehook/blob/b1ac3a08b071a6f25ce2f0845652244e07f32f73/sdk/inc/natives.h).
[Creative Commons Attribution 4.0](https://creativecommons.org/licenses/by/4.0/).
Changes: selected a limited set of story calls, translated names and types
to Rust, and implemented typed argument and result marshalling. These
licences do not convey rights to the game, its assets or trademarks.

## Contextual mouse wheel

The input descriptions in [Ravana](https://github.com/iamsandakelum/ravana/blob/4077fd01aa99e94dc8f322eb97b4cae47d8ff9e5/crates/ravana-input/src/game/stick.rs)
and its [versioned layout](https://github.com/iamsandakelum/ravana/blob/4077fd01aa99e94dc8f322eb97b4cae47d8ff9e5/crates/ravana-title/src/sites.rs),
along with the [VODKA mouse action list](https://github.com/skuza-oss/vodka/blob/93250bda7cb24c42db170708170802056d179bc5/apps/larp/src/native_mouse_axes.tsv)
and the work of nicolasferreiraxn in [LarpCity #2092](https://github.com/larpcity/larp/pull/2092),
informed the choice of actions for reading and fishing. Kestrel-Next
implements the wheel timing, reel speed, fallback controls and contextual
keyboard prompts in its own input and UI modules.

## Driving tests (2026-12-15)

- The hardware-gated value-placement pass in `kn-shader` adapts
  [LarpCity #6596](https://github.com/larpcity/larp/pull/6596)
  (`38e9c32ae87c14cd51aaf171ab74b21b5cd1aa8a`, GPL-3.0-or-later).
  Kestrel limits it to one profiled compute program and extends its
  per-program cache key, not the global optimization mask.
- The opt-in Gather Classified 3 replacement is specialized from
  [GLinnik21's implementation](https://github.com/GLinnik21/larp/commit/004e88e2692107423f772c8cdb395134ee71fe8e)
  ([LarpCity #6812](https://github.com/larpcity/larp/issues/6812),
  GPL-3.0-or-later). Only class 3 is included.
- [LarpCity #3969](https://github.com/larpcity/larp/pull/3969)
  informs the existing car mask and resolve. This version adds
  a Kestrel-specific generation callback, resource retirement and
  silhouette protection for the tested FSR 3.1 proxy. AMD binaries
  are unmodified.

- [VODKA-RDNA v1.4.1-pre.2](https://github.com/VGLALALA/vodka-rdna/releases/tag/v1.4.1-pre.2)
  informed the use of multiple HUD-free images. Kestrel limits the
  number of images by the active adapter's budget and waits at reuse
  when the ring is constrained.

## Cable rendering and vehicle gallery

- The native Windows RDNA 3 cable workaround draws on the public
  [mesh ordering experiment by BoogieWoogie23](https://github.com/Mrsalai/kalinka/pull/3348),
  [Jaxe's mesh/pixel pair investigation](https://github.com/JaxeMaster/Jaxe/pull/351)
  and [the conservative rasterization discussion](https://github.com/tando101hx/Theseus-Studio/pull/1).
  Kestrel limits both changes to the matching cable shader pair.
- The phone gallery captions are text panels, not the underlying game
  artwork. Vehicle names were cross-checked with the
  [Kerosene Simplified Chinese locale](https://github.com/ACDevkit/Kerosene/blob/aabebecc18709a9af2806f5972e1ed8faa83bd23/data/locales/zh-CN.ini).
  Captions use rasterized [Noto Sans CJK](https://github.com/notofonts/noto-cjk)
  lettering. No font file or game texture is included.

## Rendering fixes in 0.30.2

- The FSR 3.1 chase-camera work draws on the separate motion and occlusion
  approaches discussed in [FixFSRVI](https://github.com/P2xe1/FixFSRVI),
  [Kalinka #2550](https://github.com/Mrsalai/kalinka/pull/2550) and
  [VIllow](https://github.com/dafaprasetya/VIllow). Kestrel uses its existing
  mask and resolve passes; no AMD DLL is patched.
- The makeup fix was informed by [Clancy's shader work](https://github.com/ka1qux/clancy-larp/commit/82fd0f60e7563c4794b90ff4febea8a6356b99ae)
  and [Jaxe #225](https://github.com/JaxeMaster/Jaxe/issues/225).
  The targeted RDNA 3 indirect-draw ordering also takes account of
  [community device-loss reports](https://github.com/JaxeMaster/Jaxe/issues/158#issuecomment-8026571832).

[Corresponding source and build scripts](https://github.com/niansi12580/kestrel-next/tree/v0.30.2).

## Background mip preparation

Inspired by [aptenstudio and LarpCity contributors, #6457](https://github.com/larpcity/larp/pull/6457)
([2b297759](https://github.com/larpcity/larp/commit/2b297759085906c3c2fc403a02e7301209f429c9),
GPL-3.0-or-later). Kestrel-Next contributors adapted the preparation
strategy on 2026-12-13 with a 128-entry weak-reference queue, expiry,
batch cancellation, memory checks and one-launch overrides.
[Corresponding source and build scripts](https://github.com/niansi12580/kestrel-next/tree/v0.20.1).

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
the original integration are available [at v0.20.0](https://github.com/niansi12580/kestrel-next/tree/v0.20.0)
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
