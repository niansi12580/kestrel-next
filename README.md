<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset=".github/assets/logo-light.png">
  <img alt="Project Kestrel-Next" src=".github/assets/logo-dark.png" width="680">
</picture>

<p><b>English</b> · <a href="README.zh-CN.md">简体中文</a></p>

<h3>v0.40.0 · Windows Native by default — a major leap in image quality</h3>

Kestrel-Next has moved to a runtime and Direct3D 12 renderer compiled natively for Windows. Classic is still included.

<img alt="Windows 10 and 11, native" src="https://img.shields.io/badge/Windows%2010%20%C2%B7%2011-native-0078D4?style=flat-square&logo=windows11&logoColor=white">
<img alt="Direct3D 12, shader model 6.6" src="https://img.shields.io/badge/Direct3D%2012-shader%20model%206.6-107C10?style=flat-square">
<img alt="AMD Radeon RX 6000, 7000 and 9000 series" src="https://img.shields.io/badge/AMD%20Radeon-RX%206000%20%C2%B7%207000%20%C2%B7%209000-ED1C24?style=flat-square&logo=amd&logoColor=white">
<img alt="NVIDIA GeForce RTX 20, 30, 40 and 50 series" src="https://img.shields.io/badge/NVIDIA%20RTX-20%20%C2%B7%2030%20%C2%B7%2040%20%C2%B7%2050%20series-76B900?style=flat-square&logo=nvidia&logoColor=white">
<img alt="Works offline" src="https://img.shields.io/badge/works-offline-2EA043?style=flat-square">
<img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-A42E2B?style=flat-square">
<a href="https://github.com/niansi12580/kestrel-next/releases/latest"><img alt="Download latest release" src="https://img.shields.io/badge/download-latest%20release-2EA043?style=flat-square"></a>

</div>

On our RX 7900 XTX, the most noticeable difference in play was **a much clearer picture than Classic**. This release also targets rear-bumper trails, shadows under moving cars, road markings and the 4K HUD. This is a visual assessment, not a fixed FPS gain or a promise that all ghosting is gone.

## Quick start

