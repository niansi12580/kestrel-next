<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset=".github/assets/logo-light.png">
  <img alt="Project Kestrel-Next" src=".github/assets/logo-dark.png" width="680">
</picture>

<p><a href="README.md">English</a> · <b>简体中文</b></p>

<h3>v0.40.0 · 已转向 Windows 原生编译，画质巨幅提升</h3>

默认使用 Windows Native 运行库和 Direct3D 12 渲染器。经典版仍可单独启动。

<img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows%2010%20%C2%B7%2011-native-0078D4?style=flat-square&logo=windows11&logoColor=white">
<img alt="Direct3D 12" src="https://img.shields.io/badge/Direct3D%2012-shader%20model%206.6-107C10?style=flat-square">
<img alt="AMD Radeon RX 6000, 7000 and 9000" src="https://img.shields.io/badge/AMD%20Radeon-RX%206000%20%C2%B7%207000%20%C2%B7%209000-ED1C24?style=flat-square&logo=amd&logoColor=white">
<img alt="NVIDIA GeForce RTX 20 to 50" src="https://img.shields.io/badge/NVIDIA%20RTX-20%20%C2%B7%2030%20%C2%B7%2040%20%C2%B7%2050%20series-76B900?style=flat-square&logo=nvidia&logoColor=white">
<img alt="100% Offline" src="https://img.shields.io/badge/离线运行-100%25%20offline-2EA043?style=flat-square">
<img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-A42E2B?style=flat-square">
<a href="https://github.com/niansi12580/kestrel-next/releases/latest"><img alt="Download Latest Release" src="https://img.shields.io/badge/下载整合包-latest%20release-2EA043?style=flat-square"></a>

</div>

我们在 RX 7900 XTX 上实玩时，最直观的感受是**画面比经典版清晰得多**。这次还针对高速行车时的车尾、车底阴影、路面标线和 4K HUD 做了修正。画质描述来自实际观感，不代表固定的帧率增幅，也不保证每台机器都完全消除拖影。

## 三步开玩

