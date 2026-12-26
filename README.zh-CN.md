<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset=".github/assets/logo-light.png">
  <img alt="Project Kestrel-Next" src=".github/assets/logo-dark.png" width="680">
</picture>

<p><a href="README.md">English</a> · <b>简体中文</b></p>

<h3>在 Windows 上原生畅玩你自己拥有的 Xbox Series 游戏版本</h3>

没有虚拟机，也没有云串流 —— 一个 <code>kestrel-next.exe</code> 直接在你的电脑独显与 VR 头显上原生运行。

<br><br>

<img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows%2010%20%C2%B7%2011-native-0078D4?style=flat-square&logo=windows11&logoColor=white">
<img alt="Direct3D 12" src="https://img.shields.io/badge/Direct3D%2012-shader%20model%206.6-107C10?style=flat-square">
<img alt="AMD Radeon RX 6000, 7000 and 9000" src="https://img.shields.io/badge/AMD%20Radeon-RX%206000%20%C2%B7%207000%20%C2%B7%209000-ED1C24?style=flat-square&logo=amd&logoColor=white">
<img alt="NVIDIA GeForce RTX 20 to 50" src="https://img.shields.io/badge/NVIDIA%20RTX-20%20%C2%B7%2030%20%C2%B7%2040%20%C2%B7%2050%20series-76B900?style=flat-square&logo=nvidia&logoColor=white">
<img alt="100% Offline" src="https://img.shields.io/badge/离线运行-100%25%20offline-2EA043?style=flat-square">
<img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-A42E2B?style=flat-square">
<a href="https://github.com/niansi12580/kestrel-next/releases/latest"><img alt="Download Latest Release" src="https://img.shields.io/badge/下载整合包-latest%20release-2EA043?style=flat-square"></a>

<br><br>
<b><a href="#三步开玩">三步开玩</a></b> ·
<a href="#核心亮点">核心亮点</a> ·
<a href="#配置要求">配置要求</a> ·
<a href="#快捷键与键位">快捷键与键位</a> ·
<a href="#vr-模式上手">VR 模式</a> ·
<a href="#常见问题">常见问题</a>

</div>

<br>

> [!NOTE]
> **纯净开源声明**：本项目基于 `GPL-3.0-or-later` 开源，**不包含任何游戏本体文件、固件密钥或受版权保护的资源**。你需要自备合法拥有的游戏文件；程序全程离线运行，且绝不会修改你的游戏目录。

---

## 三步开玩

1. **下载解压**：前往 [**Releases 页面**](../../releases/latest) 下载最新的 `Kestrel-Next-v*-win64.zip`，解压到固态硬盘（SSD）任意文件夹。
2. **双击启动**：双击 **`start-kestrel-next.cmd`**，首次运行会弹出文件夹选择框，选中你的游戏目录即可一键进入（之后会自动记住路径）：
   - 想要 **一键硬件与环境体检**：双击 **`doctor-kestrel-next.cmd`**
   - 想要 **戴头显玩 6DoF VR 模式**：先开 Virtual Desktop / Quest Link / SteamVR，再双击 **`start-kestrel-next-vr.cmd`**
   - 首次启动默认使用英文。按 **F10 → Picture → Language** 选择 **简体中文**，菜单和性能面板会立即切换，下次启动仍保留你的选择。
3. **游戏内实时调节**：进游戏后随时按 **`F10`** 打开设置菜单（帧率上限、超分、帧生成、光追、FOV、画质预设），按 **`F9`** 查看帧率与显存监控。

**一个入口，一份进度。** 正常启动后按 **F10 → 作弊** 即可使用单机工具。每次启动默认全关。第一次使用会先将当前已落盘的存档备份到 `save-backups/`，校验通过才生效。只浏览菜单不会备份。确认修改训练数据前会另做一次备份。[单机工具、旧存档迁移与恢复](STORY.zh-CN.md)

**0.30.2 更新**：在 **F10 → 引擎画质** 里点击或拖动滑条，松开确认，右键或 Esc 取消；点「还原」可重新跟随游戏原值。77 项参数保留具体档位和生效时间，分类和预设用分段选择。

本版还针对高速开车时 FSR 3.1 插帧的车尾模糊和车影闪烁、上妆后脸部发黑、自动修车打断车内看手机做了修正。原生 Windows 桌面模式为 RX 7000 增加定向绘制同步，并默认记录 GPU 故障位置供排查。无需清空着色器缓存。

