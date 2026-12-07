# Kestrel-Next

**Kestrel-Next** is an open-source, modular Windows x64 / Direct3D 12 native execution & graphics translation runtime for Xbox Series X|S (Scarlett) executables, built for discrete desktop GPUs (AMD RDNA 2 / 3 / 4 & NVIDIA).

**Kestrel-Next** 是一个面向桌面独显（AMD RDNA 2 / 3 / 4 及 NVIDIA）的开源 Windows x64 / Direct3D 12 原生运行与图形转译底座。

> **Zero-Asset Policy / 纯净开源声明**：Licensed under **GPL-3.0-or-later** (`LICENSE`). This repository contains **zero game executables, proprietary SDK headers, shader dumps, or copyrighted assets**. Users must supply their own legally obtained title files.

---

## Key Features / 核心特性

- **Gen-2 UMA Placeholder VMM, `mimalloc` v3, ~7–8 GB RAM & 8GB GPU Dynamic VRAM Guard（二代硬件页表直映、`mimalloc` 内存引擎、遗忘描述符自动解钉与 8G 显卡动态防爆显存护航）**
  - Uses Win32 `VirtualAlloc2` + `MapViewOfFile3` hardware page-table aliasing (~7–8 GB host RAM, with fast spared-end placeholder coalescing eliminating redundant page-split syscalls), **`mimalloc` v3** global allocator, **`ownedslab` 16 MiB shared D3D12 heaps** for `<= 1 MiB` GPU-owned buffers, **fence-gated forgotten descriptor-slot VRAM unpinning** (type-matched null-descriptor writeback with 64-bit bloom pre-filtering so recreated render targets/UAVs never stay pinned in `HostHeap::kept`), and a zero-config **8GB GPU Protection Suite**: automatic `1984 MB` / `1536 MB` heavy-mission-safe stream-pool & 10-category budget scaling on 8GB/6GB GPUs (`F10` `流式显存池上限`), a real-time **Dynamic VRAM Watermark Texture Governor** (`F10` `纹理细节 = 自动`, holding 100% sharp textures until VRAM reaches 82%/92% and recovering smoothly), Placed Resource alias-pool sharing, and tighter 60% shadow-buffer placement.
- **2-Phase Drain-Safe DXR 1.1 Live Hot-Toggle, Hybrid Wave32/64 Execution, 91 SM 6.6 Replacements, FSR 3.1.6 / DLSS & Anti-Lag 2（双阶段安全排空实时光追热开关、混合双波宽原生加速、91 个手写 SM 6.6 计算替换、多后端帧生成与低延迟）**
  - Auto-adaptive **hybrid native `Wave32/64` shader execution** on AMD RDNA 3 / RDNA 4 (`RX 7000` / `RX 9000`, running PS/VS & Wave32 compute in native `Wave32` dual-issue and console `Wave64` tiled shadow/hair compute in bit-exact hardware `Wave64`; `Wave64` on RDNA 2; `Wave32` with `LanePairs` tiled hair/see-through shadow pairing on NVIDIA; selectable via `F10` `wave_mode`), **2-phase `Present`-drained `F10` Hardware Ray Tracing (`DXR 1.1`) live hot toggle & zero-VRAM `RT off` startup mode** (`ON -> OFF` immediately drops ray-query compute dispatches while keeping `view_shifts` `t253` & in-flight BVH builds intact across 4 `Present`s before draining `HEAP_SLOTS`; `OFF -> ON` warms up fresh BLAS/TLAS builds for 2 `Present`s before enabling traversal; starting with `ray_tracing = off` skips allocating host BVH pools altogether to save ~1.5–2 GB VRAM), **macro-tile LUT + cache-line coalesced 2D/3D texture detiling**, RX 6000/7000/9000 crash protections & self-learning DRED shader fallback, **91** SM 6.6 HLSL compute replacements, out-of-the-box `2560x1440 -> 3840x2160` (`Quality`) NVIDIA DLSS + DLSS-FG + Reflex & AMD FSR 3.1.6 + FSR-FG + Anti-Lag 2.
