# Kestrel-Next

**Kestrel-Next** is an open-source, modular Windows x64 / Direct3D 12 native execution & graphics translation runtime for Xbox Series X|S (Scarlett) executables, built for discrete desktop GPUs (AMD RDNA 2 / 3 / 4 & NVIDIA).

**Kestrel-Next** 是一个面向桌面独显（AMD RDNA 2 / 3 / 4 及 NVIDIA）的开源 Windows x64 / Direct3D 12 原生运行与图形转译底座。

> **Zero-Asset Policy / 纯净开源声明**：Licensed under **GPL-3.0-or-later** (`LICENSE`). This repository contains **zero game executables, proprietary SDK headers, shader dumps, or copyrighted assets**. Users must supply their own legally obtained title files.

---

## Key Features / 核心特性

- **Gen-2 UMA Placeholder VMM & ~7–8 GB RAM Footprint（二代硬件页表直映架构）**
  - Uses Win32 `VirtualAlloc2` + `MapViewOfFile3` hardware page-table aliasing instead of ~30 GB post-hoc shadow copies, keeping host RAM usage around ~7–8 GB.
- **DXR 1.1 Inline Raytracing, FSR 3.1.6 / XeSS-FG & Anti-Lag 2（硬件光追、多后端无鬼影帧生成与低延迟）**
  - Native RDNA 2/3/4 Wave32/Wave64 shader translation (~30% faster bit-exact compiler + RX 6000/7000/9000 crash protections & self-learning DRED shader fallback), 86 SM 6.6 HLSL compute replacements, automatic in-game TAA bypass, `Native` full-resolution AA mode, FSR 3.1.6 / Intel XeSS Frame Generation (+ XeLL), and AMD Radeon Anti-Lag 2.
- **High-Throughput Submission & Fast Warm Start（高吞吐提交与秒级热启动）**
  - Per-submission buffer upload deduplication, AVX2 dirty-run scanning, lock-free `RangeSet`, incremental dirty-word root constants, async 5-second background sweeps without GPU stalls, and `LARP_PIPELINE_HOLD=drawn` (~14–17s warm boot).
- **`kn-recomp` Surgical AVX2 / Runtime AVX-512 Hot Recompiler（15 个核心热点原生重编译）**
  - 15 zero-overlap hot-path functions (allocator/slot clearing, LOD math, spatial queries, lookup tables, spin/sync primitives) with automatic runtime AVX-512 dispatch and live dynamic TLS slot (`gs:[0x58][k]`) thunk probing.
- **Many-Core & Dual-CCD Ryzen Thread Scheduler（多核工作站与双 CCD 智能调度）**
  - Automatic `14+4` game/background core split on `>=16`-core CPUs, `LARP_CORES=ccd0` single-CCD pinning for dual-CCD Ryzen 9 CPUs, and `THREAD_PRIORITY_HIGHEST` boost for GPU frame/submission threads.
- **2x Supersampled Tactical Slate HUD & 1:1 PC Mouse + Keyboard（高清中文战术面板与原生键鼠）**
  - 2x supersampled `Microsoft YaHei UI` `F10` Live Settings Menu & `F9` Telemetry HUD (CPU/GPU model names, 1%/0.1% lows, frame-time sparkline, VRAM pool meter), automatic PC keyboard key-cap prompts, and seat-aware 1:1 mouse/keyboard (including vehicle `W/S` throttle/brake + `RMB/LMB` drive-by aim & shoot).

---

## Measured Runtime & Telemetry (`v0.2.1`) / 实测运行表现

Measured on a retail open-world Xbox Series X|S title (`26,503`-record `shaders.rpf` corpus; `83,506` listed pipelines + `7,051` quad-mask variants = `90,557` host pipelines), **Ray Tracing ON (`DXR 1.1` Tier 1.1)**, `1280x720 -> 1920x1080` (`FSR 3.1.6 Quality`), borderless `3840x2160` output:

- **Test Hardware (`GPU: AMD`)**: Windows 10/11 x64 · **AMD Radeon RX 7900 XTX 24 GB** (`RDNA 3`, Adrenalin `32.0.32029.2010`) · **2014 22nm Intel `Haswell-EP` 18-core / 36-thread low-clock workstation CPU (`~2.8–3.3 GHz` all-core, `DDR4-2133`)** · 32 GB DDR4 RAM · NVMe SSD.
- **Progression**: Loads -> Boots -> Main Menu -> In-World -> **Playable** (character control, interiors & exteriors, hardware ray-traced lighting & mirror reflections, XMA2 audio/voice, PC keyboard key-cap prompts & 1:1 mouse camera).

