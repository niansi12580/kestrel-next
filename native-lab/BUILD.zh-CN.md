# Native Lab · 本机重建与验证

本目录是 Kestrel-Next v0.30.2 的独立实验，不改稳定版工作区、默认入口或版本号。
给玩家的说明见 [README.zh-CN.md](README.zh-CN.md)。本地测试不需要 GitHub 写入权限。以下所有命令在 Windows x64 上执行，不涉及联机、自动游玩或对外发布。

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

本机验证的是 RX 7900 XTX，使用 AMD 包。RDNA2 对应 `--rdna2` 和配置 `amd-rdna2`，NVIDIA 对应 `--other` 和配置 `nvidia`；这里只说明参数对应，并非跨卡验收。不要跨卡复制编译缓存。包必须由玩家本机已有数据生成，不放进源码仓库。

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

开放后不要重新 stage 或在当前目录迭代覆盖。重新构建导致镜像生成器变化时应在独立目录验证生成镜像逐字节相同，不能放宽散列检查；优先使用全新实验目录。驱动升级后只用 06 补编。日用回退不需要移动或覆盖任何文件。

## 读日志

```powershell
python -B -X utf8 "$Src\observe.py" --lab $Lab
python -I -B -X utf8 "$Lab\Report.py"
```

第一条只读，能捕获 A 进程退出前尚未写回文件名的运行中记录。第二条只在实验目录写聚合表与逐窗口 CSV。只比较相同帧生成策略、相同内部像素、光照与路线相近的有效记录。A 的帧生成输出日志与提交窗口不是同步产生；B 的输出是提交到窗口的画面数，不是显示器实际扫描率。等待时长可跨线程重叠，不能从帧时直接扣减；队列提交也不是绘制调用数。出现驱动故障或样本不足时只定位问题，不计算胜负。