- **Lock-Free D3D12 Recording, TLS Layout Cache, Targeted `D3D12_BUFFER_BARRIER` & Hitch-Free Pipeline Scheduling（无锁命令录制、TLS 布局缓存、精准间接缓冲屏障与零顿卡异步管线调度）**
  - Whole-binary **`x86-64-v3` (`AVX2 + FMA + BMI1/BMI2 + LZCNT + POPCNT`)** codegen across Rust & C dependencies, lock-free `ExclusiveCell` command-list recording + D3D12 fixed-function state coalescing across 100k+ calls/frame, **64-slot lock-free TLS descriptor-layout caching with `O(1)` `shape_id` table-reuse elision**, **targeted `D3D12_BUFFER_BARRIER` `ExecuteIndirect` clamp barriers** (replacing full-GPU global barriers), `execute_own` fast-path `Present` submission, per-device `ID3D12RootSignature` & `ID3D12Device2` caching + zero-copy DXIL blob naming, lock-free 8-thread parallel `subrender` recording, **Scene-Aware 3D Gameplay Background PSO Auto-Freeze** (`>=250` draws/frame) paired with **dedicated background compute-pipeline draining** and an **`8 ms` non-blocking per-frame wait budget**, and `KN_PIPELINE_HOLD=drawn` (~7–9s warm boot).
- **`kn-recomp` Gen-2 AVX2 / Runtime AVX-512 Recompiler & Prefetched SIMD Descriptor Fill（18 个核心热点原生重编译 + 描述符表预取加速 + 动态 CPU 稳帧 LOD）**
  - **18** prologue-verified hot-path native replacements (including `CriticalSectionLockFast`, `NodeSpinLock`, and `NodeSpinTryLock` TTAS detours), a 2-slot-ahead `_mm_prefetch` + 256-bit SIMD fast path for `descriptor_table_fill` (~40,000 calls/frame), and an opt-in `F10` **Adaptive CPU Steady-FPS LOD Governor** (`动态 CPU 稳帧 LOD`: `Off / 20 / 25 / 30 / 45 FPS`) that smoothly scales only ultra-distant clutter when CPU draw-call spikes exceed target frame time while keeping close-up geometry & hero models at 100% precision.
- **Many-Core & Dual-CCD Ryzen Thread Scheduler（多核工作站与双 CCD 智能调度）**
  - Automatic `14+2+2` game/submission/background physical-core split on `>=16`-core CPUs, `KN_CORES=ccd0` single-CCD pinning for dual-CCD Ryzen 9 CPUs, and `THREAD_PRIORITY_HIGHEST` boost for GPU frame/submission threads.
- **2x Supersampled Tactical Slate HUD, Dynamic Weather Unlock & 500 Hz (`2 ms`) Seat-Aware PC Mouse + Keyboard（高清中文战术面板、动态天气循环解锁、多帧按键图标重绘与 500Hz 步行/载具智能分座键鼠）**
  - 2x supersampled `Microsoft YaHei UI` `F10` Live Settings Menu & `F9` Telemetry HUD (CPU/GPU model names, 1%/0.1% lows, frame-time sparkline, VRAM pool meter with live `-1M/-2M` governor badge), **automatic dynamic weather progression unlock** (`KN_WEATHER_FIX`, restoring natural weather transitions), **`2 ms` (500 Hz) focused keyboard/mouse polling** with TLS scan-code caching, **per-packet hitch-resilient camera motion queue**, **single- and multi-frame animated PC keyboard key-cap / PlayStation UI prompt redrawing**, and **seat-aware 1:1 PC controls** (on-foot `Space` Jump `A` / movement-gated `Shift` Sprint `L3` / `Ctrl` Crouch `R3` / `RMB` Aim; driving `Space` Handbrake / `Shift` Accelerate + Lean Forward / `Ctrl` Lean Back / `RMB` Precision Aim damping decoupled from the `Tab` weapon wheel + `LMB` Drive-by Fire).

