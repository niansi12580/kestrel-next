# Windows Native · v0.40.0 构建与验证

玩家入口见[项目首页](../README.zh-CN.md)。正式包默认 Windows Native，经典版入口独立保留。下方的 A/B、Parity 是历史对照和离屏验收工具，不是给玩家打包的目录。

## 正式构建

在 Windows x64 上安装 MSVC、Windows SDK（含 x64 DXC）、Python 3.11+、PowerShell 7.2+ 和 Rust 1.98.1。按[完整命令](BUILD.md)准备依赖。在仓库外新建 `$Build` 和 `$Build\tmp`，将下文指定的上游源码包放到 `$Build\tmp\Darner-source.zip`。工作区不要和 A/B、Parity、玩家配置或游戏目录混用。在本目录运行：

```powershell
pwsh -NoProfile -File .\Build-Backend.ps1 -Build $Build -WindowsRelease -Kind pack
pwsh -NoProfile -File .\Build-Backend.ps1 -Build $Build -WindowsRelease -Kind native
python -B -X utf8 test_lab.py -v
python -B -X utf8 -m unittest port.test_windows
foreach ($ps in 'powershell.exe','pwsh.exe') {
    $scratch = Join-Path $Build ("tmp\keys-" + [guid]::NewGuid().ToString('N'))
    & $ps -NoProfile -File ..\scripts\test-native-input-profile.ps1 -OutputDirectory $scratch
    if ($LASTEXITCODE) { throw "Keyboard profile test failed: $ps" }
}
# $Classic 是本次从源码编出的经典版，$Previous 是下文指定的 v0.30.2 官方 ZIP。
python -B -X utf8 -m port.distribute $Build $Classic $Previous "$Build\distribution"
```

- 每条命令都需成功后再继续。发行包只从固定哈希的旧版压缩包取未改变的可分发组件和经典版替换着色器。程序、面板、脚本、默认键位、声明均来自固定源码和本次构建。打包不读取玩家目录。
- 同版本键鼠修订由 `port/kbm.py` 接入 Windows 发行覆盖层。离屏测试包含原生右摇杆自动识别、滚轮交还、驾驶组合、F5 调压和 F10 三语言控制页。只打包 `native/defaults/` 模板。另取一份已准备好的首版测试副本，覆盖解压后运行 `-PrepareOnly`：核对 `reusing both`、`Kestrel keyboard v1`，检查改键不被覆盖，第二次启动不重复导入。
- 另建测试目录，执行 `-WindowsRelease -Kind test-compile`，再运行 `python -B -X utf8 -m port.verify $TestBuild $Lab --windows-release --cycles 3`。这里的 `$Lab` 是已隔离的旧 A/B 实验目录。若在同一个目录验收，发布前务必再用 `-WindowsRelease -Kind native` 恢复发行覆盖层。
- 在新的解压目录对普通和 VR 两个入口分别执行 `-DryRun` 和 `-PrepareOnly`，复查二次准备缓存命中。VR 的预检不启动 OpenXR 会话。没有经典版管线描述表时先预编译计算管线，其余绘制状态在游玩时由 Native 记录。不能分发生成的游戏程序、渲染包、管线、日志或个人进度。

## 新增：本机单机工具和 OpenXR 验收

`-Parity` 只在独立目录里构建 `0.40.0-native.2`。不传此开关时仍构建之前的 Native A/B 实验。请先按下文准备原始源码包、工具链和离线依赖（含经典版锁定的 OpenXR 依赖）。在本目录执行，`$Parity` 是新的私有构建目录，`$Lab` 是已通过检查的旧 Native A/B 目录；不要把日用文件夹当作 `$Lab`。

