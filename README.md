<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset=".github/assets/logo-light.png">
  <img alt="Project Kestrel-Next" src=".github/assets/logo-dark.png" width="680">
</picture>

<h3>在 Windows 上原生畅玩你自己拥有的 Xbox Series 游戏版本</h3>

没有虚拟机，也没有云串流 —— 一个 <code>kestrel-next.exe</code> 直接在你的电脑独显与 VR 头显上原生运行。<br>
<sub>Play your own Xbox Series X|S copy natively on Windows — uncapped 60–120+ FPS, 5.5 GB RAM, or Stereoscopic 6DoF VR.</sub>

<br><br>

<img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows%2010%20%C2%B7%2011-native%20x64-0078D4?style=flat-square&logo=windows11&logoColor=white">
<img alt="Direct3D 12" src="https://img.shields.io/badge/Direct3D%2012-SM%206.6-107C10?style=flat-square">
<img alt="AMD Radeon RX 6000, 7000 and 9000" src="https://img.shields.io/badge/AMD%20Radeon-RX%206000%20%C2%B7%207000%20%C2%B7%209000-ED1C24?style=flat-square&logo=amd&logoColor=white">
<img alt="NVIDIA GeForce RTX 20 to 50" src="https://img.shields.io/badge/NVIDIA%20RTX-20%20%C2%B7%2030%20%C2%B7%2040%20%C2%B7%2050-76B900?style=flat-square&logo=nvidia&logoColor=white">
<img alt="100% Offline" src="https://img.shields.io/badge/离线运行-100%25%20Offline-2EA043?style=flat-square">
<img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-A42E2B?style=flat-square">
<a href="https://github.com/niansi12580/kestrel-next/releases/latest"><img alt="Download Latest Release" src="https://img.shields.io/badge/下载整合包-Latest%20Release-2EA043?style=flat-square"></a>

<br>

<img alt="Uncapped 60 to 120+ FPS" src="https://img.shields.io/badge/解锁帧率-60%20~%20120%2B%20FPS-2EA043?style=flat-square">
<img alt="5.1 to 6.6 GB RAM" src="https://img.shields.io/badge/内存占用-仅%205.1~6.6%20GB%20(16G可玩)-0969DA?style=flat-square">
<img alt="FSR 4.1.2 and 3.1.6" src="https://img.shields.io/badge/AMD%20FSR%204.1.2-超分%20%C2%B7%20帧生成%20%C2%B7%20Anti--Lag%202-ED1C24?style=flat-square&logo=amd&logoColor=white">
<img alt="DLSS 4.5 and Reflex" src="https://img.shields.io/badge/DLSS%204.5-超分%20%C2%B7%202x--4x%20插帧%20%C2%B7%20Reflex-76B900?style=flat-square&logo=nvidia&logoColor=white">
<img alt="Live Ray Tracing Toggle" src="https://img.shields.io/badge/硬件光追-F10%20免重启热开关-2EA043?style=flat-square">
<img alt="PC Mouse and Keyboard" src="https://img.shields.io/badge/原生键鼠-1%3A1%20瞄准%20%C2%B7%20地图拖拽%20%C2%B7%20真驾驶舱-2EA043?style=flat-square">
<img alt="OpenXR 6DoF VR" src="https://img.shields.io/badge/OpenXR%20VR-6DoF%20体感双手%20%C2%B7%20独立举枪-0284C7?style=flat-square">

<br><br>
<b><a href="#三步开玩--quick-start">三步开玩</a></b> ·
<a href="#核心亮点--highlights">核心亮点</a> ·
<a href="#配置要求--requirements">配置要求</a> ·
<a href="#快捷键与键位--controls">快捷键与键位</a> ·
<a href="#vr-模式上手--openxr-pcvr">VR 模式</a> ·
<a href="#常见问题--faq">常见问题</a>

</div>

<br>

> [!NOTE]
> **纯净开源声明**：本项目基于 `GPL-3.0-or-later` 开源，**不包含任何游戏本体文件、固件密钥或受版权保护的资源**。你需要自备合法拥有的游戏文件；程序全程离线运行，且绝不会修改你的游戏目录。

