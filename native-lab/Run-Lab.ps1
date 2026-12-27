# Kestrel-Next 0.40.0 Native Lab | local-only experiment | GPL-3.0-or-later
# No .ini files in an installed game, per-user profiles or system-wide policies are modified.
[CmdletBinding()]
param(
    [ValidateSet('A','B')][string]$Side='B',
    [ValidateSet('off','2x')][string]$FG='off',
    [ValidateSet('Check','Play','Prepare')][string]$Mode='Check',
    [switch]$DryRun
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version 2.0
if ($DryRun) {$Mode='Check'}
$Root=$PSScriptRoot
$Words=[Text.UTF8Encoding]::new($false)
$Session=Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$Label=if($Side -eq 'A'){'A-Control'}else{'B-Native'}
$Here=Join-Path $Root $Label
$Bin=Join-Path $Here 'native'
$Busy=$null
$Info=$null
$Marker=$null
$RunLog=$null
$Failed=$null
$Code=1

function Verify-Local([string]$Target,[switch]$Dir) {
    if($Target -cne [IO.Path]::GetFullPath($Target) -or !$Target.StartsWith($Root+'\',[StringComparison]::OrdinalIgnoreCase)) { throw "Path outside lab: $Target" }
    $p=Get-Item -Force -LiteralPath $Target
    if (($p -is [IO.DirectoryInfo]) -ne [bool]$Dir){throw "Wrong path type: $Target"}
    while ($null -ne $p) {
        if ($p.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Link not allowed in this lab: $($p.FullName)" }
        if ($p -is [IO.DirectoryInfo]){$p=$p.Parent}else{$p=$p.Directory}
    }
}

function Digest([string]$Path) {
    $sha=[Security.Cryptography.SHA256]::Create()
    $reader=[IO.File]::OpenRead($Path)
    try {return [BitConverter]::ToString($sha.ComputeHash($reader)).Replace('-','').ToLowerInvariant()}
    finally {$reader.Dispose();$sha.Dispose()}
}

function Read-Local([string]$File) {
    Verify-Local $File
    return [IO.File]::ReadAllText($File) | ConvertFrom-Json
}

function Check-Hash([string]$File,[string]$Want) {
    Verify-Local $File
    if ((Digest $File) -ne $Want) {throw "文件已变化，未启动 / file changed: $File"}
}

function App-Active {
    # The structurally independent A dry-run never starts the game or opens the B cache.
    $names=@('kestrel-next','darner','game_scarlett_master')
    if ($Mode -ne 'Check' -or $Side -ne 'A') {$names+='Kestrel-Native'}
    return @(Get-Process -Name $names -ErrorAction SilentlyContinue).Count -gt 0
}

function Write-State {
    $tmp="$Marker.new"
    if([IO.File]::Exists($tmp)){throw "run record already exists"}
    [IO.File]::WriteAllText($tmp,($Info | ConvertTo-Json -Depth 6),$Words)
    if([IO.File]::Exists($Marker)){[IO.File]::Replace($tmp,$Marker,[NullString]::Value)}else{[IO.File]::Move($tmp,$Marker)}
}

function Start-B([string]$Step,[string]$File) {
    $env:KN_NATIVE_LAB=$Step
    $env:DARNER_LOG_FILE=$File
    if($Step -eq 'prepare'){$env:DARNER_PC_RENDER_COMPILE='5'}else{$env:DARNER_PC_RENDER_COMPILE=$null}
    $env:DARNER_D3D12_DRED=if($Step -eq 'play'){'1'}else{'0'}
    $process=[Diagnostics.Process]::new()
    $si=$process.StartInfo
    $si.FileName="$Bin\Kestrel-Native.exe"
    $si.WorkingDirectory=$Bin
    $si.UseShellExecute=$false
    $si.CreateNoWindow=$true
    $si.RedirectStandardError=$true
    $si.RedirectStandardOutput=$true
    $si.StandardErrorEncoding=[Text.Encoding]::UTF8
    try {
        if(!$process.Start()){throw "Native 未启动。"}
        $stdout=$process.StandardOutput.ReadToEndAsync()
        $stderr=$process.StandardError.ReadToEndAsync()
        if($Step -eq 'prepare'){
            try{$process.PriorityClass='BelowNormal'}catch{}
            while(!$process.WaitForExit(10000)){
                if(Test-Path -LiteralPath $File) {
                    $tail=Get-Content -LiteralPath $File -Encoding utf8 -Tail 10
                    $last=@($tail | Where-Object {$_ -match 'compiling before play:'} | Select-Object -Last 1)
                    if($last.Count -and $last[0] -match '(\d+) of (\d+) compiled.*?, (\d+) % of the work'){
                        Write-Host ("  {0}%  ·  {1} / {2} PSO" -f $Matches[3],$Matches[1],$Matches[2]) -ForegroundColor Cyan
                    }
                }
            }
        }
        $process.WaitForExit()
        $errText=$stderr.GetAwaiter().GetResult()
        $outText=$stdout.GetAwaiter().GetResult()
        if($process.ExitCode -ne 0){
            if($errText){[IO.File]::WriteAllText($File+'.stderr.txt',$errText,$Words)}
            if($outText){[IO.File]::WriteAllText($File+'.stdout.txt',$outText,$Words)}
            throw ("Native 返回 0x{0:X8}，请保留日志：{1}" -f $process.ExitCode,$File)
        }
        if(!(Test-Path -LiteralPath $File -PathType Leaf)){throw "Native 没有写出日志：$File"}
    } finally {$process.Dispose()}
}

try {
    Verify-Local $Here -Dir
    foreach($k in 'data','cache','logs','temp','data\7952987A','data\7952987A\saves','data\7952987A\storage') {
        Verify-Local (Join-Path $Here $k) -Dir
    }
    if($Mode -eq 'Prepare' -and $Side -ne 'B'){throw 'Only B supports separate preparation.'}
    if(App-Active){throw '游戏或管线预编译还在运行，请等它结束。没有关闭任何程序。'}
    if (Test-Path -LiteralPath "$Root\.running"){Verify-Local "$Root\.running"}
    $Busy=[IO.File]::Open("$Root\.running",'OpenOrCreate','ReadWrite','None')
    if(App-Active){throw 'Lab is busy.'}
    $Profile=Read-Local "$Root\profiles.json"
    if($Profile.version -ne '0.40.0-native.1' -or !$Profile.private_local_only){throw 'Not a Kestrel Native profile'}
    $Files=Read-Local "$Root\lab-files.json"
    if($Files.version -ne $Profile.version){throw 'Mixed lab versions'}
    foreach($item in $Files.hashes.PSObject.Properties) {
        if(!$item.Name.Contains('/') -or $item.Name.StartsWith($Label+'/',[StringComparison]::Ordinal)){
            Check-Hash (Join-Path $Root ($item.Name.Replace('/','\'))) $item.Value
        }
    }
    $Game=[IO.File]::ReadAllText("$Here\game_dir.txt").Trim()
    if(![IO.Path]::IsPathRooted($Game) -or !(Test-Path -LiteralPath "$Game\game_scarlett_master.exe" -PathType Leaf) -or
      (Digest "$Game\game_scarlett_master.exe") -ne $Profile.game_sha){throw '游戏源目录或版本变化，实验版没有启动。'}
    $Game=[IO.Path]::GetFullPath($Game)
    if((Get-PSDrive -Name $Root.Substring(0,1)).Free -lt 5GB){throw '测试盘可用空间小于 5 GB，已停止。'}
    $SavedFile="$Here\data\7952987A\settings.ini"
    Verify-Local $SavedFile
    $settingHash=Digest $SavedFile
    # A level-changing setting would invalidate a subsequent comparison. Do not change it behind the player's back.
    if($Mode -eq 'Play' -and (!(Test-Path -LiteralPath "$Root\.ready" -PathType Leaf) -or [IO.File]::ReadAllText("$Root\.ready").Trim() -ne (Digest "$Root\lab-files.json"))){throw '请先等准备和验收完成。'}
    $Lang=$Profile.language
    Get-ChildItem Env:|Where-Object {$_.Name -match '^(KN_|LARP_|KLAB_|DARNER_|HUSTLER_|RUST_LOG$|VICEHOOK_|KESTREL_|VICTORY_|PROBE_)'} |
        ForEach-Object {[Environment]::SetEnvironmentVariable($_.Name,$null,'Process')}
    $env:TMP=$env:TEMP="$Here\temp"
    $env:KLAB_FG=$FG
    Write-Host ''
    Write-Host '  KESTREL / NATIVE LAB    0.40.0-native.1' -ForegroundColor Cyan
    Write-Host "  $Label  ·  3840×2160 / FSR Balanced / RT ON / FG $FG" -ForegroundColor White
    Write-Host '  仅使用实验存档副本，日用进度不会跟随。F9 性能，F10 菜单。' -ForegroundColor DarkGray
    if($Mode -eq 'Play'){
        if(Test-Path -LiteralPath "$Root\.ready"){Verify-Local "$Root\.ready"}
        $RunLog="$Here\logs\play-$Session-$FG.log"
        $Info=[ordered]@{version=$Profile.version;side=$Side;fg=$FG;stamp=$Session;begin=(Get-Date).ToString('o');status='opening'
            settings=$settingHash;settingsChanged=$false;initialSettings=($settingHash -eq $Files.settings.$Side);output='3840x2160';rt=$true;scale='balanced';log='';exitCode=$null}
        $Marker="$Here\logs\session-$Session.json"
        if(Test-Path -LiteralPath $Marker){throw 'Run already exists'}
        Write-State
    }
    if($Side -eq 'A'){
        if(Test-Path -LiteralPath "$Here\bin\kestrel-next.update.exe"){throw 'A has a queued update. Keep v0.30.2 for comparisons.'}
        $opts=@('-NoLogo','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',"$Here\lab-control.ps1",
            '-Language',$Lang,'-SeriesX','-NoStoryTools','-Resolution','3840x2160','-Rt','on','-FsrVersion','3.1',
            '-FsrFgVersion','3.1','-PacingTrace','-SwapBuffers','3')
        $before=@(Get-ChildItem -LiteralPath "$Here\logs" -Filter 'play-*.log'|ForEach-Object {$_.Name})
        if($Mode -eq 'Check'){$opts+='-DryRun'}
        if($Info){$Info.status='running';Write-State}
        & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" @opts
        $rc=$LASTEXITCODE
        if($Mode -eq 'Play') {
            $last=Get-ChildItem -LiteralPath "$Here\logs" -Filter 'play-*.log'|Where-Object {$_.Name -notin $before}|Sort-Object LastWriteTime -Descending|Select-Object -First 1
            if ($last){$RunLog=$last.FullName;$Info.log=$last.Name}
        }
        if($rc -ne 0){throw "A 返回 $rc，日志在 $Here\logs。"}
        if($Mode -eq 'Check'){
            $f=Get-ChildItem -LiteralPath "$Here\logs" -Filter 'dryrun-*.log' | Sort-Object LastWriteTime -Descending|Select-Object -First 1
            $line=[IO.File]::ReadAllText($f.FullName)
            if($line -notmatch 'execute=false' -or $line -notmatch 'pacing_trace=true' -or $line -notmatch 'not executing' -or $line -notmatch 'version="0.30.2"'){throw 'Control dry run could not be confirmed.'}
            Write-Host '  A  0.30.2  ·  启动预检通过，未执行游戏。' -ForegroundColor Green
        }
    } else {
        Verify-Local $Bin -Dir
        $env:KN_NATIVE_PACK=$Profile.profile
        $env:DARNER_HOME=$Here
        $env:DARNER_GAME_DIR=$Game
        $env:DARNER_CACHE_DIR="$Here\cache"
        $env:DARNER_DATA_DIR="$Here\data"
        $env:DARNER_LOG='info'
        $env:DARNER_UPDATE_CHECK='0'
        $env:DARNER_NO_MODS='1'
        $env:DARNER_PROFILE='main'
        $env:DARNER_LANGUAGE=$Lang
        $env:DARNER_CONSOLE='series-x'
        $env:DARNER_PC_CONTROLS='darner'
        $env:DARNER_MNK='1'
        $env:DARNER_ADS_SENS='0.60'
        $env:DARNER_MNK_BINDINGS="$Here\bindings.ini"
        $env:DARNER_CONTROLS_INI="$Here\controls.ini"
        $env:DARNER_FSR_PATH="$Bin\fsr"
        $env:DARNER_DLSS_PATH="$Bin\dlss"
        $env:DARNER_FRAME_RATE='1000'
        $env:DARNER_FRAME_GENERATOR='fsr'
        $env:DARNER_FRAME_GENERATION=$FG
        $env:DARNER_UPSCALER='fsr'
        $env:DARNER_UPSCALER_SCALE='balanced'
        $env:DARNER_RESOLUTION='3840x2160'
        $env:DARNER_DISPLAY_MODE='borderless'
        $env:DARNER_MENU_RT='hardware'
        $env:DARNER_PC_RENDER_RAYS='1'
        $env:DARNER_PRELOAD_JOBS='5'
        $env:DARNER_PERF_OVERLAY='off'
        if($Profile.profile -ne 'nvidia'){$env:DARNER_REFLEX='off'}
        $CheckFile="$Here\logs\check-$Session-$FG.log"
        Start-B 'check' $CheckFile
        $line=[IO.File]::ReadAllText($CheckFile)
        if($line -notmatch 'KN_NATIVE_CHECK .*title_started=false' -or $line -match 'the game begins' -or
           !$line.Contains("programs=$($Profile.inventory.standard) pipelines=$($Profile.inventory.pipeline_rows)")){throw "Native 预检结果不完整：$CheckFile"}
        $Ready=$line.Contains('ready=true')
        Write-Host "  B  渲染器已通过预检，已识别 $($Profile.inventory.pipeline_rows) 条管线；缓存就绪：$Ready" -ForegroundColor Green
        if($Mode -eq 'Prepare' -or ($Mode -eq 'Play' -and !$Ready)){
            if(!$Ready){
                Write-Host '  首次使用或驱动有变化，正在补编缺少的管线。可关闭后下次续编。' -ForegroundColor Yellow
                $pre="$Here\logs\prepare-$Session.log"
                Start-B 'prepare' $pre
                $line=[IO.File]::ReadAllText($pre)
                if(!$line.Contains('KN_NATIVE_PREPARED ready=true') -or !$line.Contains('every pipeline is compiled')){throw "缓存还没准备完成：$pre"}
                Write-Host '  管线预编译完成。' -ForegroundColor Green
            }else{Write-Host '  驱动缓存已就绪，无需重编。' -ForegroundColor Green}
        }
        if($Mode -eq 'Play'){
            $Info.log=[IO.Path]::GetFileName($RunLog)
            $Info.status='running';Write-State
            Write-Host "  B  正在启动，日志：$RunLog" -ForegroundColor Cyan
            Start-B 'play' $RunLog
        }
    }
    $Code=0
} catch {
    $Failed="$($_.Exception.Message) [Run-Lab.ps1:$($_.InvocationInfo.ScriptLineNumber)]"
    Write-Host "  $Failed" -ForegroundColor Red
} finally {
    if ($null -ne $Busy) {
        try {
            if($null -ne $Info -and $null -ne $Marker) {
                $Info.status=if($Code -eq 0){'ended'}else{'failed'}
                $Info.exitCode=$Code
                $Info['end']=(Get-Date).ToString('o')
                $Info.settingsChanged=($settingHash -ne (Digest $SavedFile))
                Write-State
            }
        } finally {$Busy.Dispose()}
    }
}
exit $Code