**常用操作**：打开 **F10 → 作弊 → 角色 → 训练与上限** 调整当前主角的三项训练。短按 **F5** 可独立调节双扳机压力，驾驶时按 **G** 鸣笛。[夜视与视频播放选项](STORY.zh-CN.md#夜视与画面恢复)

---

## 核心亮点

| 特性 | 实际游玩体验 |
| :--- | :--- |
| **解锁 30 帧上限** | 支持 **`60 / 120 / 不限帧率`** 高刷运行；4K 超分下原生可达 `30 ~ 58 FPS`，开启 2x 帧生成可达 **`65 ~ 90+ FPS`**。 |
| **省内存、不爆 8G 显存** | 游戏运行实测仅占 **`5.1 ~ 6.6 GB` 内存**，**16 GB 内存电脑**无需担心爆内存；内置 **8 GB 显卡自动显存保护**，长时间跑图不掉帧。 |
| **A 卡 / N 卡全满血** | 开箱内置 **AMD FSR 4.1.2 / 3.1.6**、**NVIDIA DLSS 4.5**、**Intel XeSS**、帧生成（含高速行车防鬼影）及 **Reflex / Anti-Lag 2** 低延迟。 |
| **光追与间接光照** | 关闭光追时根据场景估算背光面和反射的光照。若启动时已关闭光追，重新开启后请重启游戏。要对比关闭补光的效果，启动前同时设置 `KN_AMBIENT=0` 和 `KN_AMBIENT_SPECULAR=0`。 |
| **真正顺手的 PC 键鼠** | **1:1 零延迟鼠标视角**、**大地图鼠标拖拽平移与滚轮缩放**、**狙击镜滚轮变倍**、**真第一人称驾驶舱视角**、四档独立 FOV（80°–120°），屏幕按键图标自动在键鼠与手柄间切换。 |
| **`F10` 画质工作台 & 一键体检** | 支持鼠标悬浮、点击、拖动和滚轮操作：提供 **4 档一键引擎画质预设**（主机原版 / 高帧优先 / 均衡高画质 / 极致拉满），按分类解锁 **77 项底层画质参数**（阴影、体积雾、水面、视距）及实时**人群/车流密度**与**去景深开关**；自带 `doctor` 一键电脑体检。 |
| **原生 OpenXR 6DoF VR** | 支持 **Quest 2 / 3 / Pro**、**Pico 4 / Ultra**、**SteamVR** 头显：提供第一人称**体感双手骨骼追踪**、**右手柄独立举枪瞄准**（头看左边、手朝右开枪）与 **3D 悬浮透明 HUD**；平时玩 2D 模式完全零开销。 |

---

## 配置要求

| 项目 | 最低配置（1080p 流畅游玩） | 推荐配置（2K / 4K 高画质或 VR） |
| :--- | :--- | :--- |
| **操作系统** | Windows 10（20H1+）或 Windows 11 64 位 | Windows 11 64 位最新版 |
| **显卡 (GPU)** | 支持 DX12 SM 6.6 + 网格着色器：RTX 2060 / RX 6600 或更高 | RTX 4070 / RX 7800 XT / RX 7900 XTX / RX 9070 XT 或更高 |
| **显存 (VRAM)** | **8 GB**（自动开启显存保护；6 GB 可加 `-SeriesS` 参数） | **12 GB 及以上** |
| **处理器 (CPU)** | 支持 AVX2 的 6 核处理器（Intel 10 代 / 锐龙 3000 及以上） | 8 核及以上（锐龙 X3D / Zen 4·5 双 CCD / Intel 13·14 代自动优化） |
| **内存 (RAM)** | **16 GB**（开启系统自动管理虚拟内存） | **32 GB** 双通道内存 |
| **硬盘** | **固态硬盘 (SSD)**（预留约 4 GB 管线缓存空间） | NVMe 固态硬盘 |

---

## 快捷键与键位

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

---

## VR 模式上手

1. 先在电脑上启动你的头显串流或运行时（**Virtual Desktop (VDXR)**、**Quest Link** 或 **SteamVR**）。
2. 双击 **`start-kestrel-next-vr.cmd`**（或命令行运行 `.\start-kestrel-next.ps1 -Vr -VrStereo hybrid` 开启混合真双目立体模式）。
3. 戴上头显进入游戏后：
   - 按 **`F11`** 重置正前方视角与身高；按 **`V`** 切换到第一人称即可激活 **6DoF 体感双手与右手柄独立举枪瞄准**。
   - 按 **`F10`** 可随时开关 `VR 显示模式（沉浸 6DoF / 3D 巨幕）`、`VR 悬浮 3D 界面`、`VR 头部视角追踪` 与 `VR 体感双手`。

---

## 常见问题

<details>
<summary><b>游戏打不开或闪退怎么办？</b></summary>

双击 `doctor-kestrel-next.cmd`，按报告提示排查。若问题仍在，[提交反馈](https://github.com/niansi12580/kestrel-next/issues/new)时附上显卡型号、驱动版本和复现步骤。

</details>

<details>
<summary><b>升级时要保留哪些文件？</b></summary>

退出游戏，备份并保留 `data/`（存档和设置）、`save-backups/`、`cache/`、`game_dir.txt` 以及自定义的 `controls.ini` 和 `bindings.ini`。压缩包内含默认的 `controls.ini`，升级时别覆盖自己的键位。

</details>

<details>
<summary><b>每次启动都要重新编译管线吗？</b></summary>

不用。进度条里的「缓存复用」不算重新编译。更换显卡、更新驱动或着色器后，可能需要重编部分管线。

</details>

<details>
<summary><b>帧率低或画面卡顿怎么办？</b></summary>

帧率低时，试试 **F10 → 引擎画质 → 高帧优先**。如果开帧生成后才卡顿，关掉它再跑同一路段对比。

</details>

<details>
<summary><b>怎么在游戏里保留中文输入法？</b></summary>

在解压目录打开 PowerShell，运行 `.\start-kestrel-next.cmd -KeepIme`。仅本次启动生效。

</details>

[查看更新记录](https://github.com/niansi12580/kestrel-next/releases)

---

## 开源协议与致谢

本项目基于 **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** 协议开源，详见 [LICENSE](LICENSE)。

致谢开源社区的 clean-room 研究与 GPLv3 基础贡献（包括 `larp`、`larp-amd`、`Darner` 及 `larp-vr`）。

N 卡路径参考了 [VODKA v0.7.0](https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d)。改动、署名、NVIDIA® DLSS、NGX 和 NVIDIA Reflex 运行库的独立许可见[第三方声明](THIRD-PARTY-NOTICES.md)。
