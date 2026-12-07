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