1. 从 [v0.40.0 正式版](https://github.com/niansi12580/kestrel-next/releases/tag/v0.40.0) 下载 **`Kestrel-Next-v0.40.0-win64.zip`**，完整解压到可写的 SSD 目录。不要解压进游戏目录。**有旧进度？先按下面的升级说明复制存档。**
2. 双击 **`start-kestrel-next.cmd`**，选择自己拥有的 Xbox Series **1.0.2.1** 游戏目录。第一次会在本机准备 Windows 程序、渲染包和已知管线。请等窗口完成，无需安装编译工具。
3. 进入后按 **F10 → Picture → Language → 简体中文**。新用户默认英文，后续保留各自选择。**F9** 依次显示鹰标和帧率、详细数据、隐藏；开帧生成时精简档显示输出 FPS。

> 原生编译的是 Kestrel 的运行库和渲染器。Windows 直接加载从你自己的文件在本机生成的程序，并非取得游戏源码后重新编译。下载包不含游戏本体、密钥、个人存档或预制的游戏渲染包。

## 启动与存档

| 双击入口 | 使用的版本 | 进度与画质设置 |
| :--- | :--- | :--- |
| **`start-kestrel-next.cmd`** | **Windows Native 桌面版，默认** | `native/data/` |
| `start-kestrel-next-vr.cmd` | Native OpenXR | `native/vr-data/` |
| `start-kestrel-classic.cmd` | 经典桌面版 | `data/` |
| `start-kestrel-classic-vr.cmd` | 经典 OpenXR | 沿用经典版 `data/` |

**已经装过首版 v0.40.0？** 这是同版本键鼠修订版。退出游戏、备份原目录，重新下载同名 ZIP，完整覆盖解压到原位置，不要先清缓存。启动器会校验并复用兼容的本机程序和渲染包。看到 `Kestrel keyboard v1` 就是新版桌面键鼠。

**从经典版升级或换目录：** 保留原安装目录，把原来的 `data/`、`controls.ini`、`bindings.ini` 复制到新解压目录的根部，再首次启动。按需带上 `game_dir.txt`、`save-backups/`。已有 Native 用户另保留 `native/data/`、`native/vr-data/`、`native/vr-profile/`、`native/save-backups/` 和 `native/` 下的自定义 INI。不要用旧程序覆盖新程序。

Native 桌面版与 VR **分别在第一次准备时**，从当前安装的 `data/7952987A/` 复制并校验 `saves/` 和 `storage/`。没有旧档就从空档开始。已有的 Native 进度不覆盖，之后三份进度不互相同步。两种 Native 模式只共用可重建的渲染文件和管线缓存。

**不满足条件时，启动器会显示原因和对应的经典版入口。** 由你决定是否切换，不会自动打开另一个版本或把新进度写回旧档。`doctor-kestrel-next.cmd` 与 `bench-kestrel-next.cmd` 仍用于经典版。

## Native 亮点与操作

- **渲染**：优化 FSR 帧生成时的车尾重投影和画面边缘，分离高分辨率 HUD，减少文字和车影被错误插值。新增路面着色修正。初始关闭帧生成，按需在 F10 开启。
- **低延迟**：AMD 显卡在常用设置里显示 Anti-Lag 2；专家模式额外列出仅限 NVIDIA 的 Reflex。NVIDIA 显卡保留 Reflex 关 / 开 / 增强。功能取决于实际显卡和驱动。
- **桌面键鼠**：沿用经典版操作，同时保留 Native 的自动右摇杆。开锁、接线时**直接移动鼠标，不用按 Alt**；也可按住 `Alt` 手动接管。
- **单机工具**：普通桌面入口的 **F10 → 作弊** 包含 9 组、79 个设置和操作，默认关闭。首次实际生效前先备份，训练修改另备份。`-NoStoryTools` 可跳过工具。[详细用法和回档](STORY.zh-CN.md)
- **OpenXR**：先启动你使用的 OpenXR 运行时。按 `F11` 回正，`Ctrl + F11` 切换影院与沉浸模式。F10 提供双眼模式、头部跟踪、体感双手和 HUD 设置。VR 使用真实帧，不开插帧或单机工具。

### Native 桌面键鼠速查

| 场景 | 默认操作 |
| :--- | :--- |
| 步行 | `R` / `Mouse4` 换弹，`X` / `Backspace` 返回，`T` 专注。移动时按 `Shift` 冲刺。 |
| 瞄准 | **F10 → 控制** 分别调整右键瞄准（默认 60%）和高倍镜（默认 100%）。开镜时滚轮变焦，可单独关闭。 |
| 驾驶 | `W / S` 油门与刹车，`A / D` 转向，空格手刹，`G` 喇叭，`H` 车灯，`Ctrl` 收起手机。挖掘机用 `Shift / Ctrl` 移动支臂，`Q` 合爪，单按 `Shift` 不给油。 |
| 钓鱼 | `A / D` 控竿。向下滚收线，滚得越快收得越快；停滚后鼠标重新控制右杆，上滚立即停止。未识别时可按住 `Alt` 下滚。 |
| 阅读 | 滚轮滚动文字。未识别时按住 `F5` 再滚动，不会进入调压。 |
| 保险箱 | **短按 F5**，按住**右键**滚动调**左圈**，按住**左键**滚动调**右圈**。每格 5%，加 `Shift` 为 1%，松手保持。再按 F5 归零退出。自定义 F5 绑定优先。 |

首次准备桌面键鼠时，启动器从根目录导入兼容设置，只填补缺失文件或替换未改动的首版默认文件，替换前留存 `.before-kbm` 副本。以后在 F10 或 `native/bindings.ini`、`native/controls.ini` 修改；经典版和 VR 的 `native/vr-profile/` 不跟着变。默认在游戏窗口使用已安装的英文键盘布局，可在 F10 → 控制关闭，或用 `-KeepIme` 仅本次关闭。

> **验证范围：** 已做键鼠离屏回放、存档副本检查、D3D12 双眼回读和模拟 OpenXR 测试。键鼠手感、游戏内工具效果、真实头显与手柄仍待实机验收；NVIDIA 路径未做 N 卡实机验收。

## 配置和排查

- Windows 10/11 x64、支持 x86-64-v3（含 AVX2）的处理器、较新的显卡驱动。Native 需要受支持的 AMD 或 NVIDIA 显卡、D3D12 SM 6.6、资源绑定 Tier 3、分块资源 Tier 2、Mesh Shader、增强屏障及 DXR 1.1。以实际预检结果为准。首次准备至少留出 **8 GB**，之后缓存可能继续增长。
- **只检查**：在解压目录运行 `.\start-kestrel-next.cmd -DryRun -GameDir "D:\Games\MyGame"`。未准备时只核对发行文件、游戏版本和显卡；已准备时还检查管线与对应组件。`-PrepareOnly` 会准备本机文件和缓存但不进入游戏。VR 入口同样支持这两个参数。
- **每次都要编译吗？** 不用。首次先准备可识别的管线，有兼容的经典版描述表就复用。没有描述表时，先准备计算管线，游玩时逐步记录绘制状态。换显卡、驱动、渲染包或移动安装目录后可能需要重新准备。日常不要清缓存。
- **遇到问题**：保留 `native/logs/` 下本次日志，附上显卡、驱动、启动入口和复现步骤[提交反馈](https://github.com/niansi12580/kestrel-next/issues/new)。发出前删掉私人路径，不要上传游戏、存档或本机生成的文件。

<details>
<summary><b>经典版快捷键与专用手势</b></summary>

以下仅适用于 `start-kestrel-classic.cmd`。保留中文输入法可加 `-KeepIme`。

### 面板与工具快捷键

| 按键 | 功能 |
| :--- | :--- |
| **`F10`** | 打开 / 关闭 **实时设置菜单**（支持点击、拖动滑条、滚轮与方向键，手柄可同时按 `View + Menu`） |
| **`F9`** | 依次切换 **鹰标与帧率 → 详细性能面板 → 隐藏**。开启帧生成时优先显示输出帧率，否则显示原生帧率。 |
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
| **专注模式** | 徒步时按 `Shift + Ctrl`，原地也能用。鼠标锁定时可单按 `T`。已有自定义 `bindings.ini` 的玩家需另加一行 `Focus = T` 后重启。 |
| **右键瞄准** | 步行按住右键时视角速度默认为 **0.60 倍**，松开恢复。`F10 → 控制 → 右键瞄准灵敏度` 每次调 0.05 倍，设为 1.00 恢复旧手感。保存到 `controls.ini` 的 `aim_sensitivity`。载具和开镜倍率独立。 |
| **钓鱼** | 抛竿后用 `A / D` 控竿，**滚轮向下收线**。滚得越快，收得越快。停滚后收线停止，上滚可立即刹停。如果仍显示 `I J K L`，按住 `Alt` 向下滚即可。原键位保留。 |
| **保险箱调压** | 钻孔时短按 `F5`。**按住右键滚动调左圈**，**按住左键滚动调右圈**。上滚加压、下滚减压，每格 5%，加 `Shift` 每格 1%。松开保持两边的力度。离开前再按 `F5` 归零，恢复瞄准和开火。 |
| **阅读** | 查看海报或文档时，**滚轮上下滚动文字**，右下角的 `I / K` 会换成双向滚轮图标。左键缩放，`F` 隐藏文字。如果仍显示 `I / K`，按住 `F5` 再滚动，松开即恢复。原键位保留。 |
| **射击与武器** | `鼠标左键` 射击 · `鼠标右键` 瞄准 · **`开镜时滚轮` 放大/缩小狙击镜倍率** · **`R`** / `鼠标侧键 Mouse4` 换弹 · `Tab` 武器轮盘 |
| **驾驶载具** | `W / S` 油门与刹车 · `A / D` 平滑转向 · `Space` 手刹 · `G` 喇叭（停车也可按住） · `H` 车灯 · `Ctrl` 收起手机 · `Tab + Q` 切换轮盘页 |
| **大地图交互** | **`鼠标左键/中键按住拖动` 平移地图** · **`滚轮` 围绕光标缩放** · `左键单击` 标点 · `右键` 返回 |
| **挖掘机** | `W / S` 前进与倒车 · `A / D` 转向 · `Shift / Ctrl` 移动支臂 · `Q` 合爪。停车也分开控制，单按 `Shift` 不给油。接线小游戏按住 `Alt` 再用 `WASD`。 |
| **飞行与小游戏** | `W / S` 升降油门 · `I J K L`（或小键盘 / `Alt + 鼠标`）控制飞机俯仰滚转与双摇杆小游戏 |

**换弹键位：** 键盘 `R` 对应手柄 X，键盘 `X` 对应手柄 B，`Backspace` 仍可返回。已有自定义键位优先。如果保留了旧的 `bindings.ini`，想用新布局，请将对应两行改为 `X = R, Mouse4` 和 `B = X, Backspace`，重启生效。

</details>

## 构建与源码

Windows Native 基于 [Darner v2026.12.26.01](https://git.gtahub.st/TrustNo1/Darner/releases/tag/v2026.12.26.01) 的 Hustler 路线。Kestrel 的 [Windows 构建说明](https://github.com/niansi12580/kestrel-next/blob/v0.40.0/native-lab/BUILD.zh-CN.md) 提供固定上游源码、校验值、代码改动、离屏测试与打包命令。经典版仍可从仓库根目录用 `cargo build --release --locked -p kestrel-next` 构建。

## 开源协议与致谢

本项目基于 **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** 协议开源，详见 [LICENSE](LICENSE)。

致谢开源社区的 clean-room 研究与 GPLv3 基础贡献（包括 `larp`、`larp-amd`、`Darner`、`Hustler` 及 `larp-vr`）。

N 卡路径参考了 [VODKA v0.7.0](https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d)。改动、署名、NVIDIA® DLSS、NGX 和 NVIDIA Reflex 运行库的独立许可见[第三方声明](THIRD-PARTY-NOTICES.md)。
