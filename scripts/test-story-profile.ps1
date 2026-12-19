# Windows launcher checks; creates only an inert fixture. Does not load a DLL.
param(
    [Parameter(Mandatory=$true)][string]$OutputDirectory,
    [string]$SdkDll = ''
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'story-profile.ps1')
function Require([bool]$Ok, [string]$What) {
    if (-not $Ok) { throw $What }
}

$root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
Require (-not (Test-Path -LiteralPath $root)) 'Use a new fixture directory'
$dir = Join-Path $root 'story-tools'
$null = [IO.Directory]::CreateDirectory($dir)
$env:LOCALAPPDATA = Join-Path $root 'test-appdata'
$old = Join-Path $root 'story-data'
$null = [IO.Directory]::CreateDirectory($old)
[IO.File]::WriteAllText("$old\sentinel", 'previous progress')
[IO.File]::Copy((Join-Path $PSScriptRoot 'story\ViceHook.ini'), "$dir\ViceHook.ini")
if ($SdkDll) {
    [IO.File]::Copy($SdkDll, "$dir\ViceHook.dll")
    foreach ($name in 'ViceConsole.log','ViceHook.log.1','ViceTrace.log.12','LICENSE','NOTICE.md') {
        [IO.File]::WriteAllText((Join-Path $dir $name), '')
    }
    $vars = [ordered]@{ KN_DATA_DIR = (Join-Path $root 'data') }
    Enable-StoryDesktop $root $vars
    Require ($vars.KN_STORY_TOOLS -eq '1' -and $vars.KN_NO_MODS -eq '1') 'Missing flags'
    Require ($vars.KN_DATA_DIR -eq (Join-Path $root 'data')) 'Changed data root'
    Require (-not $vars.Contains('KN_MNK_BINDINGS')) 'Changed bindings'
    Write-Host 'PASS: original SDK, repeat-launch logs and unchanged profile'
    $extra = Join-Path $dir 'Unexpected.asi'
    [IO.File]::WriteAllText($extra, 'inert')
} else {
    [IO.File]::WriteAllText("$dir\ViceHook.dll", 'inert')
}
$vars = [ordered]@{}
$rejected = $false
try { Enable-StoryDesktop $root $vars }
catch { $rejected = $true }
Require ($rejected -and $vars.Count -eq 0) 'Unexpected SDK content must not activate tools'
Write-Host 'PASS: untrusted or invalid module rejected'

$null = [IO.Directory]::CreateDirectory("$root\mods")
[IO.File]::WriteAllText("$root\mods\custom.dll", 'inert')
Enable-StoryDesktop $root $vars
Require ($vars.Count -eq 0) 'Conflict with existing mods'
Require (-not (Test-Path -LiteralPath "$root\save-backups")) 'Made a backup before an effect'
Require (-not (Test-Path -LiteralPath "$root\data")) 'Touched normal data'
Require ([IO.File]::ReadAllText("$old\sentinel") -ceq 'previous progress') 'Changed legacy save'
Write-Host 'PASS: player mods keep priority, no startup migration or backup'