---

## Measured Runtime & Telemetry (`v0.6.1`) / 实测运行表现

Measured on a retail open-world Xbox Series X|S title (`26,503`-record `shaders.rpf` corpus; `88,534` listed pipelines + `13,728` quad-mask variants), hybrid native **`Wave32/64`**, under **PortWatch Lab's standardized `2560x1440 -> 3840x2160` (`FSR 3.1.6 Quality`, No Frame Generation, Ray Tracing OFF)** baseline as well as **Hardware Ray Tracing ON (`DXR 1.1` Tier 1.1, live-toggleable `ON <-> OFF` in `F10`)**:

- **Test Hardware (`GPU: AMD`)**: Windows 10/11 x64 · **AMD Radeon RX 7900 XTX 24 GB** (`RDNA 3`, Adrenalin `32.0.32029.2010`) · **2014 22nm Intel `Haswell-EP` 18-core / 36-thread low-clock workstation CPU (`~2.8–3.3 GHz` all-core, `DDR4-2133`)** · 32 GB DDR4 RAM · NVMe SSD.
- **Progression**: Loads -> Boots -> Main Menu -> In-World -> **Playable** (on-foot sprinting & high-speed vehicle traversal, interiors & exteriors, zero-VRAM `RT off` startup & live-toggleable `DXR 1.1` ray-traced lighting/reflections, bit-exact `Wave64` tiled hair/cascade shadows, XMA2 256-stream audio/voice, PC keyboard key-cap prompts & 500 Hz seat-aware 1:1 mouse/keyboard).

### PortWatch Lab Standardized Baseline (`2560x1440 -> 3840x2160`, `FSR 3.1.6 Quality`, No Frame Generation, Ray Tracing OFF)

| Metric / 指标 | Measured Value / 实测数据 (`v0.6.1`, `1440p -> 4K`, No FG, RT OFF) |
| :--- | :--- |
| **Native Frame Rate (Real, No FG)** | **`19.4 FPS` avg / `18.3 FPS` median / `29.4 FPS` peak** (`14.1–20.6 FPS` dense exteriors across `4,000–12,812 draws/frame`; `22.2–29.4 FPS` lighter scenes across `1,753–3,844 draws/frame`; `7.7 ms` median host prep across `7,362` in-world frames) |
| **Steady-State 1% Low (Real, No FG)** | **`10.9 FPS`** (`92.1 ms` median `p99` frame time; up to **`14.0 FPS`** / `71.5 ms` `p99` in lighter scenes) |
| **GPU Utilization (`RX 7900 XTX`, `1440p -> 4K`)** | **`68–77%` load** (`~23–32%` GPU headroom remaining at `2560x1440 -> 3840x2160`; `0.1 ms` upload copy, `0.0–0.1 ms` readback; strictly CPU single-core IPC bound) |
| **System RAM (Private & Resident)** | **`8.2–9.2 GB`** in world (`4.3–4.4 GB` at main menu, with `mimalloc` v3 & UMA placeholder aliasing) |
| **Dedicated GPU VRAM (`1440p -> 4K`)** | **`~9.5–11.2 GB` / `23.2 GB`** (`11.1–11.2 GB` when live-toggled `ON -> OFF` with BVH arenas resident: `3.4 GB` placed texture objects, `2.6–2.7 GB` streamed textures, `1.3 GB` title memory copies; ~1.5 GB lower when booted with `ray_tracing = off`; auto-capped to `1,984 MB` stream pool on 8GB GPUs) |
| **Warm Startup Hold (`KN_PIPELINE_HOLD=drawn`)** | **`7.3s`** (`7,258–7,259 ms` across `3,731–3,886` drawn graphics + dispatched compute pipelines; 100% `.blob` cache compatible) |
| **Session Stability** | **`0` crashes, `0` D3D12 device removals** across cold/warm `ray_tracing = off` runs, live in-world `F10` `DXR 1.1` `ON -> OFF -> ON` hot-toggling, and `44+ min` continuous endurance play |