---

## 三步开玩 · Quick Start

1. **下载解压**：前往 [**Releases 页面**](../../releases/latest) 下载最新的 `Kestrel-Next-v*-win64.zip`，解压到固态硬盘（SSD）任意文件夹。
2. **双击启动**：双击 **`start-kestrel-next.cmd`**，首次运行会弹出文件夹选择框，选中你的游戏目录即可一键进入（之后会自动记住路径）：
   - 想要 **一键硬件与环境体检**：双击 **`doctor-kestrel-next.cmd`**
   - 想要 **戴头显玩 6DoF VR 模式**：先开 Virtual Desktop / Quest Link / SteamVR，再双击 **`start-kestrel-next-vr.cmd`**
3. **游戏内实时调节**：进游戏后随时按 **`F10`** 打开全中文鼠标设置菜单（帧率上限、超分、帧生成、光追、FOV、画质预设点一下立即生效），按 **`F9`** 查看帧率与显存监控。

---

## 核心亮点 · Highlights

| 特性 | 实际游玩体验 |
| :--- | :--- |
| **解锁 30 帧上限** | 支持 **`60 / 120 / 不限帧率`** 高刷运行；4K 超分下原生可达 `30 ~ 58 FPS`，开启 2x 帧生成可达 **`65 ~ 90+ FPS`**。 |
| **省内存、不爆 8G 显存** | 游戏运行实测仅占 **`5.1 ~ 6.6 GB` 内存**，**16 GB 内存电脑**无需担心爆内存；内置 **8 GB 显卡自动显存保护**，长时间跑图不掉帧。 |
| **A 卡 / N 卡全满血** | 开箱内置 **AMD FSR 4.1.2 / 3.1.6**、**NVIDIA DLSS 4.5**、**Intel XeSS**、帧生成（含高速行车防鬼影）及 **Reflex / Anti-Lag 2** 低延迟。 |
| **光追免重启热开关** | 硬件光线追踪稳定不掉驱动，支持在游戏里按 **`F10` 随时开关光追**，无需退游戏重启（关闭光追启动还能立省约 1.5 GB 显存）。 |
| **真正顺手的 PC 键鼠** | **1:1 零延迟鼠标视角**、**大地图鼠标拖拽平移与滚轮缩放**、**狙击镜滚轮变倍**、**真第一人称驾驶舱视角**、四档独立 FOV（80°–120°），屏幕按键图标自动在键鼠与手柄间切换。 |
| **`F10` 画质工作台 & 一键体检** | 全中文鼠标悬浮/点击/滚轮直控：提供 **4 档一键引擎画质预设**（主机原版 / 高帧优先 / 均衡高画质 / 极致拉满），按分类解锁 **73 项底层画质参数**（阴影、体积雾、水面、视距）及实时**人群/车流密度**与**去景深开关**；自带 `doctor` 一键电脑体检。 |
| **原生 OpenXR 6DoF VR** | 支持 **Quest 2 / 3 / Pro**、**Pico 4 / Ultra**、**SteamVR** 头显：提供第一人称**体感双手骨骼追踪**、**右手柄独立举枪瞄准**（头看左边、手朝右开枪）与 **3D 悬浮透明 HUD**；平时玩 2D 模式完全零开销。 |

---

## 配置要求 · Requirements

| 项目 | 最低配置（1080p 流畅游玩） | 推荐配置（2K / 4K 高画质或 VR） |
| :--- | :--- | :--- |
| **操作系统** | Windows 10（20H1+）或 Windows 11 64 位 | Windows 11 64 位最新版 |
| **显卡 (GPU)** | 支持 DX12 SM 6.6 + 网格着色器：RTX 2060 / RX 6600 或更高 | RTX 4070 / RX 7800 XT / RX 7900 XTX / RX 9070 XT 或更高 |
| **显存 (VRAM)** | **8 GB**（自动开启显存保护；6 GB 可加 `-SeriesS` 参数） | **12 GB 及以上** |
| **处理器 (CPU)** | 支持 AVX2 的 6 核处理器（Intel 10 代 / 锐龙 3000 及以上） | 8 核及以上（锐龙 X3D / Zen 4·5 双 CCD / Intel 13·14 代自动优化） |
| **内存 (RAM)** | **16 GB**（开启系统自动管理虚拟内存） | **32 GB** 双通道内存 |
| **硬盘** | **固态硬盘 (SSD)**（预留约 4 GB 管线缓存空间） | NVMe 固态硬盘 |

