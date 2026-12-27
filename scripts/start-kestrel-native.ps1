#Requires -Version 5.1
# Called by start-kestrel-next.ps1. No install, admin request, network or
# implicit Classic launch. Only the local player supplies the title files.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InstallRoot,
    [Parameter(Mandatory)][System.Collections.IDictionary]$Options,
    [string]$InitialLanguage = 'en'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3.0
if ($MyInvocation.InvocationName -eq '.') { throw 'Use start-kestrel-next.cmd.' }
$Root = [IO.Path]::GetFullPath($InstallRoot).TrimEnd('\')
$Native = Join-Path $Root 'native'
$Bin = Join-Path $Native 'bin'
$Temp = Join-Path $Native 'temp'
$Logs = Join-Path $Native 'logs'
$Stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$Vr = [bool]($Options['Vr'] -or $Options['VrMode'] -or $Options['VrStereo'])
$Dry = [bool]$Options['DryRun']
$Story = !$Vr -and !$Options['NoStoryTools']
$Name = if ($Vr) { 'VR' } else { 'Desktop' }
$Conf = if ($Vr) { "$Native\vr-profile" } else { $Native }
$Data = if ($Vr) { "$Native\vr-data" } else { "$Native\data" }
$Title = "$Data\7952987A"
$Prepared = "$Native\prepared.json"
$Uv = [Text.UTF8Encoding]::new($false)
$Jobs = [Math]::Max(1, [Math]::Min(5, [Environment]::ProcessorCount - 1))
$Busy = $null
$OldEnv = @{}
$Local = @('Kestrel-Native.exe','render.pack','render.pipelines')
$Release = '0.40.0'

function Plain([string]$Path, [switch]$Directory) {
    $p = [IO.Path]::GetFullPath($Path)
    if ($p -ne $Root -and !$p.StartsWith($Root + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw "Not inside this installation: $p"
    }
    $node = Get-Item -LiteralPath $p -Force
    if (($node -is [IO.DirectoryInfo]) -ne [bool]$Directory) { throw "Unexpected file type: $p" }
    while ($null -ne $node) {
        if ($node.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Redirected local path: $p" }
        if ($node -is [IO.DirectoryInfo]) { $node = $node.Parent } else { $node = $node.Directory }
    }
}
function Folder([string]$Path) {
    if (!(Test-Path -LiteralPath $Path)) {
        Plain ([IO.Path]::GetDirectoryName($Path)) -Directory
        [void][IO.Directory]::CreateDirectory($Path)
    }
    Plain $Path -Directory
}
function Digest([string]$Path) {
    $h = [Security.Cryptography.SHA256]::Create()
    $f = [IO.File]::OpenRead($Path)
    try { [BitConverter]::ToString($h.ComputeHash($f)).Replace('-','').ToLowerInvariant() }
    finally { $f.Dispose(); $h.Dispose() }
}
function Read-Receipt([string]$Path) {
    Plain $Path
    if ((Get-Item -LiteralPath $Path -Force).Length -gt 1MB) { throw "Invalid manifest: $Path" }
    [IO.File]::ReadAllText($Path) | ConvertFrom-Json
}
function Require-Idle {
    if (Get-Process -Name Kestrel-Native,kestrel-next,game_scarlett_master,darner -ErrorAction SilentlyContinue) {
        throw 'Close the other game session first. No programs were stopped.'
    }
}
function Verify-Distribution {
    Plain $Root -Directory
    for ($folder = [IO.DirectoryInfo]::new($Root); $null -ne $folder; $folder = $folder.Parent) {
        if ([IO.File]::Exists((Join-Path $folder.FullName '.kestrel-next-root')) -or
            [IO.File]::Exists((Join-Path $folder.FullName '.darner-root'))) {
            throw 'Extract the Windows release outside your source checkout before preparing local files.'
        }
    }
    Plain $Native -Directory
    Plain $Bin -Directory
    Plain "$Native\.kn-native"
    $spec = Read-Receipt "$Native\release.json"
    if ($spec.version -cne $Release -or [IO.File]::ReadAllText("$Native\.kn-native").Trim() -cne $Release) {
        throw 'Mixed Windows releases. Extract the complete ZIP to a clean folder.'
    }
    $names = @('native-input-profile.ps1','native/bin/kn-setup.exe','native/bin/kn-pack.exe','native/bin/darner_native.dll',
        'native/bin/D3D12/D3D12Core.dll','native/bin/D3D12/d3d12SDKLayers.dll',
        'native/defaults/bindings.ini','native/defaults/controls.ini',
        'bin/fsr/amd_fidelityfx_framegeneration_dx12.dll','bin/fsr/amd_fidelityfx_loader_dx12.dll',
        'bin/fsr/amd_fidelityfx_upscaler_dx12.dll','bin/dlss/nvngx_dlss.dll','bin/dlss/nvngx_dlssg.dll')
    if ($Vr) { $names += 'native/bin/openxr_loader.dll' }
    if ($Story) { $names += @('native/story-tools/ViceHook.dll','native/story-tools/ViceHook.ini') }
    foreach ($file in @('nvngx_dlss','nvngx_dlssg','sl.common','sl.dlss_g','sl.interposer','sl.pcl','sl.reflex')) {
        $names += "bin/streamline/$file.dll"
    }
    foreach ($n in $names) {
        $p = Join-Path $Root $n
        Plain $p
        if ((Digest $p) -cne $spec.files.$n) { throw "Missing or changed $n. Re-extract the original release." }
    }
    return $spec
}
function Use-GameFolder {
    $path = [string]$Options['GameDir']
    if (!$path) { $path = $env:KN_GAME_DIR }
    $txt = "$Root\game_dir.txt"
    if (!$path -and (Test-Path -LiteralPath $txt)) {
        Plain $txt
        $path = [IO.File]::ReadAllText($txt).Trim().Trim('"')
    }
    $remember = $false
    if (!$path -or ![IO.Directory]::Exists($path)) {
        if ($Dry -or $Options['GameDir']) { throw 'Pass -GameDir with the supported game folder.' }
        Add-Type -AssemblyName System.Windows.Forms
        $picker = [Windows.Forms.FolderBrowserDialog]::new()
        try {
            $picker.Description = 'Select your game folder (1.0.2.1, containing game_scarlett_master.exe)'
            $picker.ShowNewFolderButton = $false
            if ($picker.ShowDialog() -ne 'OK' -or !$picker.SelectedPath) { throw 'No game folder selected.' }
            $path = $picker.SelectedPath
            $remember = $true
        } finally { $picker.Dispose() }
    }
    $path = [IO.Path]::GetFullPath($path).TrimEnd('\')
    if ($path.Length -lt 3 -or $path -eq $Root -or
        $Root.StartsWith($path + '\',[StringComparison]::OrdinalIgnoreCase) -or
        $path.StartsWith($Root + '\',[StringComparison]::OrdinalIgnoreCase)) {
        throw 'Keep your game files and Kestrel in separate folders, not one inside the other.'
    }
    $program = Join-Path $path 'game_scarlett_master.exe'
    if (![IO.File]::Exists($program) -or
        ($Options['TitleExe'] -and [IO.Path]::GetFullPath($Options['TitleExe']) -ne $program)) {
        throw 'Native needs game_scarlett_master.exe in the game folder (supported build 1.0.2.1).'
    }
    $check = Run-Tool 'verify' "$Bin\kn-setup.exe" @('verify',$program)
    if ($check -notmatch 'KN_BUILD supported=true version=1\.0\.2\.1 title_started=false') { throw 'Unsupported game version.' }
    if ($remember) {
        if (Test-Path -LiteralPath $txt) { Plain $txt }
        [IO.File]::WriteAllText($txt,$path,$Uv)
    }
    return $path
}

# Run each helper with its own working directory and unambiguous arguments.
# Neither pack creation nor preflight needs the title's entry point or the HMD.
function Run-Tool([string]$Step, [string]$Exe, [string[]]$Params = @()) {
    Require-Idle
    $proc = [Diagnostics.Process]::new()
    $info = $proc.StartInfo
    $info.FileName = $Exe
    $info.WorkingDirectory = $Bin
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $info.StandardErrorEncoding = [Text.Encoding]::UTF8
    $info.Arguments = ($Params | ForEach-Object {
        if ($_.Contains('"') -or $_.EndsWith('\')) { throw 'Invalid launcher argument.' }
        '"' + $_ + '"'
    }) -join ' '
    try {
        if (!$proc.Start()) { throw "Could not start $Step" }
        $output = $proc.StandardOutput.ReadToEndAsync()
        $timer = [Diagnostics.Stopwatch]::StartNew()
        if ($Step -in 'pack','prepare') { try { $proc.PriorityClass = 'BelowNormal' } catch {} }
        if ($Step -eq 'pack') {
            $report = [Text.StringBuilder]::new()
            while ($true) {
                $read = $proc.StandardError.ReadLineAsync()
                while (!$read.Wait(20000)) {
                    Write-Host ("  Preparing renderer pack... {0:n0}s" -f $timer.Elapsed.TotalSeconds)
                }
                $line = $read.GetAwaiter().GetResult()
                if ($null -eq $line) { break }
                [void]$report.AppendLine($line)
                if ($line -match '^(\d+) of ([1-9]\d*),') {
                    $pct = [Math]::Floor(100.0 * [int]$Matches[1] / [int]$Matches[2])
                    Write-Host ("  Renderer pack: {0,3}%  |  {1}" -f $pct,$line)
                }
            }
            $errText = $report.ToString()
            $proc.WaitForExit()
        } else {
            $errors = $proc.StandardError.ReadToEndAsync()
            while (!$proc.WaitForExit(15000)) {
                if ($Step -eq 'prepare') {
                    Write-Host ("  Preparing known pipelines... {0:n0}s" -f $timer.Elapsed.TotalSeconds)
                }
            }
            $errText = $errors.GetAwaiter().GetResult()
        }
        $outText = $output.GetAwaiter().GetResult()
        if (!$Dry -and ($Step -in 'pack','inventory','program' -or $proc.ExitCode)) {
            [IO.File]::WriteAllText("$Logs\$Stamp-$Name-$Step.console.txt",$outText + [Environment]::NewLine + $errText,$Uv)
        }
        if ($proc.ExitCode) {
            $reason = ($errText.Trim() -split '\r?\n' | Select-Object -Last 1)
            if ($reason.Length -gt 320) { $reason = $reason.Substring(0,320) }
            if ($Step -in 'check','prepare','check-after','play') { $reason += " See $env:DARNER_LOG_FILE" }
            throw ('{0} exited 0x{1:X8}. {2}' -f $Step,$proc.ExitCode,$reason)
        }
        return $outText
    } finally { $proc.Dispose() }
}

function Check-LocalFiles {
    if (!(Test-Path -LiteralPath $Prepared)) { return $null }
    try {
        $r = Read-Receipt $Prepared
        # The initial 0.40 setup helper has the same pc-program format.
        # The pack compiler and all three local file hashes must still match.
        $sameFormat = ($r.setup -ceq $Dist.files.'native/bin/kn-setup.exe') -or
            ($Release -eq '0.40.0' -and $r.setup -ceq '245fb23b3aceac361c5e3eafc1a08d33c59ae47669b4659fadd086b13444b079')
        if ($r.pack -cne $Card -or $r.version -cne $Release -or
            $r.builder -cne $Dist.files.'native/bin/kn-pack.exe' -or
            !$sameFormat -or
            $r.programs -lt 20000 -or $r.pipelines -le 0) { return $null }
        foreach ($item in $Local) {
            Plain "$Bin\$item"
            if ((Digest "$Bin\$item") -cne $r.files.$item) { return $null }
        }
        return $r
    } catch { return $null }
}

function Build-LocalFiles {
    $tempWork = Join-Path $Temp ('new-' + [Guid]::NewGuid().ToString('N'))
    Folder $tempWork
    $result = [ordered]@{
        version = $Release; pack = $Card; setup = $Dist.files.'native/bin/kn-setup.exe'
        builder = $Dist.files.'native/bin/kn-pack.exe'; files = [ordered]@{}
    }
    Write-Host '  [1/3] Preparing the Windows program locally...'
    $null = Run-Tool 'program' "$Bin\kn-setup.exe" @('pc-program',"$Game\game_scarlett_master.exe",
        "$tempWork\Kestrel-Native.exe","Kestrel-Next $Release Windows Native")
    Write-Host "  [2/3] Building the $Card renderer pack from your own files..."
    $packArgs = @($Game,"$tempWork\render.pack",'--threads',"$Jobs")
    switch ($Card) {
        'amd'       { $packArgs += '--amd' }
        'amd-rdna2' { $packArgs += '--rdna2' }
        'nvidia'    { } # The upstream default is NVIDIA, not --other.
        default     { throw 'Unsupported graphics adapter.' }
    }
    $stats = Run-Tool 'pack' "$Bin\kn-pack.exe" $packArgs
    # The pinned build also carries non-render stages. Missing those is
    # expected; accepting a partial set of renderer stages is not.
    if ($stats -notmatch '(?m)^(\d+) containers in ' -or [int]$Matches[1] -lt 25000) {
        throw 'Incomplete shader source set. Check the selected game files.'
    }
    if ($stats -notmatch '(?m)^(\d+) not made\s*$') { throw 'No renderer completion summary.' }
    $skipped = [int]$Matches[1]
    if ($skipped -and $stats -notmatch ('(?m)^\s+{0}: no program of a stage the renderer has\s*$' -f $skipped)) {
        throw "Some renderer stages failed. See $Logs\$Stamp-$Name-pack.console.txt"
    }
    Write-Host '  [3/3] Validating the pack and preparing the local pipeline list...'
    $items = @('inventory',"$tempWork\render.pack","$tempWork\render.pipelines")
    $prior = "$Root\cache\pipelines\created-pipelines.bin"
    if (Test-Path -LiteralPath $prior -PathType Leaf) {
        try { Plain $prior; $items += $prior } catch { Write-Host '  Not using redirected Classic cache.' }
    }
    $msg = Run-Tool 'inventory' "$Bin\kn-setup.exe" $items
    if ($msg -notmatch 'KN_INVENTORY kind=(compute|local) programs=(\d+) pipelines=(\d+) title_started=false') {
        throw 'Failed to verify the pipeline list.'
    }
    $result.kind = $Matches[1]
    $result.programs = [int]$Matches[2]
    $result.pipelines = [int]$Matches[3]
    foreach ($item in $Local) {
        Plain "$tempWork\$item"
        $result.files[$item] = Digest "$tempWork\$item"
    }
    [IO.File]::WriteAllText("$tempWork\prepared.json",($result | ConvertTo-Json -Depth 4),$Uv)
    # Never put a partial pack into use. Backups for an interrupted replacement
    # stay in this unique work folder. The receipt is always installed last.
    Require-Idle
    foreach ($item in ($Local + 'prepared.json')) {
        $to = if ($item -eq 'prepared.json') { $Prepared } else { "$Bin\$item" }
        if (Test-Path -LiteralPath $to) {
            Plain $to
            [IO.File]::Replace("$tempWork\$item",$to,"$tempWork\$item.old",$true)
        } else {
            [IO.File]::Move("$tempWork\$item",$to)
        }
    }
    $verified = Check-LocalFiles
    if (!$verified) { throw 'Local verification failed. Run -PrepareOnly again.' }
    foreach ($item in ($Local + 'prepared.json')) {
        $old = "$tempWork\$item.old"
        if (Test-Path -LiteralPath $old) { Plain $old; [IO.File]::Delete($old) }
    }
    Plain $tempWork -Directory
    if (![IO.Directory]::GetFileSystemEntries($tempWork).Length) { [IO.Directory]::Delete($tempWork,$false) }
    return $verified
}

function Copy-SaveTree([string]$From, [string]$To) {
    Plain $From -Directory
    Folder $To
    foreach ($entry in (Get-ChildItem -LiteralPath $From -Force)) {
        $dest = Join-Path $To $entry.Name
        if ($entry.PSIsContainer) {
            Copy-SaveTree $entry.FullName $dest
        } else {
            Plain $entry.FullName
            [IO.File]::Copy($entry.FullName,$dest,$false)
            if ((Digest $entry.FullName) -cne (Digest $dest)) { throw 'Save copy did not verify. Close Classic and try again.' }
        }
    }
}

function First-Resolution {
    $supported = @('5120x2160','5120x1440','3840x2400','3840x2160','3840x1600','3440x1440','2560x1600',
        '2560x1440','2560x1080','1920x1200','1920x1080','1680x1050','1664x936','1280x800','1280x720')
    if ($Options['Resolution']) {
        if ($Options['Resolution'] -notin $supported) { throw 'Unsupported -Resolution. Try 1920x1080, 2560x1440 or 3840x2160.' }
        return [string]$Options['Resolution']
    }
    try {
        Add-Type -AssemblyName System.Windows.Forms
        $screen = [Windows.Forms.Screen]::PrimaryScreen
        $px = $screen.Bounds.Width
        $py = $screen.Bounds.Height
        # Bounds may be logical pixels on a scaled desktop.
        $current = Get-CimInstance Win32_VideoController -ErrorAction Stop | Where-Object {
            $_.CurrentHorizontalResolution -and $_.CurrentVerticalResolution
        }
        if (@($current).Count -eq 1) {
            $px = $current.CurrentHorizontalResolution
            $py = $current.CurrentVerticalResolution
        }
        $exact = '{0}x{1}' -f $px,$py
        if ($exact -in $supported) { return $exact }
        if ($py -ge 2160 -and $px -ge 3840) { return '3840x2160' }
        if ($py -ge 1440 -and $px -ge 2560) { return '2560x1440' }
        if ($py -lt 1000) { return '1280x720' }
    } catch {}
    return '1920x1080'
}

function Initialize-Profile {
    Folder $Data
    Folder $Conf
    if (!(Test-Path -LiteralPath $Title)) {
        # A single same-volume rename commits the first copy. An existing
        # Native title directory, even an empty one, is never re-imported.
        $stage = Join-Path $Data ('seed-' + [Guid]::NewGuid().ToString('N'))
        Folder $stage
        foreach ($part in @('saves','storage')) {
            $old = "$Root\data\7952987A\$part"
            if (Test-Path -LiteralPath $old) {
                Write-Host "  Copying Classic $part to $Name once (no links or sync)..."
                Copy-SaveTree $old "$stage\$part"
            } else { Folder "$stage\$part" }
        }
        Require-Idle
        Plain $stage -Directory
        Plain $Data -Directory
        [IO.Directory]::Move($stage,$Title)
    }
    Plain $Title -Directory
    foreach ($part in @('saves','storage')) { Folder "$Title\$part" }
    . (Join-Path $PSScriptRoot 'native-input-profile.ps1')
    Initialize-KnInput
    if (!(Test-Path -LiteralPath "$Title\settings.ini")) {
        $provider = if ($Card -eq 'nvidia') { 'dlss' } else { 'fsr' }
        $lines = @('[picture]',"resolution = $InitialResolution",'frame_rate = unlimited',
            "upscaler = $provider",'upscaler_mode = quality','motion_blur = off',
            'frame_generation = off',"frame_generator = $provider",'first_person = off','')
        [IO.File]::WriteAllText("$Title\settings.ini",($lines -join [Environment]::NewLine),$Uv)
    }
    Plain "$Title\settings.ini"
    if (!(Test-Path -LiteralPath "$Title\menu_style.ini")) {
        [IO.File]::WriteAllText("$Title\menu_style.ini","language = $InitialLanguage" + [Environment]::NewLine,$Uv)
    }
    Plain "$Title\menu_style.ini"
}

function Run-Native([string]$Step) {
    $log = "$Logs\$Stamp-$Name-$Step.log"
    if (Test-Path -LiteralPath $log) { throw "Log exists: $log" }
    $env:KN_NATIVE_MODE = if ($Step -eq 'check-after') { 'check' } else { $Step }
    $env:DARNER_LOG_FILE = $log
    $env:DARNER_PC_RENDER_COMPILE = if ($Step -eq 'prepare') { [string]$Jobs } else { $null }
    $env:DARNER_D3D12_DRED = if ($Step -eq 'play') { '1' } else { '0' }
    $output = Run-Tool $Step "$Bin\Kestrel-Native.exe"
    if ($Step -eq 'play') { return }
    Plain $log
    $lines = [IO.File]::ReadAllText($log)
    if ($lines -notmatch 'KN_NATIVE_CHECK [^\r\n]*title_started=false' -or
        !$lines.Contains("pack=$Card programs=$($Manifest.programs) pipelines=$($Manifest.pipelines) ready=") -or
        $lines.Contains('the game begins')) { throw "Incomplete Native check: $log" }
    $want = 'requested={0} vr={1} rows=79 sdk_loaded=false title_started=false' -f
        $Story.ToString().ToLowerInvariant(),$Vr.ToString().ToLowerInvariant()
    if (!$lines.Contains($want)) { throw "Unexpected F10 profile: $log" }
    if ($env:KN_CLASSIC_INPUT -eq '1' -and !$lines.Contains('KN_NATIVE_KBM classic-v1 title_started=false')) {
        throw "Native keyboard profile mismatch. Extract the complete updated Windows ZIP. See $log"
    }
    if ($Story -and !($output+$lines).Contains('14 exports; no SDK loaded')) { throw "Story SDK check failed: $log" }
    if ($Vr -and (!$lines.Contains('KN_NATIVE_VR loader=verified runtime_started=false') -or
        !$lines.Contains('fg=off tools=off profile=isolated exports=4 interfaces=8'))) { throw "OpenXR check failed: $log" }
    if ($Step -eq 'prepare' -and (!$lines.Contains('KN_NATIVE_PREPARED ready=true title_started=false') -or
        !$lines.Contains('every pipeline is compiled'))) { throw "PSO preparation incomplete: $log" }
    if ($Step -eq 'check') {
        if ($env:KN_CLASSIC_INPUT -eq '1') {
            Write-Host '  Kestrel keyboard v1: automatic right stick | wheel | F5 pressure | F10 mouse settings.'
        }
        if ($Story) { Write-Host '  F10: 79 tools, 14 SDK exports verified (not loaded).' }
        if ($Vr) { Write-Host '  VR: OpenXR loader and 8 interfaces verified. No headset session; tools and frame generation off.' }
    }
    return ($lines -match 'KN_NATIVE_CHECK [^\r\n]*ready=true')
}

try {
    $allowed = @('GameDir','TitleExe','Language','Vr','VrMode','VrStereo','DryRun','PrepareOnly',
        'NoStoryTools','StoryTools','Console','SeriesX','SeriesS','Gamepad','Controls','KeepIme',
        'DisplayMode','Resolution','Rt','Fsr2x','GpuDebug','Classic','Verbose','Debug','ErrorAction')
    $other = @($Options.Keys | Where-Object { $_ -notin $allowed })
    if ($other.Count) { throw ("Classic-only options: -" + ($other -join ', -')) }
    if ($InitialLanguage -notin @('en','de','fr','pl','tr','zh-CN','zh-TW','es','pt-BR','ru','it','cs','auto','system')) {
        throw 'Unsupported -Language. Use en, zh-CN, zh-TW or auto.'
    }
    if ($Vr -and $Options['Fsr2x']) { throw 'VR requires real frames. Remove -Fsr2x.' }
    if ($Options['DisplayMode'] -eq 'fullscreen') { throw 'Use -DisplayMode borderless or windowed.' }
    if (![Environment]::Is64BitProcess) { throw 'Launch from Windows x64 with 64-bit PowerShell.' }
    Require-Idle
    Write-Host "  Kestrel-Next $Release  |  Windows Native  |  $Name" -ForegroundColor Cyan
    $Dist = Verify-Distribution
    if ($env:KN_GAME_DIR -and !$Options['GameDir']) { $Options['GameDir'] = $env:KN_GAME_DIR }
    # Only this launcher process and its children. Restore all caller values
    # for people invoking the script from an existing PowerShell console.
    foreach ($var in (Get-ChildItem Env:)) {
        if ($var.Name -match '^(KN_|KNT_|LARP_|KLAB_|DARNER_|HUSTLER_|RUST_LOG$|VICEHOOK_|KESTREL_|VICTORY_|PROBE_|TEMP$|TMP$)') {
            $OldEnv[$var.Name] = $var.Value
            if ($var.Name -notin 'TEMP','TMP') { [Environment]::SetEnvironmentVariable($var.Name,$null,'Process') }
        }
    }
    $env:KN_NATIVE_MODE = 'check'
    $probe = Run-Tool 'adapter' "$Bin\kn-setup.exe" @('adapter')
    if ($probe -notmatch 'KN_ADAPTER pack=(amd|amd-rdna2|nvidia) vendor=([a-f0-9]+) device=([a-f0-9]+) vram_mib=(\d+) title_started=false') {
        throw 'No supported Direct3D 12 adapter. Check your graphics driver.'
    }
    $Card = $Matches[1]
    Write-Host ("  GPU: {0} {1}:{2}, {3} MiB" -f $Card,$Matches[2],$Matches[3],$Matches[4])
    $Game = Use-GameFolder
    $InitialResolution = First-Resolution
    $lockPath = "$Native\.running"
    if (Test-Path -LiteralPath $lockPath) { Plain $lockPath }
    try { $Busy = [IO.File]::Open($lockPath,'OpenOrCreate','ReadWrite','None') }
    catch { throw 'Native is busy or this folder is read-only. Close other launchers, or extract to a writable SSD.' }
    Require-Idle
    $Manifest = Check-LocalFiles
    if ($Dry -and (!$Manifest -or !(Test-Path -LiteralPath "$Title\settings.ini" -PathType Leaf))) {
        if (Test-Path -LiteralPath $Prepared) {
            if (!$Manifest) { throw 'Native cache is stale or damaged. Run -PrepareOnly to rebuild.' }
        }
        Write-Host '  Game and GPU supported. Profile not prepared. Run -PrepareOnly next. No title started.'
        return
    }
    foreach ($dir in @($Logs,$Temp,"$Native\cache")) { Folder $dir }
    $env:TEMP = $env:TMP = $Temp
    if (!$Manifest) {
        $volume = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Root))
        if ($volume.AvailableFreeSpace -lt 8GB) { throw 'Allow at least 8 GB free on the Kestrel drive for initial setup.' }
        $Manifest = Build-LocalFiles
    } else {
        Write-Host '  Local program and renderer pack verified; reusing both.'
    }
    if (!$Dry) { Initialize-Profile }
    foreach ($dir in @($Conf,$Data,$Title)) { Plain $dir -Directory }
    foreach ($p in @("$Title\settings.ini","$Conf\bindings.ini","$Conf\controls.ini")) { Plain $p }
    $env:KN_NATIVE_PACK = $Card
    $env:DARNER_HOME = $Conf
    $env:DARNER_CACHE_DIR = "$Native\cache"
    $env:DARNER_DATA_DIR = $Data
    $env:DARNER_GAME_DIR = $Game
    $env:DARNER_LOG = 'info'
    $env:DARNER_NO_MODS = '1'
    $env:DARNER_UPDATE_CHECK = '0'
    $env:KN_NO_MODS = '1'
    $env:DARNER_PROFILE = 'main'
    $env:DARNER_PC_CONTROLS = 'darner'
    if ($Options['KeepIme']) { $env:DARNER_IME_ENGLISH = '0' }
    $env:DARNER_MNK = if ($Options['Controls'] -eq 'pad') { '0' } else { '1' }
    if (!$Vr -and $env:DARNER_MNK -eq '1') {
        $env:KN_CLASSIC_INPUT = '1'
    } else {
        $env:DARNER_ADS_SENS = '0.60'
    }
    $env:DARNER_MNK_BINDINGS = "$Conf\bindings.ini"
    $env:DARNER_CONTROLS_INI = "$Conf\controls.ini"
    $env:DARNER_FSR_PATH = "$Root\bin\fsr"
    $env:DARNER_DLSS_PATH = "$Root\bin\dlss"
    $env:DARNER_STREAMLINE_DIR = "$Root\bin\streamline"
    $env:DARNER_PRELOAD_JOBS = [string]$Jobs
    # Fresh profiles are seeded above, not locked via environment variables.
    if ($Options['SeriesS']) { $env:DARNER_CONSOLE = 'series-s' }
    elseif ($Options['SeriesX']) { $env:DARNER_CONSOLE = 'series-x' }
    elseif ($Options['Console']) { $env:DARNER_CONSOLE = $Options['Console'] }
    if ($Options['Resolution']) { $env:DARNER_RESOLUTION = $InitialResolution }
    if ($Options['DisplayMode']) { $env:DARNER_DISPLAY_MODE = $Options['DisplayMode'] }
    if ($Options['Rt'] -in 'on','off') {
        $env:DARNER_RAY_TRACING = if ($Options['Rt'] -eq 'on') { 'hardware' } else { 'off' }
        $env:DARNER_MENU_RT = $env:DARNER_RAY_TRACING
        $env:DARNER_PC_RENDER_RAYS = if ($Options['Rt'] -eq 'on') { '1' } else { '0' }
    }
    if ($Options['Fsr2x']) { $env:DARNER_FRAME_GENERATOR = 'fsr'; $env:DARNER_FRAME_GENERATION = '2x' }
    if ($Vr) {
        $env:KN_VR = '1'
        if ($Options['VrStereo']) { $env:KN_VR_STEREO = $Options['VrStereo'] }
        if ($Options['VrMode']) { $env:KN_VR_MODE = $Options['VrMode'] }
        $env:DARNER_FRAME_GENERATION = 'off'
        $env:DARNER_DEPTH_OF_FIELD = 'off'
        $env:DARNER_FRAME_WARP = 'off'
        $env:DARNER_REFLEX = 'off'
    } elseif ($Story) { $env:KN_STORY_TOOLS = '1' }
    $ready = Run-Native 'check'
    Write-Host "  Pipeline cache ready: $ready  |  $($Manifest.pipelines) entries ($($Manifest.kind))"
    if ($Dry) { Write-Host '  Check complete. No title started.'; return }
    if (!$ready) {
        Write-Host '  Preparing known pipelines. More drawing states are learned during play.'
        $null = Run-Native 'prepare'
        if (!(Run-Native 'check-after')) { throw 'Pipeline cache is not ready. See native\logs.' }
    }
    if ($Options['PrepareOnly']) {
        Write-Host '  Native ready. No title started.' -ForegroundColor Green
        return
    }
    Write-Host "  Saves: $Title  |  F9 FPS  |  F10 Settings" -ForegroundColor Green
    if ($Vr) { Write-Host '  OpenXR: F11 recenter | Ctrl+F11 cinema / immersive' }
    Run-Native 'play'
} finally {
    if ($null -ne $Busy) { $Busy.Dispose() }
    if ($OldEnv.Count) {
        foreach ($var in (Get-ChildItem Env:)) {
            if ($var.Name -match '^(KN_|DARNER_)') { [Environment]::SetEnvironmentVariable($var.Name,$null,'Process') }
        }
        foreach ($key in $OldEnv.Keys) { [Environment]::SetEnvironmentVariable($key,$OldEnv[$key],'Process') }
    }
}