1. Download **`Kestrel-Next-v0.40.0-win64.zip`** from the [v0.40.0 release](https://github.com/niansi12580/kestrel-next/releases/tag/v0.40.0). Extract the entire ZIP to a writable SSD folder separate from your game. **Upgrading? Copy your progress first, as described below.**
2. Double-click **`start-kestrel-next.cmd`**. Pick the folder of your own supported Xbox Series **1.0.2.1** copy. Leave the window open while it prepares the Windows program, renderer pack and known pipelines locally. No development tools required.
3. **F10 → Picture → Language** changes the menu language. New profiles start in English and remember your choice. **F9** cycles through eagle + FPS, detailed stats and hidden. The compact counter shows output FPS when generating frames and native FPS otherwise.

> Windows loads the program prepared locally from the player's files. The natively compiled components are the Kestrel runtime and renderer, not a rebuild from the game's source code. The download contains no game, keys, personal saves or prebuilt game renderer pack.

## Launchers and progress

| Double-click | Runtime | Saves and graphics settings |
| :--- | :--- | :--- |
| **`start-kestrel-next.cmd`** | **Windows Native desktop · default** | `native/data/` |
| `start-kestrel-next-vr.cmd` | Native OpenXR | `native/vr-data/` |
| `start-kestrel-classic.cmd` | Classic desktop | `data/` |
| `start-kestrel-classic-vr.cmd` | Classic OpenXR | Existing Classic `data/` |

**Already have the original v0.40.0?** This is a keyboard and mouse reissue under the same version. Close the game, back up your folder, download the ZIP again and extract it over the existing installation. Keep the cache. The launcher checks and reuses compatible local program and renderer files. Look for `Kestrel keyboard v1` on the desktop launch.

**Moving from Classic or changing folders:** Keep the original installation. Copy `data/`, `controls.ini` and `bindings.ini` to the new extraction root before first use. Keep `game_dir.txt` and `save-backups/` as needed. If you already have Native profiles, also preserve `native/data/`, `native/vr-data/`, `native/vr-profile/`, `native/save-backups/` and custom INIs under `native/`. Do not copy old binaries over new ones.

Native desktop and Native VR **each make a separate, verified copy on first preparation** of `saves/` and `storage/` from this installation's `data/7952987A/`. Without a Classic save, each starts fresh. Existing Native progress is never re-imported. The three profiles do not sync back and forth. Native desktop and VR share only the rebuildable renderer files and pipeline cache.

**If Native cannot start, the launcher names the corresponding Classic shortcut and explains why.** It never silently switches engines or writes your new progress back to Classic. `doctor-kestrel-next.cmd` and `bench-kestrel-next.cmd` remain Classic tools.

## Native highlights

- **Rendering:** Revised vehicle reprojection and edge handling for FSR frame generation, a separate high-resolution HUD and a road shading correction. Frame generation starts off; enable it in F10 if desired.
- **Latency:** Common settings on AMD show Anti-Lag 2. Expert also lists Reflex as NVIDIA-only. NVIDIA users retain Reflex Off / On / Boost. Availability depends on your adapter and driver.
- **Desktop controls:** Classic gestures with Native's automatic right stick. **Just move the mouse** for lockpicking or hotwiring. No Alt required. You can still hold `Alt` to take over manually.
- **Story tools:** The regular desktop launch includes **F10 → Cheats**, with 79 entries across nine categories. Effects start off. The first effect requires a verified backup; training edits get separate backups. Use `-NoStoryTools` to opt out. [Controls and recovery](STORY.md)
- **OpenXR:** Start your OpenXR runtime before playing in VR. `F11` recenters; `Ctrl + F11` switches cinema and immersive modes. F10 includes stereo, head tracking, motion controls and HUD settings. VR uses real frames only, without desktop story tools.

### Native desktop keyboard and mouse

| Context | Defaults |
| :--- | :--- |
| On foot | `R` / `Mouse4` reload, `X` / `Backspace` back, `T` focus. Hold `Shift` while moving to sprint. |
| Aiming | **F10 → Controls** has separate right-click aim (60%) and rifle scope (100%) sensitivity settings. Wheel zoom in a magnified scope is optional. |
| Driving | `W / S` gas and brake, `A / D` steer, Space handbrake, `G` horn, `H` headlights, `Ctrl` put phone away. On an excavator use `Shift / Ctrl` for the arm and `Q` for the claw. Shift alone does not accelerate. |
| Fishing | Steer with `A / D`. Scroll down to reel faster as you scroll faster. Stop scrolling to return the stick to the mouse, or scroll up to stop immediately. Hold `Alt` and scroll down if not detected. |
| Reading | Scroll the text with the wheel. Hold `F5` while scrolling for manual reading without toggling pressure. |
| Safe dial | **Tap F5**. Right mouse + wheel adjusts the left ring, left mouse + wheel adjusts the right. Each notch changes 5%, or 1% with Shift. Release to hold both levels. Press F5 again to clear and exit. A custom F5 binding takes priority. |

On first desktop preparation only, compatible root bindings are imported into missing files or untouched original defaults. Replaced defaults get a `.before-kbm` copy. Edit in F10 or `native/bindings.ini` and `native/controls.ini` afterward. Classic and `native/vr-profile/` stay separate. The game window defaults to the English (US) layout if installed. Disable it in F10 → Controls, or use `-KeepIme` for one launch.

> **Verification:** Offscreen tests cover input replay, save copies, D3D12 eye readback and simulated OpenXR sessions. Control feel, in-game tool effects, physical headsets and tracked controllers still need hands-on validation. No physical NVIDIA GPU was tested.

## Requirements and troubleshooting

- Windows 10/11 x64, an x86-64-v3 CPU (including AVX2) and a recent graphics driver. Native checks for a supported AMD or NVIDIA GPU with D3D12 SM 6.6, resource binding tier 3, tiled resources tier 2, mesh shaders, enhanced barriers and DXR 1.1. Allow at least **8 GB free** for initial preparation, plus room for cache growth.
- **Check only:** Run `.\start-kestrel-next.cmd -DryRun -GameDir "D:\Games\MyGame"` from the extracted folder. Before setup this checks the distribution, game build and GPU. After setup it also checks the pipeline list and selected components. `-PrepareOnly` builds local files and prepares the cache without starting gameplay. Both flags work with the Native VR shortcut too.
- **Recompiling every time?** No. The first setup uses compatible local Classic pipeline descriptions where available. Otherwise it prepares compute pipelines, then learns draw states as you play. A driver, GPU, pack or install path change can require preparation again. Don't clear the cache for normal updates.
- **Reporting a problem:** Include your GPU, driver, launcher and reproduction steps in an [issue](https://github.com/niansi12580/kestrel-next/issues/new). Check the current log under `native/logs/` and remove private paths. Do not upload game files, generated programs, renderer packs or saves.

<details>
<summary><b>Classic shortcuts and special gestures</b></summary>

These instructions are for `start-kestrel-classic.cmd`. Use `-KeepIme` to keep your current input method in Classic.

### Overlay & Window Shortcuts

| Key | Action |
| :--- | :--- |
| **`F10`** | Open / close the **Live Settings Menu** (click, drag sliders, scroll wheel, arrow keys, or `View + Menu` on controller) |
| **`F9`** | Cycle **eagle + FPS → full performance HUD → hidden**. The counter uses output FPS while frame generation is active and native FPS otherwise. |
| **`F7` / `V`** | Toggle first-person view (uses true driver cockpit camera inside vehicles) |
| **`F8`** | Cycle vehicle camera auto-centering (*On / Auto Delay / Off*) |
| **`F6`** | Release or recapture the mouse cursor |
| **`[` / `]`** | Decrease / increase mouse sensitivity live |
| **`Alt + Enter`** | Switch between borderless fullscreen and windowed mode |
| **`F11` · `Ctrl + F11`** | *(VR Mode)* `F11` recenter seated/standing 6DoF view · `Ctrl + F11` toggle **Immersive 6DoF ↔ 3D Cinema Screen** |

### Default PC Gameplay Keys (customizable in `controls.ini`)

| Context | Default Keys |
| :--- | :--- |
| **On Foot** | `W A S D` move · `Shift` sprint · `Space` jump · `Ctrl` crouch · `Q` cover · `E` interact · `F` enter/exit vehicle |
| **Focus** | On foot, press `Shift + Ctrl` even at rest, or `T` with the mouse captured. If you use a custom `bindings.ini`, add `Focus = T` and restart to use the shortcut. |
| **Right-click aim** | On foot, hold the right mouse button for **0.60×** camera speed. Release for normal look. Tune it under `F10 → Controls → Right-click aim sensitivity` or set `aim_sensitivity` in `controls.ini`. Use `1.00` for the previous speed. Vehicle and zoom settings are separate. |
| **Fishing** | After casting, steer with `A / D` and **scroll down to reel in**. Scroll faster to reel faster. Stop scrolling to let go, or scroll up to brake immediately. If the prompt still shows `I J K L`, hold `Alt` and scroll down. The original controls still work. |
| **Trigger pressure** | Tap `F5` while drilling. Hold **RMB + wheel** for the left ring or **LMB + wheel** for the right. Scroll up to increase, down to decrease (5% per notch, or 1% with `Shift`). Release to hold both values. Tap `F5` again to clear both and restore aim and fire before leaving. |
| **Reading** | **Scroll up or down** through a poster or document. The wheel icon replaces `I / K` while reading. Left-click to zoom, `F` to hide text. If the prompt still shows `I / K`, hold `F5` while scrolling. The original keys still work. |
| **Combat & Scopes** | `Left Click` fire · `Right Click` aim · **`Scroll Wheel` while aiming zooms sniper scopes** · **`R`** / `Mouse4` reload · `Tab` weapon wheel |
| **Driving** | `W / S` throttle & brake · `A / D` smooth steering · `Space` handbrake · `G` horn (hold even when stopped) · `H` headlights · `Ctrl` put away phone |
| **World Map** | **`Left / Middle Drag` pan map** · **`Scroll Wheel` zoom around cursor** · `Left Click` waypoint · `Right Click` back |
| **Excavator** | `W / S` drive or reverse · `A / D` steer · `Shift / Ctrl` move the arm · `Q` close the claw. Travel and arm stay independent even at rest. Hold `Alt` for the `WASD` hotwire dial. |
| **Aircraft & Minigames** | `W / S` throttle · `I J K L` (or Numpad / `Alt + Mouse`) pitch, roll & dual-stick minigames |

**Reload bindings:** Keyboard `R` sends pad X. Keyboard `X` now sends pad B; `Backspace` still goes back. Existing custom bindings take priority. To adopt the new layout in `bindings.ini`, replace the two button lines with `X = R, Mouse4` and `B = X, Backspace`, then restart.

</details>

## Source and builds

The Windows Native backend is based on the Hustler work in [Darner v2026.12.26.01](https://git.gtahub.st/TrustNo1/Darner/releases/tag/v2026.12.26.01). See the [Windows build instructions](https://github.com/niansi12580/kestrel-next/blob/v0.40.0/native-lab/BUILD.md) for the exact upstream source, checksum, Kestrel changes, offscreen tests and packaging commands.

<details>
<summary><b>Classic only: previous measurements, crates and build steps</b></summary>

<br>

### Earlier Classic measurements — not a v0.40.0 Native benchmark (`Ryzen 9 9900X` + single-DIMM `16 GB DDR5-6000` + `RX 7900 XTX`)

| Scenario (`2560x1440 -> 3840x2160` 4K output) | Frame rate | System RAM |
| :--- | :--- | :--- |
| **FSR Quality · Ray Tracing OFF · No Frame Gen (100% Native)** | **`34.9 FPS` avg** (`38.7–58.6 FPS` in lighter streets/interiors) | **`5.1–6.6 GB`** |
| **FSR 4.1.2 Quality · Hardware Ray Tracing ON (`DXR 1.1`) · No Frame Gen** | **`31.5–33.1 FPS` avg** (`78.5 FPS` peak, 0 crashes) | **`5.5–6.6 GB`** |
| **FSR Quality · Hardware Ray Tracing ON (`DXR 1.1`) · 2× Frame Gen** | **`66.7 FPS` avg** (`91.3 FPS` peak) | **`5.5–5.8 GB`** |

### Workspace crates

- `apps/kestrel-next` — CLI front-end (`run`, `doctor`, `inspect`, `census`, `translate`, `config`, `zip-logs`, `nv-profile`).
- `crates/kn-gpu` & `crates/kn-shader` — D3D12 host backend, GFX10.3 → SM 6.6 DXIL compiler, drain-safe DXR 1.1 ray tracing, FSR/DLSS/XeSS upscaling & frame generation, OpenXR stereo runtime, and `F9`/`F10` overlay.
- `crates/kn-recomp` — 18 hot-function native `AVX2 / AVX-512` detours.
- `crates/kn-hle`, `crates/kn-loader` & `crates/kn-game` — PE64 loader, system HLE, 3-zone Dual-CCD / X3D thread scheduler, 4× parallel DirectStorage, PC mouse/keyboard & 6DoF dual-arm IK.
- `scripts/` — Windows launchers including `start-kestrel-classic.cmd`, `start-kestrel-classic-vr.cmd` and the Classic Doctor and default `controls.ini`.

### Building from source

Requires Windows 10/11 x64, Rust `stable` (`x86_64-pc-windows-msvc`), and the Windows 10/11 SDK (`dxc.exe`).

```powershell
cargo build --release -p kestrel-next
cargo test --workspace
```

The optional Streamline binaries are not in Git. To stage the same production runtime alongside a source build, download the [official 2.14.16 SDK ZIP](https://github.com/NVIDIA-RTX/Streamline/releases/tag/v2.14.16) and use `.\scripts\prepare-streamline.ps1 -SdkZip .\streamline-sdk-v2.14.16.zip -Bin .\target\release`. The script checks the archive, selects production files only and verifies signatures. Release ZIPs already include the runtime.

</details>

## License & acknowledgements

Licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [LICENSE](LICENSE).

Built upon clean-room research and open-source GPLv3 community foundations including `larp`, `larp-amd`, `Darner`, `Hustler`, and `larp-vr`.

The NVIDIA path adapts parts of [VODKA v0.7.0](https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d). See [third-party notices](THIRD-PARTY-NOTICES.md) for changes, attribution, and separate terms for NVIDIA® DLSS, NGX and NVIDIA Reflex runtime files.