| Metric / 指标 | Measured Value / 实测数据 (`v0.2.1`) |
| :--- | :--- |
| **Native Frame Rate (Real, pre-FG)** | **`18.5 FPS` avg / `18.6 FPS` median** (`12.6–23.8 FPS` across `2,438–10,508 draws/frame`) |
| **Steady-State 1% Low (Real, pre-FG)** | **`10.3 FPS`** (`97.5 ms` median p99 frame time) |
| **Presented Frame Rate (`FSR 3.1.6` 2x FG)** | **`35.3 FPS` avg / `36.4 FPS` median / `47.1 FPS` peak** (`0` dropped generated frames) |
| **GPU Utilization (`RX 7900 XTX`, RT ON)** | **`55–58%` load** (`~42–45%` GPU headroom remaining; CPU IPC bound) |
| **System RAM (Private & Resident)** | **`8.1 GB` peak** (`8,268 MB` in world; `3.6 GB` at main menu) |
| **Dedicated GPU VRAM** | **`9.8 GB` / `23.2 GB`** (`2.7 GB` streamed textures, `1.7 GB` placed pools, `976 MB` heap mirror) |
| **Session Stability** | **`44+ min` continuous play, `0` crashes, `0` D3D12 device removals, `0` dropped draws** |

### CPU Single-Core Scaling & Hardware Headroom / CPU 性能扩展说明（CPU 越强，帧率越高）
- **2014 Silicon Squeezed to Its Physical Ceiling（老架构单核极限压榨）**: The `18.5–23.8 FPS` native (`35–47 FPS` FSR 2x FG) Ray Tracing ON numbers above were achieved on a **12-year-old 22nm `Haswell-EP` workstation CPU (`~2.8–3.3 GHz` all-core, `DDR4-2133`)** — roughly **~45–50%** of the single-core IPC and clock speed of modern desktop CPUs. Sustaining `4,000–10,500 D3D12 draws/frame` with RT enabled at this frame rate reflects `kn-recomp` (15 AVX2 detours), 8 parallel subrender recording threads, `14+4` physical-core isolation, and fast descriptor/command-list reuse pushing `Haswell-EP` IPC to its absolute limit.
- **Linear Scaling with Stronger CPUs（帧率随现代高主频/高 IPC CPU 显著跃升）**: Throughout world play with Ray Tracing ON, the **RX 7900 XTX sits at only `55–58%` GPU load** (`0.1 ms` upload copy time, `0.0 ms` readback stall), leaving **>40% GPU compute headroom untouched**. Because world frame pacing is strictly **CPU single-core IPC & D3D12 submission bound**, **the stronger the host CPU, the higher the native frame rate scales** — modern high-clock / 3D V-Cache desktop CPUs (`Zen 4 / Zen 5 / X3D` or `13th–14th Gen Core`, where `kn-recomp` also auto-dispatches **runtime `AVX-512`** and `LARP_CORES=ccd0` eliminates cross-CCD latency) directly convert that idle GPU headroom into higher native FPS.

### Known Caveats / 已知局限
- **CPU submission bottleneck on older low-clock CPUs**: Heavy exterior views (`8,800–10,500 draws/frame`) dip to `12.6–14.6 FPS` native (`~27–30 FPS` with FSR 2x FG) on `~3 GHz` Haswell-EP single-core IPC while GPU load stays around `55–58%`.
- **First-launch shader/pipeline cache build**: Cold first launch compiles `.blob` caches (`~35–40 min` once); once `>=200` drawn pipelines are recorded (`drawn-pipelines.txt`), subsequent launches unlock via `LARP_PIPELINE_HOLD=drawn` in `~14–17s`.
- **First-encounter world pipeline loads**: Pipelines drawn for the first time in a new area load from disk `.blob` caches on demand (brief hitch on first encounter, then kept in `drawn-pipelines.txt` for future runs).

---

## Upstream Lineage & What Kestrel-Next Changes / 上游血统与核心改动

Built on the open-source `GPL-3.0-or-later` foundations of **`larp`** (`gamingwithhomie/larp` / `larpcity/larp` `v1.2.3-amd.1`), **`larp-amd`** (`iceboerg00/larp-amd` `4.5.1`), and **`ReVictory`**. Key engineering additions in **Kestrel-Next**:

1. **`crates/kn-recomp` (15 Prologue-Verified AVX2 / Runtime AVX-512 Hot Detours)**:
   - Surgical native Rust replacements for 15 zero-overlap hot functions (allocator bump/alignment, LOD scale/multipliers, shader parameter & open-hash lookup, AVX2 spatial radius/segment culling, critical-section/MPMC queues/streaming bitmasks, and descriptor-slot clearing) with live `LoadLibraryExW(DONT_RESOLVE_DLL_REFERENCES)` TLS index discovery.
2. **AMD RDNA 3 (`RX 7000`) World-Entry TDR Stability & Low-FPS Pacing (`crates/larp-gpu/src/draw.rs`, `host.rs`, `dlssfg.rs`)**:
   - Retains full contiguous root-constant staging (`DestOffsetIn32BitValues = 0`) on spilled root signatures to prevent `0x887A0006` AMD driver timeouts on world entry, preserves synchronous `signal_copies()` ordering before direct-queue fence checks, keeps per-draw DRED `SetMarker` allocations off by default (`-GpuDebug` opt-in), enables `DXGI_PRESENT_ALLOW_TEARING` inside DWM Composed Flip (`+1px` DSC-safe borderless), and runs a `1 ms` `timeBeginPeriod(1)` + sub-millisecond spin-wait frame pacer.