### Hardware Ray Tracing ON (`DXR 1.1` Tier 1.1) & Optional `FSR 3.1.6` 2x Frame Generation

- **`2560x1440 -> 3840x2160` (`FSR 3.1.6 Quality`, RT ON)**: **`15.9–26.2 FPS` native** (`33.4–45.1 FPS` presented with optional `FSR 3.1.6` 2x FG, `0` dropped generated frames), **`8.2–8.4 GB` RAM**, **`11.1–11.2 GB` VRAM**.
- **`1280x720 -> 1920x1080` (`FSR 3.1.6 Quality` in `3840x2160` borderless, RT ON)**: **`20.2 FPS` avg / `20.3 FPS` median / `28.4 FPS` exterior peak** (`36.0–39.0 FPS` interiors; **`39.9 FPS` avg / `54.4 FPS` peak** with optional `FSR 3.1.6` 2x FG), **`55–68%` GPU load**, **`7.5–8.1 GB` RAM**, **`9.8–10.2 GB` VRAM**, **`44+ min` crash-free**.

### CPU Single-Core Scaling & Hardware Headroom / CPU 性能扩展说明（CPU 越强，帧率越高）
- **2014 Silicon Squeezed to Its Physical Ceiling（老架构单核极限压榨）**: Both the **`19.4 FPS` avg / `29.4 FPS` peak (`2560x1440 -> 3840x2160`, No FG, RT OFF)** and **`20.2–28.4 FPS` (RT ON)** native results above were achieved on a **12-year-old 22nm `Haswell-EP` workstation CPU (`~2.8–3.3 GHz` all-core, `DDR4-2133`)** — roughly **~45–50%** of the single-core IPC and clock speed of modern desktop CPUs. Sustaining `4,000–12,812 D3D12 draws/frame` (`6.4–7.7 ms` median host preparation) at 1440p->4K reflects `kn-recomp` (18 AVX2 detours), `mimalloc` v3, 8 parallel subrender recording threads, `14+2+2` physical-core isolation, and fast descriptor/RootSignature/command-list reuse pushing `Haswell-EP` IPC to its absolute limit.
- **Linear Scaling with Stronger CPUs（帧率随现代高主频/高 IPC CPU 显著跃升）**: Even at **`2560x1440 -> 3840x2160`**, the **RX 7900 XTX sits at `68–77%` GPU load** with RT OFF (`55–68%` at lower render scale with RT ON; `0.1 ms` upload copy time, `0.0 ms` readback stall), leaving **23–32% GPU compute headroom untouched**. Because world frame pacing is strictly **CPU single-core IPC & D3D12 submission bound**, **the stronger the host CPU, the higher the native frame rate scales** — modern high-clock / 3D V-Cache desktop CPUs (`Zen 4 / Zen 5 / X3D` or `13th–14th Gen Core`, where `kn-recomp` also auto-dispatches **runtime `AVX-512`** and `KN_CORES=ccd0` eliminates cross-CCD latency) directly convert that idle GPU headroom into `30–60+ FPS` native performance.

### Known Caveats / 已知局限
- **CPU submission bottleneck on older low-clock CPUs**: Ultra-dense exterior views (`8,800–12,812 draws/frame`) dip to `14.1–15.6 FPS` native on `~3 GHz` Haswell-EP single-core IPC while RX 7900 XTX GPU load stays at `68–77%`.
- **First-launch shader/pipeline cache build**: Cold first launch compiles `.blob` caches (`~25–35 min` once); once `>=200` drawn pipelines are recorded (`drawn-pipelines.txt`), subsequent launches unlock via `KN_PIPELINE_HOLD=drawn` in `~7–9s` (all existing `.blob` and `dstorage` caches carry over seamlessly across upgrades).
- **First-encounter world pipeline loads**: Remaining uncached compute pipelines drain silently on a single background core even during 3D gameplay, while first-encounter non-lasting graphics pipelines use an `8 ms` non-blocking per-frame wait budget (warm `.blob` caches render on the first frame; cold driver compiles finish asynchronously without stalling traversal).

