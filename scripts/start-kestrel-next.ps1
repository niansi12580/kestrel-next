# Kestrel-Next Portable Launcher
# Extracts and runs completely self-contained from its own directory (cache\, data\, logs\, mods\).

[CmdletBinding()]
param(
    [string]$GameDir = '',
    [string]$TitleExe = '',
    [ValidateSet('series-s', 'series-x')]
    [string]$Console = 'series-s',
    [switch]$SeriesS,
    [switch]$SeriesX,
    [switch]$DryRun,
    [switch]$NoRecomp,
    [switch]$Gamepad,
    [string]$Resolution = '1920x1080',
    [ValidateSet('windowed', 'borderless', 'fullscreen')]
    [string]$DisplayMode = 'borderless',
    [string]$Language = 'zh-CN',
    [string]$Cores = 'fast',
    [string]$FramePriority = 'highest',
    [string]$PipelineHold = 'drawn',
    [string]$PipelineWaitMs = '8',
    [string]$PreloadThreads = '12',
    [string]$DStorageWorkers = '8',
    [string]$DStorageStagingMb = '64',
    [string]$DStorageCacheGb = '24',
    [ValidateSet('auto', 'mnk', 'pad')]
    [string]$Controls = 'mnk',
    [ValidateSet('auto', 'playstation', 'keys', 'xbox')]
    [string]$Prompts = 'keys',
    [string]$MouseSens = '',
    [string]$LogFilter = 'info'
)

$ErrorActionPreference = 'Stop'

if ($SeriesS -and $SeriesX) {
    throw 'Cannot specify both -SeriesS and -SeriesX.'
}
$effectiveConsole = if ($SeriesX) { 'series-x' } elseif ($SeriesS) { 'series-s' } else { $Console }
$recompValue = if ($NoRecomp) { '0' } else { '1' }

$RuntimeRoot = $PSScriptRoot
if ((Split-Path -Leaf $RuntimeRoot) -ieq 'scripts' -and -not (Test-Path -LiteralPath (Join-Path $RuntimeRoot 'bin\kestrel-next.exe'))) {
    $ParentRoot = Split-Path -Parent $RuntimeRoot
    if (Test-Path -LiteralPath (Join-Path $ParentRoot 'bin\kestrel-next.exe')) {
        $RuntimeRoot = $ParentRoot
    }
}

$BinDir           = Join-Path $RuntimeRoot 'bin'
$ExePath          = Join-Path $BinDir 'kestrel-next.exe'
$ShaderReplaceDir = Join-Path $BinDir 'shader-replace'
$FsrDir           = Join-Path $BinDir 'fsr'
$CacheDir         = Join-Path $RuntimeRoot 'cache'
$TempDir          = Join-Path $CacheDir 'temp'
$DataDir          = Join-Path $RuntimeRoot 'data'
$LogsDir          = Join-Path $RuntimeRoot 'logs'
$ModsDir          = Join-Path $RuntimeRoot 'mods'
$ControlsIni      = Join-Path $RuntimeRoot 'controls.ini'
$GameDirFile      = Join-Path $RuntimeRoot 'game_dir.txt'

foreach ($dir in $CacheDir, $TempDir, $DataDir, $LogsDir, $ModsDir) {
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
}

if (-not (Test-Path -LiteralPath $ExePath)) {
    Write-Host "Missing runtime executable: $ExePath" -ForegroundColor Red
    exit 1
}

# Resolve game directory: parameter -> env -> game_dir.txt -> GUI folder picker
if (-not $GameDir -and $env:LARP_GAME_DIR) {
    $GameDir = $env:LARP_GAME_DIR
}
if (-not $GameDir -and (Test-Path -LiteralPath $GameDirFile)) {
    $GameDir = (Get-Content -LiteralPath $GameDirFile -Raw -Encoding UTF8).Trim()
}
if (-not $GameDir -or -not (Test-Path -LiteralPath $GameDir)) {
    Add-Type -AssemblyName System.Windows.Forms
    $dlg = New-Object System.Windows.Forms.FolderBrowserDialog
    $dlg.Description = 'Select your Xbox Series game folder (containing MicrosoftGame.Config or main .exe)'
    $dlg.ShowNewFolderButton = $false
    if ($dlg.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK -or -not $dlg.SelectedPath) {
        Write-Host 'No game directory selected. Exiting.' -ForegroundColor Yellow
        exit 1
    }
    $GameDir = $dlg.SelectedPath
    [System.IO.File]::WriteAllText($GameDirFile, $GameDir, [System.Text.UTF8Encoding]::new($false))
}