3. **3-Zone Many-Core (`14+2+2`) & Dual-CCD (`ccd0`) Thread Placement + Lock-Free 8-Thread Subrender (`placement.rs`, `subrender.rs`)**:
   - On `>=16`-core hosts, isolates title threads on the first 14 physical cores, dedicates 1–2 separate physical cores exclusively to `THREAD_PRIORITY_HIGHEST` D3D12 submission & frame-pacer threads, and leaves the remaining cores for background PSO/DirectStorage/audio; pairs with lock-free per-thread TLS + 64-shard `FxHash` texture/shadow state tracking across 8 recording threads and whole-binary `x86-64-v3` (`AVX2+FMA+BMI2`) Fat-LTO codegen.
4. **2x Supersampled Tactical Slate `F9` / `F10` Overlay & AMD/NVIDIA Plug-and-Play Launcher**:
   - 2x supersampled `Microsoft YaHei UI` bilingual (`zh-CN` / `en`) HUD & live settings menu with `CPUID` / `DXGI_ADAPTER_DESC1` hardware model telemetry, plus a folder-picker PowerShell launcher (`scripts/start-kestrel-next.ps1`) that makes zero network requests and automatically configures NVIDIA's 2048 MiB shader heap (`nv-profile --mb 2048`), DLSS + DLSS-FG + Reflex on NVIDIA GPUs, or FSR 3.1.6 + FSR-FG on AMD GPUs.

---

## Quick Start & Hotkeys / 快速开始与快捷键

### Using Prebuilt Release / 使用发行包（推荐普通玩家）
1. Download `Kestrel-Next-v*-win64.zip` from [**Releases**](../../releases) and extract it to an SSD folder.
2. Double-click **`start-kestrel-next.cmd`** — on first launch it will pop up a folder picker to select your game directory (and save it to `game_dir.txt` for one-click startup next time).

```powershell
# Or pass -GameDir / -SeriesX from PowerShell:
.\start-kestrel-next.ps1 -GameDir "D:\Games\YourTitleFolder"
.\start-kestrel-next.ps1 -SeriesX
```

### In-Game Hotkeys / 游戏内快捷键

| Key / 按键 | Action / 功能 |
| :--- | :--- |
| **`F10`** | Toggle Live Settings Menu（打开/关闭实时中文设置菜单） |
| **`F9`** | Toggle Performance & Hardware HUD（打开/关闭帧率、CPU/GPU 型号与显存监控面板） |
| **`F7`** | Toggle First-Person Camera（切换第一人称视角） |
| **`F6`** | Toggle Mouse Cursor Capture（锁定/释放鼠标光标） |
| **`[` / `]`** | Decrease / Increase 1:1 Mouse Sensitivity（实时微调鼠标灵敏度） |
| **`Alt + Enter`** | Toggle Borderless / Windowed Mode（切换无边框全屏/窗口化） |

---

## Architecture / 项目结构

- **`apps/larp` (`kestrel-next.exe`)** — Unified CLI front-end (`run`, `inspect`, `census`, `translate`, `config`, `zip-logs`, `nv-profile`).
- **`crates/kn-recomp`** — Surgical AVX2 / AVX-512 hot-function recompiler with live `LoadLibraryExW` TLS index discovery.
- **`crates/larp-gpu` & `crates/larp-shader`** — D3D12 host backend, RDNA2 GCN/RDNA -> signed SM 6.6 DXIL compiler, DXR raytracing, FSR/DLSS upscaling & frame generation, and 2x supersampled Tactical Slate overlay renderer.
- **`crates/larp-hle` & `crates/larp-loader`** — Scarlett PE64 loader, `kernelx` / `xgameruntime` / DirectStorage HLE surface, thread affinity/priority scheduler, and seat-aware PC Mouse & Keyboard translation.
- **`scripts/`** — Portable zero-config Windows launcher (`start-kestrel-next.cmd` / `start-kestrel-next.ps1`) and default `controls.ini`.

---

## Building from Source / 从源码编译

Prerequisites: Windows 10/11 x64, Rust `stable` (MSVC), and Windows 10/11 SDK (`dxc.exe`).

```powershell
$env:RUSTUP_TOOLCHAIN = 'stable'
cargo build --release -p larp
# Output: target\release\kestrel-next.exe + target\shader-replace\*.dxil

cargo test --workspace
```

---

## License & Acknowledgements / 开源协议与致谢

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [LICENSE](LICENSE).

Built upon clean-room research and open-source GPLv3 community foundations including `larp-amd` (`iceboerg00/larp-amd`) and `ReVictory`.
