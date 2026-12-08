# Packages a Windows release build as dist/ARCHIVE.zip, holding ARCHIVE/dukcut.exe,
# README.md, docs and licenses, with its checksum in dist/ARCHIVE.zip.sha256.
#
#   scripts/package-windows.ps1 BINARY FFMPEG_PREFIX ARCHIVE
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Prefix,
    [Parameter(Mandatory = $true)][string]$Archive
)

$ErrorActionPreference = "Stop"

$Stage = Join-Path "dist" $Archive
if (Test-Path -LiteralPath $Stage) {
    Remove-Item -LiteralPath $Stage -Recurse -Force
}
New-Item -ItemType Directory -Path $Stage -Force | Out-Null

Copy-Item -LiteralPath $Binary -Destination (Join-Path $Stage "dukcut.exe")
Copy-Item -LiteralPath "README.md" -Destination $Stage
Copy-Item -LiteralPath "docs" -Destination (Join-Path $Stage "docs") -Recurse
Copy-Item -LiteralPath (Join-Path $Prefix "share\licenses") -Destination (Join-Path $Stage "licenses") -Recurse
Copy-Item -LiteralPath "LICENSE" -Destination (Join-Path $Stage "licenses\dukcut-LICENSE")

$ZipPath = Join-Path "dist" "$Archive.zip"
if (Test-Path -LiteralPath $ZipPath) {
    Remove-Item -LiteralPath $ZipPath -Force
}
Compress-Archive -Path $Stage -DestinationPath $ZipPath -CompressionLevel Optimal

$Hash = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
[System.IO.File]::WriteAllText(
    (Join-Path (Resolve-Path "dist").Path "$Archive.zip.sha256"),
    "$Hash  $Archive.zip`n"
)

Get-ChildItem -LiteralPath "dist"