---

## Upstream Lineage & What Kestrel-Next Changes / 上游血统与核心改动

Originally derived from open-source `GPL-3.0-or-later` community compatibility-layer foundations (`larp` / `larp-amd` / `Darner`) and re-architected into the unified **`kn-*` / `Kestrel-Next`** workspace (`KN_*` environment configuration with seamless `LARP_*` fallback):

1. **`crates/kn-recomp` Gen-2 (18 Prologue-Verified AVX2 / Runtime AVX-512 Hot Detours + Prefetched SIMD Descriptor Fill + Adaptive CPU LOD)**:
   - Surgical native Rust replacements for 18 zero-overlap hot functions (allocator bump/alignment, adaptive distant-clutter LOD governor, shader parameter & open-hash lookup, AVX2 spatial radius/segment culling, TTAS critical-section & node spinlocks, MPMC queues/streaming bitmasks, and descriptor-slot clearing) with live `LoadLibraryExW(DONT_RESOLVE_DLL_REFERENCES)` TLS index discovery, paired with a `_mm_prefetch` + 256-bit SIMD fast path for `descriptor_table_fill`.
2. **2-Phase Drain-Safe DXR 1.1 Hot-Toggle, Hitch-Free 3D PSO Scheduling, Lock-Free `ExclusiveCell` Recording & Hybrid `Wave32/64` Execution (`crates/kn-gpu`, `crates/kn-shader`)**:
   - Coordinates live DXR 1.1 `ON <-> OFF` switching across parallel command-list workers by immediately dropping ray-query compute dispatches on `ON -> OFF` while draining in-flight BVH builds & `view_shifts` (`t253`) across 4 `Present`s (and skipping host BVH pool allocation altogether when started with `ray_tracing = off` to save ~1.5–2 GB VRAM); freezes speculative background graphics PSO compilation during active 3D gameplay (`>=250` draws/frame) while draining remaining compute pipelines on a background worker and capping non-lasting graphics waits to `8 ms`/frame; replaces per-call `CommandList` `Mutex` locks with `ExclusiveCell` + state coalescing + `execute_own` `Present` fast-path + `ownedslab` 16 MiB shared D3D12 heaps + `ID3D12RootSignature` caching; runs hybrid native `Wave32/64` on AMD RDNA 3 / RDNA 4 (`Wave32` + `LanePairs` tiled-shadow pairing on NVIDIA, `Wave64` on RDNA 2).
3. **3-Zone Many-Core (`14+2+2`) & Dual-CCD (`ccd0`) Scheduler + Lock-Free 8-Thread Parallel `subrender` Recording (`crates/kn-hle`, `apps/kestrel-next`)**:
   - Isolates title threads on the first 14 physical cores, dedicates 2 separate physical cores to `THREAD_PRIORITY_HIGHEST` D3D12 submission & frame-pacer threads, and leaves background cores for PSO/DirectStorage/audio; pairs with lock-free per-thread TLS + 64-shard `FxHash` state tracking across 8 parallel recording threads and whole-binary `x86-64-v3` (`AVX2+FMA+BMI2`) Fat-LTO codegen.
4. **2x Supersampled Tactical Slate `F9` / `F10` Overlay, Seat-Aware 500 Hz PC Controls & AMD/NVIDIA Plug-and-Play Launcher**:
   - 2x supersampled `Microsoft YaHei UI` bilingual (`zh-CN` / `en`) HUD & live settings menu with `CPUID` / `DXGI_ADAPTER_DESC1` hardware model telemetry, movement-gated `L3` `Shift` sprinting & seat-aware vehicle controls, plus a folder-picker PowerShell launcher (`scripts/start-kestrel-next.ps1`) that makes zero network requests and automatically configures NVIDIA's 2048 MiB shader heap (`nv-profile --mb 2048`), DLSS + DLSS-FG + Reflex on NVIDIA GPUs, or FSR 3.1.6 + FSR-FG on AMD GPUs.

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