```powershell
pwsh -NoProfile -File .\Build-Backend.ps1 -Build $Parity -Parity -Kind test-compile
python -B -X utf8 -m port.verify $Parity $Lab --cycles 3
pwsh -NoProfile -File .\Build-Backend.ps1 -Build $Parity -Parity -Kind native
# $ClassicZip 为经过 SHA-256 校验的 v0.30.2 Windows 包；$Kit 必须不存在。
$Kit=Join-Path $Parity 'tmp\kit-review'
python -B -X utf8 -m port.local stage $Lab $Kit --build $Parity --stable $ClassicZip
& "$Kit\00-Check.cmd" -DryRun
python -B -X utf8 -m port.local verify $Lab $Kit
```

- `port/verify.py` 只运行明确列出的测试。GPU 路径使用隐藏窗口、D3D12 回读和进程内的模拟 OpenXR 运行时；不会启动头显软件、改默认运行时、启动游戏或向真实手柄发送测试震动。单机、训练、存档回读用临时副本，不会写入旧实验存档。每批结果在 `checks/parity-*/summary.json`，这里的计数包含不同参数及重复回归，不代表独立功能数。
- 可选的同版本 Agility GPU 测试：将已核验的 D3D12Core.dll 和 d3d12SDKLayers.dll（620）放到测试 exe 旁的 D3D12 目录，测试编译时在单独的 PowerShell 窗口设置 `KNT_TEST_AGILITY=1`。没有 Windows 图形调试组件时，验证仍检查像素与设备移除原因，报告会将 GPU 调试层标为未启用。
- `port/local.py` 不制作发行包。它只接受本机已验证的 AMD 实验目录、固定上游版本及经典版工具包。检查成功后将私有目录放到最终路径，再执行 `pwsh -NoProfile -File "$Final\Run-Parity.ps1" -Mode Prepare` 和 `00-Check.cmd -DryRun`。管线就绪标记与程序绝对路径相关，不能以复制缓存代替实际检查。
- 桌面版和 VR 分别使用 data 与 vr-data，两套键位和设置也分开；同一套只读渲染资源、可重建缓存和单实例锁。启动、回退与真机验收见 [本机说明](port/README.zh-CN.md)。不能把本机生成的程序、render.pack、私有进度、日志或整个目录用于发布。

## 代码来源