---

## 快捷键与键位 · Controls

### 面板与工具快捷键

| 按键 | 功能 |
| :--- | :--- |
| **`F10`** | 打开 / 关闭 **中文实时设置菜单**（支持鼠标点击、滚轮与方向键，手柄可同时按 `View + Menu`） |
| **`F9`** | 打开 / 关闭 **帧率、1% Low、CPU/GPU 与显存监控悬浮窗** |
| **`F7` / `V`** | 切换第一人称视角（车内为真驾驶舱方向盘视角） |
| **`F8`** | 切换载具镜头鼠标自动回正模式（开启 / 自动延迟 / 关闭） |
| **`F6`** | 释放或重新锁定鼠标光标 |
| **`[` / `]`** | 实时调低 / 调高鼠标灵敏度 |
| **`Alt + Enter`** | 切换无边框全屏 / 窗口模式 |
| **`F11` · `Ctrl + F11`** | *(仅 VR 模式)* `F11` 一键回正当前坐姿/站姿中心 · `Ctrl + F11` 切换 **沉浸 6DoF ↔ 3D 巨幕** |

### 游戏内默认键鼠操作（可在 `controls.ini` 自定义改键）

| 场景 | 默认按键 |
| :--- | :--- |
| **徒步行动** | `W A S D` 移动 · `Shift` 快跑 · `Space` 跳跃 · `Ctrl` 下蹲 · `Q` 掩体 · `E` 互动 · `F` 上下车 |
| **射击与武器** | `鼠标左键` 射击 · `鼠标右键` 瞄准 · **`开镜时滚轮` 放大/缩小狙击镜倍率** · `R` 换弹 · `Tab` 武器轮盘 |
| **驾驶载具** | `W / S` 油门与刹车 · `A / D` 平滑转向 · `Space` 手刹 · `H` 车灯 · `Ctrl` 收起手机 · `Tab + Q` 切换轮盘页 |
| **大地图交互** | **`鼠标左键/中键按住拖动` 平移地图** · **`滚轮` 围绕光标缩放** · `左键单击` 标点 · `右键` 返回 |
| **飞行与小游戏** | `W / S` 升降油门 · `I J K L`（或小键盘 / `Alt + 鼠标`）控制飞机俯仰滚转与双摇杆小游戏 |

---

## VR 模式上手 · OpenXR PCVR

1. 先在电脑上启动你的头显串流或运行时（**Virtual Desktop (VDXR)**、**Quest Link** 或 **SteamVR**）。
2. 双击 **`start-kestrel-next-vr.cmd`**（或命令行运行 `.\start-kestrel-next.ps1 -Vr -VrStereo hybrid` 开启混合真双目立体模式）。
3. 戴上头显进入游戏后：
   - 按 **`F11`** 重置正前方视角与身高；按 **`V`** 切换到第一人称即可激活 **6DoF 体感双手与右手柄独立举枪瞄准**。
   - 按 **`F10`** 可随时开关 `VR 显示模式（沉浸 6DoF / 3D 巨幕）`、`VR 悬浮 3D 界面`、`VR 头部视角追踪` 与 `VR 体感双手`。

---

## 常见问题 · FAQ

- **Q：第一次启动游戏为什么会有几分钟的编译进度条？**
  - **A**：首次运行需要将主机着色器一次性编译为本地显卡缓存。编译完成后，**以后每次启动只需 7 ~ 14 秒即可进游戏**，且版本更新不会破坏已有缓存。
