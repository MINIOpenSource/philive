param(
    [string]$Version = "0.4.0",
    [ValidateSet("x86", "x86_64", "arm64")]
    [string]$Arch = "x86_64"
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..").Path
$env:PHILIVE_VERSION = $Version
Set-Location $root

$triple = switch ($Arch) {
    "x86"    { "i686-pc-windows-msvc" }
    "x86_64" { "x86_64-pc-windows-msvc" }
    "arm64"  { "aarch64-pc-windows-msvc" }
}

cargo build --release --target $triple -p philive-unified
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$releaseDir = "$root\release"
New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null

$outPath = "$releaseDir\PLU-$Version-windows-$Arch.exe"
Copy-Item -Force "$root\target\$triple\release\philive-unified.exe" $outPath
Write-Output "PLU_BUILD_OK: $outPath"
