# Optional, offline packaging step for a Windows source build. No downloads.
# Get streamline-sdk-v2.14.16.zip from the official NVIDIA-RTX/Streamline
# release. Keep the SDK terms alongside the production runtime.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $SdkZip,
    [Parameter(Mandatory)] [string] $Bin
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$expected = '32041e51db0cab709a271b72a352281b690c2abbd669a827809401a5dd23956b'
$dir = Get-Item -LiteralPath $Bin
if (-not $dir.PSIsContainer -or $dir.PSProvider.Name -ne 'FileSystem' -or
    ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Bin must be an existing, non-linked directory'
}
$dest = Join-Path $dir.FullName 'streamline'
if (Test-Path -LiteralPath $dest) { throw 'Use a clean bin directory. Existing runtime not changed.' }
$files = @(
    'bin/x64/sl.interposer.dll', 'bin/x64/sl.common.dll', 'bin/x64/sl.dlss_g.dll',
    'bin/x64/sl.reflex.dll', 'bin/x64/sl.pcl.dll',
    'bin/x64/nvngx_dlss.dll', 'bin/x64/nvngx_dlssg.dll',
    'bin/x64/nvngx_dlss.license.txt', 'bin/x64/reflex.license.txt',
    'license.txt', '3rd-party-licenses.md'
)
$stream = [IO.File]::OpenRead((Get-Item -LiteralPath $SdkZip).FullName)
try {
    if ((Get-FileHash -Algorithm SHA256 -InputStream $stream).Hash -ne $expected) {
        throw 'Expected the original NVIDIA Streamline 2.14.16 SDK zip'
    }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $true)
    try {
        $stage = Join-Path $dir.FullName ('.streamline-' + [guid]::NewGuid().ToString('N'))
        $null = New-Item -ItemType Directory -Path $stage
        foreach ($entry in $files) {
            $file = Join-Path $stage ([IO.Path]::GetFileName($entry))
            [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($entry), $file, $false)
            if ($file.EndsWith('.dll')) {
                $sig = Get-AuthenticodeSignature -LiteralPath $file
                if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'NVIDIA Corporation') {
                    throw "Invalid production signature: $entry"
                }
            }
        }
        # Rename within the chosen directory only. Never replace a user's runtime.
        Rename-Item -LiteralPath $stage -NewName 'streamline' -ErrorAction Stop
        Write-Output 'Streamline 2.14.16 production runtime ready (7 DLLs and 4 notices).'
    } finally { $zip.Dispose() }
} finally { $stream.Dispose() }
