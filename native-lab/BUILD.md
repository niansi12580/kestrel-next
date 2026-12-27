# Windows Native · v0.40.0 build notes

These steps build Kestrel's runtime and renderer, not a game from source.
For a normal installation, use the [Windows release](https://github.com/niansi12580/kestrel-next/releases/tag/v0.40.0).
The laboratory and parity launchers are **not** the public launcher.

## Sources

- Check out [Kestrel-Next v0.40.0](https://github.com/niansi12580/kestrel-next/tree/v0.40.0).
  The Kestrel integration lives in `integrate.py`, the other overlay files in
  this directory, `port/` and the Classic modules in the repository. For example,
  the offline story tools, OpenXR modules and controls are sourced here at build time.
- Use the [Darner v2026.12.26.01 source archive](https://git.gtahub.st/TrustNo1/Darner/archive/v2026.12.26.01.zip)
  at commit `152ae6a23800b91e039241df7e32b7eddcfc1a79`, derived from Hustler,
  CNF's larp and LarpCity. SHA-256:
  `dfd050240dc9271c846865db71269375d1160a9e9580cdf9624ddee84dce55ee`.
  The exact archive is checked before materializing sources. See the
  [notices](../THIRD-PARTY-NOTICES.md) for attribution and component terms.
- `port/windows.py` applies the portable Windows changes after the desktop and
  VR overlays. The three dependencies outside the nested Cargo workspace are
  included under relative package paths for stable builds. Runtime downloads,
  automatic driver profile writes, online play and general mod loading are not
  part of this Native configuration. The launcher chooses a compatible local
  device before building the player's pack; NVIDIA takes the default pack
  target, RDNA2 takes `--rdna2` and newer supported Radeons take `--amd`.

## Build on Windows x64

Use MSVC x64 build tools, Windows SDK with x64 DXC (default 10.0.26100.0),
Python 3.11+, PowerShell 7.2+, Git and Rust 1.98.1 for x86_64-pc-windows-msvc.
The launcher itself works on Windows PowerShell 5.1. The binary target is x86-64-v3.
Build outside any installation, game or source tree. Do not reuse a lab build root.

From the repository root, supply a **new** `$Build` and the downloaded
`$Archive`. Stop at any nonzero exit code. The two fetch commands for the
backend and one for Classic can be skipped if all dependencies are cached.

```powershell
$Target = 'x86_64-pc-windows-msvc'
$Src = (Resolve-Path .\native-lab).Path
New-Item -ItemType Directory -Path "$Build\tmp" -ErrorAction Stop
Copy-Item -LiteralPath $Archive -Destination "$Build\tmp\Darner-source.zip"
python -B -X utf8 "$Src\integrate.py" "$Build\tmp\Darner-source.zip" "$Build\upstream" --windows-release
cargo +1.98.1 fetch --locked --target $Target
cargo +1.98.1 fetch --locked --target $Target --manifest-path "$Build\upstream\Cargo.toml"
cargo +1.98.1 fetch --locked --target $Target --manifest-path "$Build\upstream\native\Cargo.toml"
foreach ($kind in 'pack','native') {
    pwsh -NoProfile -File "$Src\Build-Backend.ps1" -WindowsRelease -Build $Build -Kind $kind -Jobs 5
    if ($LASTEXITCODE) { throw "Failed: $kind" }
}
$env:CARGO_TARGET_DIR = "$Build\classic"
$env:KN_COMMIT = git rev-parse --short=12 HEAD
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_ENCODED_RUSTFLAGS = @('-C','target-cpu=x86-64-v3',("--remap-path-prefix="+$env:USERPROFILE+"\.cargo\registry\src=cargo-registry")) -join [char]31
cargo +1.98.1 rustc --release --locked --offline -p kestrel-next --bin kestrel-next -- -C link-arg=/Brepro
```

The release build writes the generated-source hashes to `overlay-manifest.json`.
Do not edit generated files or keep them under version control. Before changing an
overlay, keep the source archive; a new upstream archive requires a separate review.
No player files are required to compile the runtime.

## Packaging and checks

Supply `$Previous`, the official [v0.30.2 portable ZIP](https://github.com/niansi12580/kestrel-next/releases/download/v0.30.2/Kestrel-Next-v0.30.2-win64.zip),
SHA-256 `a6a4b33f99ba58eda7467aaa622dd51d660b4d271d8fcb090e0cf58507cca9d8`.
It is the fixed input for the unchanged Classic shader replacements and redistributables;
the old EXE, docs and launchers are not reused. The manifest, new programs, defaults,
scripts and notices come from source and build outputs. The packager never walks a
live game or player folder.

```powershell
Push-Location $Src
try {
    python -B -X utf8 test_lab.py -v
    python -B -X utf8 -m unittest port.test_windows
    foreach ($ps in 'powershell.exe','pwsh.exe') {
        $scratch = Join-Path $Build ("tmp\keys-" + [guid]::NewGuid().ToString('N'))
        & $ps -NoProfile -File ..\scripts\test-native-input-profile.ps1 -OutputDirectory $scratch
        if ($LASTEXITCODE) { throw "Keyboard profile test failed: $ps" }
    }
    python -B -X utf8 -m port.distribute $Build "$Build\classic\release\kestrel-next.exe" $Previous "$Build\distribution"
} finally { Pop-Location }
```

The v0.40.0 keyboard reissue uses `port/kbm.py` in the Windows release overlay.
The desktop-only tests exercise the original automatic stick detector, wheel
handoff, driver combinations, pressure dial and multilingual F10 controls.
The ZIP includes templates under `native/defaults/`, never live INIs. To check
an in-place update, use a separate prepared copy of the first release. Verify
that `-PrepareOnly` reports `reusing both` and `Kestrel keyboard v1`, custom
files stay unchanged and subsequent launches leave the new profile alone.

Extract the ZIP to a new writable folder. The four launchers are listed in
[the README](../README.md). Use `-DryRun` first and `-PrepareOnly` for the
two Native profiles with your own `-GameDir`. Check that a second preparation
reports a warm cache. No local `Kestrel-Native.exe`, `render.pack`, `render.pipelines`,
driver cache, logs or progress may be redistributed. A first installation without
compatible previous draw descriptions starts with compute entries; actual graphics
states are learned locally as the game requests them.

For an existing isolated QA fixture, compile tests in a **separate** build root
with `-WindowsRelease -Kind test-compile` and run
`python -B -X utf8 -m port.verify $TestBuild $Lab --windows-release --cycles 3`
from this directory. These checks use private copies, an offscreen D3D12 path and
an in-process OpenXR test double. They are not gameplay or headset acceptance.
If you test in a release build root, rebuild with `-WindowsRelease -Kind native`
before packaging to remove the test-only overlay. See the [Chinese technical notes](BUILD.zh-CN.md)
for the earlier A/B fixture protocol.
