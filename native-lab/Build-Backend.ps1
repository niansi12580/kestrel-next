#Requires -Version 7.2
# Run in a separate pwsh -File process. No downloads, installation or gameplay.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Build,
    [Parameter(Mandatory)][ValidateSet('pack','verify','native','probe','menu','test-compile')][string]$Kind,
    [string]$Dxc,
    [ValidateRange(1,12)][int]$Jobs=5,
    [switch]$Parity,
    [switch]$WindowsRelease
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version 3.0
if ($MyInvocation.InvocationName -eq '.') {throw 'Do not dot-source this script.'}
if (Get-Process -Name kestrel-next,Kestrel-Native,game_scarlett_master -ErrorAction SilentlyContinue) {
    throw 'Do not build or run probes while measuring.'
}
$lab=(Get-Item -LiteralPath $Build -Force).FullName
$src=Join-Path $lab 'upstream'
$tmp=Join-Path $lab 'tmp'
$ck=Join-Path $lab 'checks'
$overlay=Join-Path $PSScriptRoot 'integrate.py'
$bundle=Join-Path $tmp 'Darner-source.zip'
$repository=Split-Path -Parent $PSScriptRoot
if ($lab -eq [IO.Path]::GetPathRoot($lab) -or $lab -eq $repository -or
    $lab.StartsWith($repository+'\',[StringComparison]::OrdinalIgnoreCase) -or
    (Test-Path -LiteralPath (Join-Path $lab 'game_dir.txt')) -or
    (Test-Path -LiteralPath (Join-Path $lab 'profiles.json'))) {throw 'Use a separate build root.'}
foreach ($d in @($lab,$tmp,$src,$ck,"$lab\pack-build","$lab\native-build")) {
    if(Test-Path -LiteralPath $d) {
        $dir=Get-Item -Force -LiteralPath $d
        if (($dir -isnot [IO.DirectoryInfo]) -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Not a plain build directory: $d"
        }
    }
}
if (!$Dxc) {
    $Dxc=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe'
}
$Dxc=(Get-Item -LiteralPath $Dxc).FullName
& python -B -X utf8 -c 'import pathlib,sys; p=pathlib.Path(sys.argv[1]); assert p.is_dir() and p.resolve()==p and sys.version_info >= (3,11)' $lab
if($LASTEXITCODE){throw 'Python 3.11+ and an unlinked build root are required.'}
[void][IO.Directory]::CreateDirectory($ck)
$log=Join-Path $ck ("build-"+$Kind+"-"+(Get-Date -Format 'yyyyMMdd-HHmmss-fff')+".log")
$target='x86_64-pc-windows-msvc'
$self=[Diagnostics.Process]::GetCurrentProcess()
$self.PriorityClass='BelowNormal'
Get-ChildItem Env: | Where-Object {$_.Name -match '^(KN_|KLAB_|LARP_|VICTORY_|DARNER_|KESTREL_|RUST_LOG$|RUSTFLAGS$|HUSTLER_|PROBE_|F10_PREVIEW_DIR$|VICEHOOK_)'} | ForEach-Object {Remove-Item -LiteralPath ('Env:'+$_.Name)}
$env:CARGO_BUILD_JOBS="$Jobs"
$env:CARGO_INCREMENTAL='0'
$env:CARGO_PROFILE_RELEASE_DEBUG='0'
$env:CARGO_PROFILE_TEST_DEBUG='0'
$env:CARGO_PROFILE_DEV_DEBUG='0'
$env:RUST_TEST_THREADS='1'
$env:CARGO_NET_OFFLINE='true'
$env:TEMP=$env:TMP=Join-Path $lab 'tmp'
$env:DARNER_DATA_DIR="$lab\tmp\qa-profile\data"
$env:DARNER_CACHE_DIR="$lab\tmp\qa-profile\cache"
$env:DARNER_NO_MODS='1'
$env:DARNER_UPDATE_CHECK='0'
$env:DARNER_BUILD_ID='Kestrel-Next 0.40.0-native.1 | Darner v2026.12.26.01 + KN-Lab'
$env:CARGO_ENCODED_RUSTFLAGS=@('-C','target-cpu=x86-64-v3','-C','link-arg=/Brepro',("--remap-path-prefix="+$env:USERPROFILE+"\.cargo\registry\src=cargo-registry"),("--remap-path-prefix="+$src+"=darner-src")) -join [char]31
$env:CARGO_TARGET_DIR=if($Kind -eq 'pack'){"$lab\pack-build"}else{"$lab\native-build"}
$env:DXC=$Dxc
$overlayFlags=@()
$variant=@()
if($Parity){
    $variant=@('--parity')
    $env:DARNER_BUILD_ID='Kestrel-Next 0.40.0-native.2 | Darner v2026.12.26.01 + KN-Lab'
}
if($WindowsRelease){
    if($Parity){throw 'Choose -WindowsRelease or -Parity. Use separate build roots.'}
    $variant=@('--windows-release')
    $env:DARNER_BUILD_ID='Kestrel-Next 0.40.0 | Windows Native | Darner v2026.12.26.01'
    # C assertions use __FILE__. Keep them useful without leaking the
    # build machine path. Cargo runs each build script in its crate root.
    $env:DARNER_OPUS_SRC='../../third-party/opus-1.5.2'
    $env:DARNER_DEFLATE_SRC='../../third-party/libdeflate-1.27'
    $env:CARGO_ENCODED_RUSTFLAGS+=([char]31)+'-C'+([char]31)+'link-arg=/PDBALTPATH:%_PDB%'
}
$flags=@('--locked','--offline','--target',$target)
switch ($Kind) {
    'test-compile' {
        if(!$Parity -and !$WindowsRelease){throw 'The desktop/VR suite requires -Parity or -WindowsRelease.'}
        $overlayFlags=@('--menu-test')
        $opt=@('test','--no-run','-p','darner-pc','-p','darner-input','--lib')+$flags
    }
    'pack'   {$opt=@('build','--release','-p','darner-pack','--bin','make-pack')+$flags}
    'native' {$opt=@('build','--release','-p','darner-native')+$flags}
    'verify' {$opt=@('check','-p','darner-native')+$flags}
    'probe'  {$opt=@('test','-p','darner-pc','--lib')+$flags+@('--','kn_lab','--test-threads=1','--nocapture')}
    'menu'   {$opt=@('test','-p','darner-pc','--lib')+$flags+@('--','--ignored','--test-threads=1','--nocapture','kn_painted_drag_roundtrip')
        $overlayFlags=@('--menu-test')
        $env:KN_NATIVE_LAB='check'
        $env:KN_LAB_PREVIEW_DIR=$ck
        $env:DARNER_LANGUAGE='zh-CN'
        $env:DARNER_PC_CONTROLS='darner'
        $env:DARNER_MNK='1'
        $env:DARNER_CONSOLE='series-x'
        $env:DARNER_FRAME_GENERATION='2x'
        $env:DARNER_FRAME_GENERATOR='fsr'
        $env:DARNER_UPSCALER='fsr'
        $env:DARNER_UPSCALER_SCALE='balanced'
        $env:DARNER_RESOLUTION='3840x2160'
        $env:DARNER_FRAME_RATE='1000'
        $env:DARNER_MENU_RT='hardware'
        $env:DARNER_PC_RENDER_RAYS='1'
        $env:DARNER_PERF_OVERLAY='off'
        $env:DARNER_DISPLAY_MODE='borderless'
    }
}
if($WindowsRelease -and $Kind -eq 'menu'){$env:KN_NATIVE_MODE='check'}
& python -B -X utf8 $overlay $bundle $src @variant @overlayFlags
if ($LASTEXITCODE) {throw 'Pinned source validation or integration failed.'}
Push-Location -LiteralPath $(if($Kind -eq 'pack'){$src}else{"$src\native"})
try {
    & cargo +1.98.1 @opt *> $log
    $code=$LASTEXITCODE
    Get-Content -LiteralPath $log -Tail 10
    if ($code) {throw "Cargo returned $code; see $log"}
    if ($Kind -in 'menu','probe' -and !(Select-String -LiteralPath $log -Pattern 'test result: ok\. [1-9][0-9]* passed; 0 failed;' -Quiet)) {
        throw "Test filter matched no successful tests: $log"
    }
} finally {
    Pop-Location
    if ($Kind -eq 'menu') {
        & python -B -X utf8 $overlay $bundle $src @variant
        if ($LASTEXITCODE) {throw 'Could not remove opt-in test hooks from source.'}
    }
}
