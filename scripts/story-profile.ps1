# Private offline profile. Dot-sourced by start-kestrel-next.ps1 only for -StoryTools.
# The two profiles can share derived assets and logs, never writable saves or
# input settings. Existing private progress always wins over the original.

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
        throw "Unexpected link in story profile: $Path"
    }
}

function Get-StoryFiles([string]$Path) {
    Assert-StoryLocal $Path
    foreach ($item in (Get-ChildItem -Force -LiteralPath $Path -ErrorAction Stop)) {
        Assert-StoryLocal $item.FullName
        if ($item.PSIsContainer) { Get-StoryFiles $item.FullName }
        else { $item.FullName }
    }
}

function Get-StorySources([string]$Source) {
    Assert-StoryLocal $Source
    $data = Join-Path $Source 'data'
    $title = Join-Path $data '7952987A'
    $files = [ordered]@{}
    $files['controls.ini'] = Join-Path $Source 'controls.ini'
    foreach ($name in 'bindings.ini', 'game_dir.txt') {
        $path = Join-Path $Source $name
        if (Test-Path -LiteralPath $path) { $files[$name] = $path }
    }
    # New installations may have no custom bindings or save slots yet.
    if (Test-Path -LiteralPath $data) { Assert-StoryLocal $data }
    if (Test-Path -LiteralPath $title) {
        Assert-StoryLocal $title
        foreach ($name in 'settings.ini', '.f10-defaults-seeded') {
            $path = Join-Path $title $name
            if (Test-Path -LiteralPath $path) { $files['7952987A\' + $name] = $path }
        }
        foreach ($name in 'saves', 'storage') {
            $dir = Join-Path $title $name
            if (Test-Path -LiteralPath $dir) {
                foreach ($path in (Get-StoryFiles $dir)) {
                    $files['7952987A' + $path.Substring($title.Length)] = $path
                }
            }
        }
    }
    foreach ($path in $files.Values) {
        Assert-StoryLocal $path
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Expected a file: $path" }
    }
    return $files
}

function Assert-StoryCopy([string]$Path) {
    # Never treat an arbitrary existing folder as a private playthrough.
    Assert-StoryLocal $Path
    $marker = Join-Path $Path '.story-copy-v1'
    Assert-StoryLocal $marker
    if ([IO.File]::ReadAllText($marker).Trim() -cne 'Kestrel story save copy v1') {
        throw 'Invalid story-data marker. No files changed.'
    }
    $null = Get-StoryFiles $Path
    if (-not (Test-Path -LiteralPath (Join-Path $Path 'controls.ini') -PathType Leaf)) {
        throw 'Missing story-data\controls.ini. Restore it from your backup.'
    }
}

function Initialize-StoryCopy([string]$Root, [string]$Source, [string]$SelectedGame = '') {
    Assert-StoryLocal $Root
    $dest = Join-Path $Root 'story-data'
    $tag = 'Kestrel story save copy v1'
    if (Test-Path -LiteralPath $dest) {
        Assert-StoryCopy $dest
        return
    }

    # Build the copy on the same volume, verify every byte and recheck the
    # source list before publishing. No deletes and no merge/overwrite path.
    $files = Get-StorySources $Source
    $tmp = Join-Path $Root ('.story-copy-' + [guid]::NewGuid().ToString('N'))
    $null = [IO.Directory]::CreateDirectory($tmp)
    foreach ($name in 'saves', 'storage') {
        $null = [IO.Directory]::CreateDirectory((Join-Path $tmp ('7952987A\' + $name)))
    }
    foreach ($key in $files.Keys) {
        $out = Join-Path $tmp $key
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out))
        [IO.File]::Copy($files[$key], $out, $false)
    }
    $after = Get-StorySources $Source
    if ($files.Count -ne $after.Count) { throw 'Source changed during story copy.' }
    foreach ($key in $files.Keys) {
        if (-not $after.Contains($key)) { throw 'Source changed during story copy.' }
        $a = Get-StoryDigest $after[$key]
        $b = Get-StoryDigest (Join-Path $tmp $key)
        if (-not $a -or $a -ne $b) { throw 'Story copy failed verification.' }
    }
    if (-not $files.Contains('game_dir.txt') -and $SelectedGame) {
        [IO.File]::WriteAllText((Join-Path $tmp 'game_dir.txt'), $SelectedGame, [Text.UTF8Encoding]::new($false))
    }
    [IO.File]::WriteAllText((Join-Path $tmp '.story-copy-v1'), $tag, [Text.Encoding]::ASCII)
    [IO.Directory]::Move($tmp, $dest)
    Write-Host "  [Story] Verified $($files.Count) private files. No sync back." -ForegroundColor Cyan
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
            throw "Unexpected file in story-tools: $($file.Name). Use a clean private SDK directory."
        }
    }
}