- 控制组：Kestrel-Next v0.30.2，Git 基线 `c4f116cca33b4893a7656c6cd070b3a1814cb147`。控制程序和发行 ZIP 的 SHA-256 见 `stage.py`。
- Native：Darner [v2026.12.26.01](https://git.gtahub.st/TrustNo1/Darner/releases/tag/v2026.12.26.01)，Git `152ae6a23800b91e039241df7e32b7eddcfc1a79`。其 Windows 程序和 PC 渲染器基于 CoinTosser 的 Hustler，另含 CNF / LarpCity 等项目的工作；许可为 GPL-3.0-or-later。见上游 [NOTICE](https://git.gtahub.st/TrustNo1/Darner/src/tag/v2026.12.26.01/NOTICE.md)、LICENSE、CREDITS、第三方声明。
- [源码归档](https://git.gtahub.st/TrustNo1/Darner/archive/v2026.12.26.01.zip) SHA-256：`dfd050240dc9271c846865db71269375d1160a9e9580cdf9624ddee84dce55ee`。仅接受这个归档；重新打包即使是同名版本也应先复核。不要对另一个上游版本盲套覆盖层。
- Kestrel 的新增部分：工作区隔离，菜单与鹰图标、鼠标滑条、多厂商预检、独立缓存就绪检查、平衡档像素对齐、实时计数和对照报告。代码变更由 `integrate.py` 和 `design.py` 固定到唯一锚点，清单在构建目录的 `overlay-manifest.json`。
- 此处的 Native 是 Windows 直接装载本机生成的程序并使用 Darner 的运行库与 D3D12 后端。不是取得游戏源码后重编，也不是仅换一个 EXE。没有把 v0.30.2 的全部单机工具、手势、图片和 VR 路径平移到 B。

## 准备

使用新建的独立构建目录和以 `Kestrel-Native-` 开头的独立实验目录；不要把它们放进源代码目录、日用目录、玩家的资源目录或它们的子目录。先退出游戏。需要 Python 3.11+、PowerShell 7.2+、Windows PowerShell 5.1、MSVC x64、Windows SDK（默认 10.0.26100.0，可用 `-Dxc` 指定 SDK 的 x64 dxc.exe）、Rust 1.98.1 x86_64-pc-windows-msvc 和对应锁文件的本地 Cargo 依赖。启用 x86-64-v3。预留足够的驱动缓存空间。

在 Kestrel 源目录执行，先设置四个绝对路径：

- `$Build`：内有 `tmp\Darner-source.zip` 的私有构建目录。
- `$Lab`：全新实验目录，不复用已经交给玩家的实验。
- `$Daily`：v0.30.2 日用根目录，仅用作只读来源。已有相同版本玩家文件及管线描述清单。当前预设要求日用配置已经是 3840×2160、FSR 平衡、RT 开；不匹配时脚本会停止，不应为此改动日用目录。
- `$Stable`：已验证的 v0.30.2 Windows ZIP，不从日用目录重新打包。

每行执行后检查退出码。构建工具只使用锁定的 Cargo 依赖和本地归档。空的 Cargo 缓存可在单独的准备阶段对已复核的两个工作区执行 `cargo +1.98.1 fetch --locked --target x86_64-pc-windows-msvc`。不要同时操作同一构建目录。

```powershell
$Src = (Resolve-Path .\native-lab).Path
$Target = 'x86_64-pc-windows-msvc'
python -B -X utf8 "$Src\test_lab.py" -v
python -B -X utf8 "$Src\integrate.py" "$Build\tmp\Darner-source.zip" "$Build\upstream"
foreach ($kind in 'pack','verify','probe','menu','native') {
    pwsh -NoProfile -File "$Src\Build-Backend.ps1" -Build $Build -Kind $kind
    if ($LASTEXITCODE) { throw "failed: $kind" }
}
```

`probe` 仅运行 Kestrel 的单元测试。菜单测试用临时配置与离屏光栅，检查 720p、2160p 下滑条可点、按下不写文件、缩放后旧点击失效、松开生效、关闭取消，以及被对比参数锁定的选项不可拖动。它结束后恢复不带测试探针的覆盖层。测试图片不属于玩家样本。

## 建立 A/B

本机验证的是 RX 7900 XTX，使用 AMD 包。RDNA2 对应 `--rdna2` 和配置 `amd-rdna2`，NVIDIA 使用默认目标（不加厂商参数，不是 `--other`）和配置 `nvidia`；这里只说明参数对应，并非跨卡验收。不要跨卡复制编译缓存。包必须由玩家本机已有数据生成，不放进源码仓库。

```powershell
$Game = (Get-Content -LiteralPath "$Daily\game_dir.txt" -Raw -Encoding utf8).Trim()
if (Test-Path -LiteralPath $Lab) { throw 'Use a fresh lab directory' }
[void][IO.Directory]::CreateDirectory("$Lab\B-Native\native")
& "$Build\pack-build\$Target\release\make-pack.exe" $Game "$Lab\B-Native\native\render.pack" --amd --threads 6 --check
if ($LASTEXITCODE) { throw 'Check the pack and SDK validator' }
python -B -X utf8 "$Src\stage.py" --lab $Lab --daily $Daily --stable $Stable --profile amd --adapter 'AMD Radeon RX 7900 XTX'
if ($LASTEXITCODE) { throw 'Seed failed' }
```

检查验证器拒绝数为零，以及本机清单引用的着色器阶段缺失数为零。可选：用本地控制缓存预热 A，不做硬链接。清洁的终端里运行（不要继承游戏变量）；如果主机签名或翻译器清单不匹配，跳过这一步并单独标注冷启动。

```powershell
$env:CARGO_TARGET_DIR = "$Build\cache-helper"
cargo +1.98.1 build --locked --offline -p kn-shader --example kn_lab_keys
if ($LASTEXITCODE) { throw 'Key helper build failed' }
& "$Build\cache-helper\debug\examples\kn_lab_keys.exe" "$Lab\A-Control\cache" amd | Set-Content -Encoding ascii "$Build\tmp\shader-keys.txt"
if ($LASTEXITCODE) { throw 'Control manifest mismatch' }
python -B -X utf8 "$Src\seed_control.py" --lab $Lab --daily $Daily --keys "$Build\tmp\shader-keys.txt"
```

## 生成、预检、预编译

```powershell
foreach ($op in 'make','check','prepare','check') {
    python -B -X utf8 "$Src\prepare_local.py" --lab $Lab --build $Build $op
    if ($LASTEXITCODE) { throw "Native step failed: $op" }
}
python -B -X utf8 "$Src\publish_kit.py" --lab $Lab --build $Build stage
if ($LASTEXITCODE) { throw 'Staging failed' }
foreach ($id in '00','01','02','03','04','05','06') {
    $cmd = @(Get-ChildItem -LiteralPath $Lab -Filter "$id-*.cmd")
    if ($cmd.Count -ne 1) { throw "Missing or duplicate entry: $id" }
    & $cmd[0].FullName -DryRun
    if ($LASTEXITCODE) { throw "Check failed: $id" }
}
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$Lab\Run-Lab.ps1" -Side B -Mode Prepare -FG off
if ($LASTEXITCODE) { throw 'Warm cache check failed' }
python -B -X utf8 "$Src\accept.py" --lab $Lab --build $Build --daily $Daily
```

先检查日志中的 `title_started=false`、`ready=true`、A 的 `execute=false` 和预编译零失败/零丢失。缓存命中时第二次准备会立即返回。日志和实验存档一律保留在各自目录，不把测试脚本指向日用目录。检查通过后才能开放手动试跑：

```powershell
python -B -X utf8 "$Src\accept.py" --lab $Lab --build $Build --daily $Daily --open-for-player
```

开放后不要重新 stage 或手动覆盖文件。重新构建导致镜像生成器变化时应在独立目录验证生成镜像逐字节相同，不能放宽散列检查；优先使用全新实验目录。驱动升级后只用 06 补编。日用回退不需要移动或覆盖任何文件。

## Native 低延迟选项（vendor-v1）

- 渲染设备建好后按其 DXGI 适配器的 PCI 厂商选择界面。Radeon 的常用页使用 `antilag2`（默认开，可直接开关，重置恢复默认）。专家模式在它下面显示只读的 NVIDIA Reflex，「仅限 N 卡」不会覆盖已有选项。NVIDIA 继续使用原来的 `reflex`（off/on/boost），N 卡配置不再由启动器强制设为 off。XeLL 仍归 XeSS 帧生成管理，仅报告状态；这里没有增加 Intel 实验包或绕过启动预检。
- [AMD DX12 SDK](https://github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK/blob/390aa4a8c8655d0ae6e90079db2c85e103a96da3/ffx_antilag2_dx12.h)：使用本次设备已经加载的驱动。初始化关闭；仅切换时发模式结构，游戏读取输入前每次更新发一次空参数调用，maxFPS=0。Native FSR 使用 NO_SWAP_CHAIN，主渲染提交结束时发送一次结束标记，再按实际交给 DXGI 的画面区分真实帧和中间帧，包含菜单及重置回退。驱动拒绝时回到普通输入；不与 XeLL 同时等待。不装驱动、不改 Adrenalin 配置。
- 启动预检的 `al2_available` 只说明可用。实机日志 `KN_NATIVE_AL2_SAMPLE` 的 `input_ticks` 是成功更新次数，`render_end/real/generated` 为启用时插帧路径实际提交和呈现标记的累计数；直接模式这些标记应为 0。关闭后不再计数。F9 详细档显示已生效状态。更新调用耗时 `update_us` 不是鼠标到屏幕的端到端延迟。不要把交接前后的帧率直接作对照，先核对是否使用同一个延迟策略。
- 硬件测试需在独立进程、空数据目录下运行，使用本机 FSR 3.1.6，且不要同时运行游戏。分别运行忽略列表中的 `kn_amd_direct_presents`、`kn_amd_interpolated_presents`、`kn_amd_transitions`、`kn_amd_f9_actual_not_requested`。仅测试构建加 `--menu-test` 后单独运行 `kn_amd_menu_roundtrip` 和 `kn_nv_menu_no_lock`，后者不要设置 DARNER_REFLEX；NVIDIA/Intel 模拟菜单不代表有对应硬件实测。
- 本地 shade1 升级使用 `hotfix.py --lab $Lab --build $Build --label latency1 --flag vendor-v1`，校验已构建的模块和启动脚本中唯一的条件修改，失败恢复原六个文件。同一命令加 `--restore` 退回 shade1，不回写存档。回退更旧渲染包前先还原本轮。

## Native 路面与帧生成配套修正（本地 AMD 实验目录）

- 01 和 03 共用 `leaf-road-v1`。只有间接光历史失效且材质是树叶时才从邻居取历史；一般路面用当前帧平滑。不关光追、不改光照强度。见 [Darner #1252](https://git.gtahub.st/TrustNo1/Darner/issues/1252#issuecomment-1221688) 和 [#1280](https://git.gtahub.st/TrustNo1/Darner/issues/1280#issuecomment-1224732)。
- 只有 01 使用 `warp-v1`：根据半帧运动矢量估计缺失的屏幕边缘，在车辆分支前按方向渐变至无 HUD 的真实画面。对高速车尾另验车身模板、前后画面和可见路面纹理，保护移动标线。只写中间帧；不改 AMD SDK。参考 [FSR 边缘问题](https://github.com/ForthtuN/vodka-cont-fortun/commit/c158ad3cb5b36e077af74473e9fcb2b30170241b)。
- 已用本机源数据离线构建的候选包在独立的 `$Trial\B-Native\native`。先用 `shade_pack.py` 生成 `$Trial\test`，只采用计算程序 `34fb51b8a0312e82`，拒绝绑定差异。与旧包进行真实显卡测试：`KN_LAB_PREVIOUS_PACK` 指向旧包，`HUSTLER_TEST_PACK` 指向候选包。分别运行忽略列表中的 `kn_uncovered_road_and_foliage`、`kn_edge_real_fsr_road`、`kn_rear_full_grid_reprojection` 和整包校验。离屏合成回读不是实机游戏结论。
- `shade_install.py --lab $Lab --build $Build --temp $Trial --label shade1` 最后一个参数依次为 `stage`、`install`，每步成功后再继续。仅限当前 rear2 基线和已测试的 7900 XTX。两份预检都必须没有启动游戏、准备就绪。恢复时使用同一命令加末参数 `restore`，仅依赖 `$Build\hotfix\shade1` 的原始文件和回执，不依赖临时包。成对更换后不可先执行旧的单 DLL 回退。
- 分别核对 `KN_NATIVE_SHADE`、`KN_NATIVE_EDGE`、`KN_NATIVE_HUD` 以及真实驾驶时的 `KN_NATIVE_CAR_SAMPLE`。日志的 `edge_changes` 是抽样点数，`observe.py` 则计有变化的抽样帧数；旧版本没有此字段。不要当成消除率。

## Native 窗口、菜单和插帧热修

- 窗口标题及鹰标在本进程创建窗口时设置。等待窗和主窗口都使用 Kestrel-Next，不重命名玩家的 EXE。测试 `kn_lab_only_our_window_keeps_its_name` 对两个不可见窗口发相同改名请求，只有主窗口保留品牌。另一个测试读回大小图标并检查复用。
- F9 循环鹰标数字、详细信息和关闭。F4 复用同一个精简档。F10 的目录和显示文字按语言选择；键位名称、配置文件和遥测协议不翻译。菜单测试用临时配置，增加 `DARNER_PC_CONTROLS=darner` 可覆盖实际键鼠页。
- 01 的 4K FSR 2× 路径先分开场景和 HUD，插帧后再叠加界面；遇到合并帧时跳过插帧并重置历史。车身和道路修正在 fgcar 的临时副本上构建，只写入生成帧，不改稳定版着色器。限定当前已测 RDNA3、3.1.6 和受支持的输入布局；显存预算不足时跳过。03 不做该处理。自测使用合成画面，不计为玩家实测。
- chase-v2：按运动矢量回查前帧车身，转弯时以车身模板、深度和相对路面速度找回目标。用前后两帧的实景约束中间帧，分别检查车尾、保险杠及接地阴影；保留两张真实帧均支持的道路标线。仅在独立测试程序上运行两个车辆夹具和 4K 分层夹具。前两者含小图直行、转向、慢行、非车辆以及 2224×1248 → 3840×2160 的运动测试。
- runtime-zh-v1：在 UI 层翻译显卡状态、动态说明、工具和通知。保留驱动原始日志、状态码、用户方案名以及设置值。区分用户请求的开关和后端是否可用；依据实际渲染设备显示 AMD 原因，未确认厂商时使用通用提示。
- 已交付的实验目录只对同一主程序的渲染器补丁使用 `hotfix.py`。要求无游戏进程、取得实验锁、校验旧清单、保留回退文件、更新校验记录、完成两次不进游戏的预检并核对两套进度快照。单个回退标签只用一次。不要在游戏运行时手动替换 DLL。

```powershell
# 在完成重建与测试之后，使用新的唯一标签。回退时选用最后一次成功安装的标签，加 --restore。
python -B -X utf8 "$Src\hotfix.py" --lab $Lab --build $Build --label rear2 --flag chase-v2
```

启动预检中的 `KN_NATIVE_UI` / `KN_NATIVE_CAR build` 只代表模块版本。实机日志另查 `KN_NATIVE_WINDOW`（标题、大小图标）、`KN_NATIVE_HUD actual=post_fg` 和 `KN_NATIVE_CAR resolved=`。后者反映处理次数，不衡量实际画质。玩家目视核对 Alt+Tab、车尾边缘、车底阴影和小地图；若仍有重影，用 03 走同一路线区分真实帧和插帧。

## 读日志

KN_NATIVE_CAR_SAMPLE 每约 120 次有效处理尝试一次异步采样。每 8×8 位置取一个采样点，读取已经完成的 64 字节计数，不保存玩家画面，不额外等待显卡。stencil / body / seed 是画面下部搜索区内有效模板、车身候选与种子数；covered 是车身覆盖；car_px / road_px 为渲染像素位移，负值表示无有效估计。rear / shade / fixed_rear / fixed_shade 和 paint_kept 分别是合格区域和本次修正、保护的采样点数量。observe.py 中 car_samples 的汇总是出现相应现象的采样帧数，不是总帧数或拖影消除率。菜单、步行、未检测到车辆或图像本来正确时出现零值是正常的。

```powershell
python -B -X utf8 "$Src\observe.py" --lab $Lab
python -I -B -X utf8 "$Lab\Report.py"
```

第一条只读，能捕获 A 进程退出前尚未写回文件名的运行中记录。第二条只在实验目录写聚合表与逐窗口 CSV。只比较相同帧生成策略、相同内部像素、光照与路线相近的有效记录。A 的帧生成输出日志与提交窗口不是同步产生；B 的输出是提交到窗口的画面数，不是显示器实际扫描率。等待时长可跨线程重叠，不能从帧时直接扣减；队列提交也不是绘制调用数。出现驱动故障或样本不足时只定位问题，不计算胜负。
