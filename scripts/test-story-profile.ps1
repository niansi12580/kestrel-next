# Local regression tests. Use a new output folder; no title, SDK, or real saves.
param([Parameter(Mandatory=$true)][string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'story-profile.ps1')

function Require([bool]$Ok, [string]$What) {
    if (-not $Ok) { throw $What }
}
function Seed([string]$Name, [string]$Value) {
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Name))
    [IO.File]::WriteAllText($Name, $Value)
}
$base = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
Require (-not (Test-Path -LiteralPath $base)) 'Use a new fixture directory'
$blank = Join-Path $base ('portable ' + [char]0x6D4B + [char]0x8BD5)
$normal = Join-Path $base 'daily'
$side = Join-Path $base 'side'

Seed "$blank\controls.ini" 'stock'
Initialize-StoryCopy $blank $blank $base
Require (Test-Path -LiteralPath "$blank\story-data\7952987A\saves" -PathType Container) 'No save root'
Require (Test-Path -LiteralPath "$blank\story-data\7952987A\storage" -PathType Container) 'No storage root'
Require (-not (Test-Path -LiteralPath "$blank\story-data\bindings.ini")) 'Spurious bindings'
Require (-not (Test-Path -LiteralPath "$blank\data")) 'Wrote normal data'
Require ([IO.File]::ReadAllText("$blank\story-data\game_dir.txt") -ceq $base) 'Explicit game path'
Seed "$blank\bindings.ini" 'later'
Seed "$blank\story-data\controls.ini" 'private'
Initialize-StoryCopy $blank $blank
Require (-not (Test-Path -LiteralPath "$blank\story-data\bindings.ini")) 'Merged later bindings'
Require ([IO.File]::ReadAllText("$blank\controls.ini") -ceq 'stock') 'Normal controls changed'
Require ([IO.File]::ReadAllText("$blank\story-data\controls.ini") -ceq 'private') 'Reset private controls'
Write-Host 'PASS: first use in one folder, no settings, bindings or save required'

$null = [IO.Directory]::CreateDirectory($side)
foreach ($file in 'controls.ini','bindings.ini','game_dir.txt','data\7952987A\settings.ini',
        'data\7952987A\saves\slot\manifest','data\7952987A\storage\slot') {
    Seed (Join-Path $normal $file) $file
}
$original = "$normal\data\7952987A\saves\slot\manifest"
$private = "$side\story-data\7952987A\saves\slot\manifest"
Initialize-StoryCopy $side $normal
Require ((Get-StoryDigest $original) -eq (Get-StoryDigest $private)) 'Initial copy'
Require ([IO.File]::ReadAllText("$side\story-data\bindings.ini") -ceq 'bindings.ini') 'Custom bindings'
Seed $private 'advanced'
Seed $original 'another session'
Initialize-StoryCopy $side $normal
Require ([IO.File]::ReadAllText($private) -ceq 'advanced') 'Private save lost'
Require ([IO.File]::ReadAllText($original) -ceq 'another session') 'Original save lost'
Seed "$side\story-data\.story-copy-v1" 'wrong'
$rejected = $false
try { Initialize-StoryCopy $side $normal }
catch {
    if (-not $_.Exception.Message.Contains('Invalid story-data marker')) { throw }
    $rejected = $true
}
Require $rejected 'Invalid marker accepted'
Require ([IO.File]::ReadAllText($private) -ceq 'advanced') 'Unmarked save changed'
Write-Host 'PASS: separate installation, save isolation, no overwrite or merge'
