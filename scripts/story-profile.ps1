# Optional packaged F10 integration. This file never reads or writes saves.
# Failure here disables only the tools, not the normal desktop launcher.
# Do not rely on module auto-loading: Windows PowerShell launched from an
# embedded shell can inherit a different PSModulePath.
function Get-StoryDigest([string]$Path) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($Path)
        try { return [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '') }
        finally { $stream.Dispose() }
    } finally { $hash.Dispose() }
}

function Assert-StoryLocal([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or
        (-not $item.PSIsContainer -and $item.LinkType -eq 'HardLink')) {
        throw "Unexpected link in story component: $Path"
    }
}

function Test-StoryKit([string]$Root) {
    $dir = Join-Path $Root 'story-tools'
    $dll = Join-Path $dir 'ViceHook.dll'
    $ini = Join-Path $dir 'ViceHook.ini'
    foreach ($path in $Root,$dir,$dll,$ini) { Assert-StoryLocal $path }
    if ((Get-StoryDigest $dll) -ne '99c7584c4381bf463f88f0ce6383a20e886876a850101d4ae8f1b9108a49a8ef') {
        throw 'This profile requires the original ViceHook 0.15.0 DLL.'
    }
    $config = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($ini)).Replace("`r`n", "`n")
    if ($config -cne "[keys]`nconsole_key=none`nreload_key=none`n[pipe]`non=0`n[overlay]`nin_frame=0`n") {
        throw 'Unexpected ViceHook.ini settings.'
    }
    # Match the Rust check in story/sdk.rs. ViceConsole.log is written on
    # first use even with console_key=none. Rotations must end in digits.
    $allowed = '\A(?:LICENSE|NOTICE\.md|ViceHook(?:\.dll|\.ini|-crash\.txt)|Vice(?:Hook|Console|Trace)\.log(?:\.[0-9]+)?)\z'
    foreach ($file in (Get-ChildItem -LiteralPath $dir -Force)) {
        Assert-StoryLocal $file.FullName
        if ($file.PSIsContainer -or $file.Name -notmatch $allowed) {
            throw "Unexpected file in story-tools: $($file.Name). Keep only the packaged SDK and its own logs."
        }
    }
}

function Test-StoryDesktop([string]$Root) {
    # Custom mod users keep their normal loader. Never mix the packaged
    # SDK with a second plugin loader or silently turn existing mods off.
    $folders = @((Join-Path $Root 'mods'), (Join-Path $Root 'bin\mods'))
    if ($env:LOCALAPPDATA) {
        $folders += Join-Path $env:LOCALAPPDATA 'kestrel-next\mods'
        $folders += Join-Path $env:LOCALAPPDATA 'larp\mods'
    }
    foreach ($dir in $folders) {
        if ((Test-Path -LiteralPath $dir -PathType Container) -and
            (Get-ChildItem -LiteralPath $dir -File -Force -ErrorAction Stop |
             Where-Object { $_.Extension -in '.asi', '.dll' } | Select-Object -First 1)) {
            Write-Host '  [F10] Using your existing mod loader. Built-in story tools disabled.' -ForegroundColor Yellow
            return $false
        }
    }
    Test-StoryKit $Root
    return $true
}

function Enable-StoryDesktop([string]$Root, [System.Collections.IDictionary]$Variables) {
    if (-not (Test-StoryDesktop $Root)) { return }
    Get-ChildItem Env:VICEHOOK_*, Env:LARP_STORY_TOOLS, Env:LARP_NO_MODS -ErrorAction SilentlyContinue | ForEach-Object {
        Remove-Item -LiteralPath ("Env:" + $_.Name) -ErrorAction SilentlyContinue
    }
    $Variables['KN_STORY_TOOLS'] = '1'
    $Variables['KN_NO_MODS'] = '1'
    Write-Host '  [F10] Cheats | offline only | current save | backup before first use | effects off' -ForegroundColor Cyan
}