# Resolve target Scarlett executable from MicrosoftGame.Config or largest PE in $GameDir
if (-not $TitleExe) {
    $cfgPath = Join-Path $GameDir 'MicrosoftGame.Config'
    if (Test-Path -LiteralPath $cfgPath) {
        try {
            [xml]$xml = Get-Content -LiteralPath $cfgPath -Raw -Encoding UTF8
            $node = $xml.SelectNodes('//Executable') | Where-Object {
                $_.TargetDeviceFamily -eq 'Scarlett' -and $_.IsDevOnly -ne 'true' -and $_.Name
            } | Select-Object -First 1
            if ($node) {
                $candidate = Join-Path $GameDir $node.Name
                if (Test-Path -LiteralPath $candidate) {
                    $TitleExe = $candidate
                }
            }
        } catch {}
    }
    if (-not $TitleExe) {
        $largest = Get-ChildItem -LiteralPath $GameDir -Filter '*.exe' -File -ErrorAction SilentlyContinue |
            Sort-Object Length -Descending | Select-Object -First 1
        if ($largest) {
            $TitleExe = $largest.FullName
        }
    }
}

if (-not $TitleExe -or -not (Test-Path -LiteralPath $TitleExe)) {
    Write-Host "Could not locate a target executable inside: $GameDir" -ForegroundColor Red
    exit 1
}

Get-ChildItem Env:LARP_*, Env:DARNER_*, Env:VICTORY_*, Env:KESTREL_* -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item -LiteralPath ("Env:" + $_.Name) -ErrorAction SilentlyContinue
}

$effectiveControls = if ($Gamepad -and -not $PSBoundParameters.ContainsKey('Controls')) { 'auto' } else { $Controls }
$effectivePrompts  = if ($Gamepad -and -not $PSBoundParameters.ContainsKey('Prompts'))  { 'auto' } else { $Prompts }

$envVars = [ordered]@{
    LARP_GAME_DIR            = $GameDir
    LARP_CACHE_DIR           = $CacheDir
    LARP_DATA_DIR            = $DataDir
    LARP_SHADER_REPLACE      = $ShaderReplaceDir
    LARP_DISPLAY_MODE        = $DisplayMode
    LARP_PIPELINE_HOLD       = $PipelineHold
    LARP_PIPELINE_WAIT_MS    = $PipelineWaitMs
    LARP_PRELOAD_THREADS     = $PreloadThreads
    LARP_DSTORAGE_WORKERS    = $DStorageWorkers
    LARP_DSTORAGE_STAGING_MB = $DStorageStagingMb
    LARP_DSTORAGE_CACHE_GB   = $DStorageCacheGb
    LARP_CORES               = $Cores
    LARP_FRAME_PRIORITY      = $FramePriority
    LARP_RECOMP              = $recompValue
    LARP_CONTROLS            = $effectiveControls
    LARP_PROMPTS             = $effectivePrompts
    LARP_FSR_VERSION         = '3'
    LARP_FSR_FG_VERSION      = '3.1'
    LARP_LOG                 = $LogFilter
}
if (Test-Path -LiteralPath $FsrDir)      { $envVars['LARP_FSR_PATH']     = $FsrDir }
if (Test-Path -LiteralPath $ControlsIni) { $envVars['LARP_CONTROLS_INI'] = $ControlsIni }
if ($MouseSens)                          { $envVars['LARP_MOUSE_SENS']   = $MouseSens }
if ($PSBoundParameters.ContainsKey('Resolution') -and $Resolution) {
    $envVars['LARP_RESOLUTION'] = $Resolution
}

foreach ($k in $envVars.Keys) {
    Set-Item -LiteralPath ("Env:" + $k) -Value $envVars[$k]
}
$env:TEMP = $TempDir
$env:TMP  = $TempDir

$cliArgs = [System.Collections.Generic.List[string]]::new()
if ($Language) {
    $cliArgs.Add('--lang')
    $cliArgs.Add($Language)
}
$cliArgs.Add('run')
$cliArgs.Add($TitleExe)
$cliArgs.Add('--console')
$cliArgs.Add($effectiveConsole)
if (-not $DryRun) {
    $cliArgs.Add('--execute')
}

$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
if ($DryRun) {
    $dryLog = Join-Path $LogsDir "dryrun-$stamp.log"
    $ErrorActionPreference = 'Continue'
    & $ExePath @cliArgs 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $dryLog
    exit $LASTEXITCODE
}

$errLog = Join-Path $LogsDir "play-$stamp.log"
$outLog = Join-Path $LogsDir "stdout-$stamp.log"
$quotedArgs = ($cliArgs | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '

Write-Host ''
Write-Host "  Starting Kestrel-Next ($effectiveConsole, RECOMP=$recompValue)..." -ForegroundColor Cyan
Write-Host "  Hotkeys: F10 = Settings Menu | F9 = Perf/Hardware HUD | F7 = First-Person | F6 = Mouse Lock | [ / ] = Sens | Alt+Enter = Borderless"
Write-Host "  Log    : $errLog"
Write-Host ''

$proc = Start-Process -FilePath $ExePath -ArgumentList $quotedArgs `
    -WorkingDirectory $RuntimeRoot `
    -RedirectStandardOutput $outLog `
    -RedirectStandardError $errLog `
    -WindowStyle Normal -PassThru
$proc.WaitForExit()
exit $proc.ExitCode
