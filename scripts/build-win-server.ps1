param(
    [string]$Version = "0.4.0",
    [ValidateSet("x86", "x86_64", "arm64")]
    [string]$Arch = "x86_64",
    [switch]$Launch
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

# Build PLS, PLP, and PLR/PLD/PLH in separate cargo invocations to prevent Cargo feature unification
# (keeps server modules out of PLP and keeps player/video modules out of PLS!)
cargo build --release --target $triple -p philive-server
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release --target $triple -p philive-player
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release --target $triple -p philive-renderer -p philive-dashboard -p philive-hub
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$releaseDir = "$root\release"
New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null

$plsOut = "$releaseDir\PLS-$Version-windows-$Arch.exe"
$plrOut = "$releaseDir\PLR-$Version-windows-$Arch.exe"
$pldOut = "$releaseDir\PLD-$Version-windows-$Arch.exe"
$plhOut = "$releaseDir\PLH-$Version-windows-$Arch.exe"
$plpOut = "$releaseDir\PLP-$Version-windows-$Arch.exe"

Copy-Item -Force "$root\target\$triple\release\philive-server.exe" $plsOut
Copy-Item -Force "$root\target\$triple\release\philive-renderer.exe" $plrOut
Copy-Item -Force "$root\target\$triple\release\philive-dashboard.exe" $pldOut
Copy-Item -Force "$root\target\$triple\release\philive-hub.exe" $plhOut
Copy-Item -Force "$root\target\$triple\release\philive-player.exe" $plpOut

Write-Output "STUDIO_BUILD_OK: $plsOut"
Write-Output "STUDIO_BUILD_OK: $plrOut"
Write-Output "STUDIO_BUILD_OK: $pldOut"
Write-Output "STUDIO_BUILD_OK: $plhOut"
Write-Output "STUDIO_BUILD_OK: $plpOut"
if ($Launch) {
    Start-Process -FilePath $plsOut
    Start-Process -FilePath $plrOut
    Start-Process -FilePath $pldOut
}