- **Q：我的存档和配置文件放在哪里？**
  - **A**：全部存放在解压目录下的 `data/`（存档与 `settings.ini`）、`cache/`（着色器缓存）和 `logs/`（日志）中，**完全绿色便携，不碰游戏原目录**。
- **Q：8 GB 显存显卡或者 CPU 压力大的城市场景怎么调更流畅？**
  - **A**：按 `F10` 切到 **`[引擎画质]`** 标签页，把一键预设改为 **`高帧优先 (FPS Boost)`**，或者在 **`[核心设置]`** 里适当调低 `人群密度` / `车流密度`（例如 `65%`）并开启 `FSR 3.1` + `2x 帧生成`，帧率会立刻大幅提升。
- **Q：遇到进不去游戏或闪退怎么排查？**
  - **A**：直接双击 **`doctor-kestrel-next.cmd`**，它会自动检查你的显卡驱动、D3D12 特性、NVIDIA 着色器堆大小、音频设备、内存/虚拟内存及游戏文件完整性，并给出中文修复建议。

---

<details>
<summary><b>开发者信息：实测帧率参考、模块架构与源码编译（点击展开 / Developer &amp; Build Guide）</b></summary>

<br>

### 实测性能参考（`Ryzen 9 9900X` + 单通道 `16 GB DDR5-6000` + `RX 7900 XTX`）

| 测试配置（`2560x1440 -> 3840x2160` 4K 输出） | 实测帧率 | 物理内存占用 |
| :--- | :--- | :--- |
| **FSR 质量档 · 关闭光追 · 无帧生成（纯原生）** | 平均 **`34.9 FPS`**（轻负载街区/室内 **`38.7 ~ 58.6 FPS`**） | **`5.1 ~ 6.6 GB`** |
| **FSR 4.1.2 质量档 · 开启硬件光追 (`DXR 1.1`) · 无帧生成** | 平均 **`31.5 ~ 33.1 FPS`**（峰值 **`78.5 FPS`**，连续游玩零崩溃） | **`5.5 ~ 6.6 GB`** |
| **FSR 质量档 · 开启硬件光追 (`DXR 1.1`) · 开启 2x 帧生成** | 平均 **`66.7 FPS`**（峰值 **`91.3 FPS`**） | **`5.5 ~ 5.8 GB`** |

### 核心工作区结构

- `apps/kestrel-next` — 命令行前端（`run`、`doctor`、`inspect`、`census`、`translate`、`config`、`zip-logs`、`nv-profile`）。
- `crates/kn-gpu` & `crates/kn-shader` — Direct3D 12 后端、GFX10.3 → SM 6.6 DXIL 编译器、双阶段排空 DXR 1.1 光追、FSR/DLSS/XeSS 超分插帧、OpenXR 立体渲染与 `F9`/`F10` 悬浮面板。
- `crates/kn-recomp` — 18 个核心热点函数 `AVX2 / AVX-512` 原生重编译器。
- `crates/kn-hle`、`crates/kn-loader` & `crates/kn-game` — PE64 加载器、系统服务 HLE、双 CCD / X3D 三分区线程调度、4 倍并发 DirectStorage、键鼠映射与 6DoF 手臂骨骼 IK。
- `scripts/` — 免配置启动脚本（`start-kestrel-next.cmd`、`start-kestrel-next-vr.cmd`、`doctor-kestrel-next.cmd`）与默认 `controls.ini`。

### 从源码编译

环境要求：Windows 10/11 x64、Rust `stable` (`x86_64-pc-windows-msvc`)、Windows 10/11 SDK（含 `dxc.exe`）。

```powershell
cargo build --release -p kestrel-next
cargo test --workspace
```

</details>

---

## 开源协议与致谢 · License

本项目基于 **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** 协议开源，详见 [LICENSE](LICENSE)。

致谢开源社区的 clean-room 研究与 GPLv3 基础贡献（包括 `larp`、`larp-amd`、`Darner` 及 `larp-vr`）。
