#Requires -Version 5.1
# Local-only Native parity kit. Console and VR use independent copies of the
# save and input profile, one local immutable renderer and one PSO cache.
[CmdletBinding()]
param(
  [ValidateSet('Check','Play','Prepare')][string]$Mode='Check',
  [ValidateSet('Story','VR')][string]$Profile='Story',
  [ValidateSet('off','2x')][string]$FG='off',
  [ValidateSet('depth','hybrid','alternate','pairs')][string]$Stereo='depth',
  [switch]$DryRun
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version 3.0
if ($MyInvocation.InvocationName -eq '.') {throw 'Start in a separate PowerShell process.'}
if ($DryRun) {$Mode='Check'}
$Root=[IO.Path]::GetFullPath($PSScriptRoot)
$Bin=Join-Path $Root 'native'
$VR=$Profile -eq 'VR'
if($VR){$FG='off'}
$Here=if($VR){Join-Path $Root 'vr-profile'}else{$Root}
$Data=if($VR){Join-Path $Root 'vr-data'}else{Join-Path $Root 'data'}
$Utf8=[Text.UTF8Encoding]::new($false)
$Session=Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$Busy=$null
function Checked([string]$p,[switch]$Dir) {
    $full=[IO.Path]::GetFullPath($p)
    if($p -cne $full -or (!$full.StartsWith($Root+'\',[StringComparison]::OrdinalIgnoreCase) -and $full -ne $Root)) {
        throw "Not a local kit path: $p"
    }
    $node=Get-Item -Force -LiteralPath $p
    if (($node -is [IO.DirectoryInfo]) -ne [bool]$Dir) {throw "Wrong kind of file: $p"}
    while($null -ne $node) {
        if ($node.Attributes -band [IO.FileAttributes]::ReparsePoint) {throw "Redirected kit path: $p"}
        if ($node -is [IO.DirectoryInfo]) {$node=$node.Parent}else{$node=$node.Directory}
    }
}
function Digest([string]$p) {
    $h=[Security.Cryptography.SHA256]::Create()
    $f=[IO.File]::OpenRead($p)
    try {return [BitConverter]::ToString($h.ComputeHash($f)).Replace('-','').ToLowerInvariant()}
    finally {$f.Dispose();$h.Dispose()}
}
function NotPlaying {
    if (Get-Process -Name Kestrel-Native,kestrel-next,darner,game_scarlett_master -ErrorAction SilentlyContinue) {
        throw 'Close any running Kestrel sessions first. No programs were stopped.'
    }
}
function Run-Native([string]$Step) {
    $log="$Root\logs\$Session-$Profile-$FG-$Step.log"
    if(Test-Path -LiteralPath $log){throw "Log already present: $log"}
    $env:KN_NATIVE_LAB=if($Step -eq 'check-after'){'check'}else{$Step}
    $env:DARNER_LOG_FILE=$log
    $env:DARNER_PC_RENDER_COMPILE=if($Step -eq 'prepare'){'5'}else{$null}
    $env:DARNER_D3D12_DRED=if($Step -eq 'play'){'1'}else{'0'}
    $process=[Diagnostics.Process]::new()
    $info=$process.StartInfo
    $info.FileName="$Bin\Kestrel-Native.exe"
    $info.WorkingDirectory=$Bin
    $info.UseShellExecute=$false
    $info.CreateNoWindow=$true
    $info.RedirectStandardOutput=$true
    $info.RedirectStandardError=$true
    $info.StandardErrorEncoding=[Text.Encoding]::UTF8
    $info.StandardOutputEncoding=[Text.Encoding]::UTF8
    try {
        NotPlaying
        if(!$process.Start()){throw 'Native did not start.'}
        $out=$process.StandardOutput.ReadToEndAsync()
        $err=$process.StandardError.ReadToEndAsync()
        if($Step -eq 'prepare'){try{$process.PriorityClass='BelowNormal'}catch{}}
        $process.WaitForExit()
        $stdout=$out.GetAwaiter().GetResult()
        $stderr=$err.GetAwaiter().GetResult()
        if ($process.ExitCode -ne 0) {
            if($stdout){[IO.File]::WriteAllText($log+'.stdout.txt',$stdout,$Utf8)}
            if($stderr){[IO.File]::WriteAllText($log+'.stderr.txt',$stderr,$Utf8)}
            throw ('Native {0} exit 0x{1:X8}: {2}' -f $Step,$process.ExitCode,$log)
        }
        if($Step -ne 'play'){
            Checked $log
            $lines=[IO.File]::ReadAllText($log)
            if(!$lines.Contains('KN_NATIVE_CHECK ') -or !$lines.Contains('title_started=false') -or
               $lines.Contains('the game begins') -or !$lines.Contains("programs=$($Spec.inventory.standard) pipelines=$($Spec.inventory.pipeline_rows)")){
                throw "Preflight incomplete: $log"
            }
            if($VR){
                if(!$lines.Contains('KN_NATIVE_VR loader=verified runtime_started=false') -or
                   !$lines.Contains('requested=false vr=true rows=79 sdk_loaded=false')){
                    throw "VR preflight mismatch: $log"
                }
            }else{
                if(!$lines.Contains('requested=true vr=false rows=79 sdk_loaded=false') -or
                  !($stdout+$lines).Contains('14 exports; no SDK loaded')){
                    throw "Story preflight mismatch: $log"
                }
            }
            if($Step -eq 'prepare' -and (!$lines.Contains('KN_NATIVE_PREPARED ready=true') -or !$lines.Contains('every pipeline is compiled'))){
                throw "Pipeline preparation incomplete: $log"
            }
            if($VR){
                if(!$lines.Contains('exports=4 interfaces=8')){throw "Incomplete VR interface check: $log"}
                Write-Host '  OpenXR: 4 loader exports, 8 camera / hand interfaces. Runtime not started.' -ForegroundColor DarkGray
            }else{
                Write-Host '  F10: 79 entries, 14 SDK exports. SDK not started.' -ForegroundColor DarkGray
            }
            Write-Host "  $Step ok  |  $log" -ForegroundColor Green
            return ($lines -match 'KN_NATIVE_CHECK [^\r\n]*ready=true')
        }
    }finally{$process.Dispose()}
}
try {
    NotPlaying
    foreach($p in @($Root,$Here,$Data,$Bin,"$Data\7952987A","$Data\7952987A\saves","$Data\7952987A\storage","$Root\cache","$Root\temp","$Root\logs")){Checked $p -Dir}
    foreach($p in @("$Here\bindings.ini","$Here\controls.ini","$Data\7952987A\settings.ini","$Root\.running","$Root\kit.json","$Root\.ready")){Checked $p}
    $Busy=[IO.File]::Open("$Root\.running",'Open','ReadWrite','None')
    NotPlaying
    if([IO.File]::ReadAllText("$Root\.ready").Trim() -cne (Digest "$Root\kit.json")){throw 'Incomplete kit or wrong build.'}
    $Spec=[IO.File]::ReadAllText("$Root\kit.json") | ConvertFrom-Json
    if ($Spec.version -ne '0.40.0-native.2' -or !$Spec.private_local_only) {throw 'Unexpected kit.'}
    foreach ($i in $Spec.hashes.PSObject.Properties) {
        $p=Join-Path $Root $i.Name.Replace('/','\')
        Checked $p
        if ((Digest $p) -cne $i.Value){throw "Changed file: $p"}
    }
    $Game=[IO.File]::ReadAllText("$Root\game_dir.txt").Trim()
    if (![IO.Path]::IsPathRooted($Game) -or (Digest "$Game\game_scarlett_master.exe") -ne $Spec.game_sha) {throw 'The local game build changed.'}
    if ((Get-PSDrive -Name $Root.Substring(0,1)).Free -lt 5GB) {throw 'At least 5 GB free required.'}
    Get-ChildItem Env: | Where-Object {$_.Name -match '^(KN_|KNT_|LARP_|KLAB_|DARNER_|HUSTLER_|RUST_LOG$|VICEHOOK_|KESTREL_|VICTORY_|PROBE_)'} |
        ForEach-Object {[Environment]::SetEnvironmentVariable($_.Name,$null,'Process')}
    $env:KN_NATIVE_PACK=$Spec.profile
    $env:DARNER_HOME=$Here
    $env:DARNER_GAME_DIR=$Game
    $env:DARNER_DATA_DIR=$Data
    $env:DARNER_CACHE_DIR="$Root\cache"
    $env:TEMP=$env:TMP="$Root\temp"
    $env:DARNER_LOG='info'
    $env:DARNER_NO_MODS='1'
    $env:KN_NO_MODS='1'
    $env:DARNER_UPDATE_CHECK='0'
    $env:DARNER_PROFILE='main'
    $env:DARNER_LANGUAGE=$Spec.language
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
    if($VR -or $Spec.profile -ne 'nvidia'){$env:DARNER_REFLEX='off'}
    if($VR){
        $env:KN_VR='1'
        $env:KN_VR_STEREO=$Stereo
        $env:DARNER_DEPTH_OF_FIELD='off'
        $env:DARNER_FRAME_WARP='off'
    }else{
        $env:KN_STORY_TOOLS='1'
    }
    Write-Host "  KESTREL-NEXT   /   Native .2    $Profile  |  FG $FG  |  $Mode" -ForegroundColor Cyan
    $ready=Run-Native 'check'
    Write-Host "  Cache ready: $ready  |  $($Spec.inventory.pipeline_rows) PSOs" -ForegroundColor Gray
    if(!$ready -and $Mode -in 'Prepare','Play'){
        Write-Host '  Preparing the local pipeline cache...'
        $null=Run-Native 'prepare'
        if(!(Run-Native 'check-after')){throw 'Cache still incomplete.'}
    }
    if($Mode -eq 'Play'){
        Write-Host "  $Data  |  F9 FPS  |  F10 Menu"
        if($VR){Write-Host "  OpenXR: $Stereo  |  F11 recenter  |  Ctrl+F11 switch mode"}
        Run-Native 'play'
    }
    exit 0
}catch{
    Write-Host $_.Exception.Message -ForegroundColor Red
    exit 1
}finally{if($null -ne $Busy){$Busy.Dispose()}}