### Default PC Controls & In-Game Hotkeys / 默认键鼠按键与快捷键

| Key / 按键 | Action / 功能 |
| :--- | :--- |
| **`W` / `A` / `S` / `D`** | Move (On Foot) / Throttle, Brake & Steer (Driving)（步行移动 / 载具油门刹车与转向） |
| **`Shift`** | Sprint `L3` (On Foot, movement-gated) / Boost & Lean Forward (Driving)（步行加速快跑 / 载具加速与前倾） |
| **`Space`** | Jump `A` (On Foot) / Handbrake (Driving)（步行跳跃 / 载具手刹漂移） |
| **`Ctrl` / `Mouse3`** | Crouch / Stealth `R3` (On Foot) / Lean Back (Driving)（步行下蹲潜行 / 载具后仰） |
| **`LMB` / `RMB`** | Fire / Aim (`RMB` precision aim while driving, decoupled from `Tab` weapon wheel)（射击 / 瞄准） |
| **`F` · `E` · `R` · `Q` · `Tab`** | Enter/Exit Vehicle (`F`) · Interact (`E`) · Reload (`R`) · Cover (`Q`) · Weapon Wheel (`Tab`) |
| **`F10`** | Toggle Live Settings Menu（打开/关闭实时中文设置菜单） |
| **`F9`** | Toggle Performance & Hardware HUD（打开/关闭帧率、CPU/GPU 型号与显存监控面板） |
| **`F7`** | Toggle First-Person Camera（切换第一人称视角） |
| **`F6`** | Toggle Mouse Cursor Capture（锁定/释放鼠标光标） |
| **`[` / `]`** | Decrease / Increase 1:1 Mouse Sensitivity（实时微调鼠标灵敏度） |
| **`Alt + Enter`** | Toggle Borderless / Windowed Mode（切换无边框全屏/窗口化） |

---

## Architecture / 项目结构

- **`apps/kestrel-next` (`kestrel-next.exe`)** — Unified CLI front-end (`run`, `inspect`, `census`, `translate`, `config`, `zip-logs`, `nv-profile`).
- **`crates/kn-recomp`** — Surgical AVX2 / AVX-512 hot-function recompiler with live `LoadLibraryExW` TLS index discovery.
- **`crates/kn-gpu` & `crates/kn-shader`** — D3D12 host backend, RDNA2 GCN/RDNA -> signed SM 6.6 DXIL compiler, drain-safe DXR 1.1 raytracing, FSR/DLSS upscaling & frame generation, and 2x supersampled Tactical Slate overlay renderer.
- **`crates/kn-hle`, `crates/kn-loader` & `crates/kn-game`** — Scarlett PE64 loader, `kernelx` / `xgameruntime` / DirectStorage HLE surface, thread affinity/priority scheduler, UI key-cap prompt hooks, and seat-aware PC Mouse & Keyboard translation.
- **`crates/kn-core`, `crates/kn-pe`, `crates/kn-formats`, `crates/kn-pipeline` & `crates/kn-tracy`** — `KN_*` configuration/logging/i18n (`LARP_*` compatible), PE32+ analyzer, XG macro-tile detiler & BCPack/XMA2 decoders, content-addressed cache, and Tracy profiler hooks.
- **`scripts/`** — Portable zero-config Windows launcher (`start-kestrel-next.cmd` / `start-kestrel-next.ps1`) and default `controls.ini`.

---

## Building from Source / 从源码编译

Prerequisites: Windows 10/11 x64, Rust `stable` (MSVC), and Windows 10/11 SDK (`dxc.exe`).

```powershell
$env:RUSTUP_TOOLCHAIN = 'stable'
cargo build --release -p kestrel-next
# Output: target\release\kestrel-next.exe + target\shader-replace\*.dxil

cargo test --workspace
```

---

## License & Acknowledgements / 开源协议与致谢

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [LICENSE](LICENSE).

Built upon clean-room research and open-source GPLv3 community foundations including `larp`, `larp-amd`, and `Darner`.
