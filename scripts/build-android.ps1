param(
    [string]$Version = "0.4.0",
    [string[]]$Abis = @("arm64-v8a", "armeabi-v7a"),
    [string]$SdkRoot = "D:\android-sdk",
    [switch]$Install
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..").Path
$env:PHILIVE_VERSION = $Version

$ndk = "$SdkRoot\ndk\android-ndk-r27c"
$ndkBin = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:ANDROID_NDK = $ndk
$env:ANDROID_NDK_HOME = $ndk

$env:CC_aarch64_linux_android = "$ndkBin\aarch64-linux-android26-clang.cmd"
$env:CXX_aarch64_linux_android = "$ndkBin\aarch64-linux-android26-clang++.cmd"
$env:AR_aarch64_linux_android = "$ndkBin\llvm-ar.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndkBin\aarch64-linux-android26-clang.cmd"

$env:CC_armv7_linux_androideabi = "$ndkBin\armv7a-linux-androideabi26-clang.cmd"
$env:CXX_armv7_linux_androideabi = "$ndkBin\armv7a-linux-androideabi26-clang++.cmd"
$env:AR_armv7_linux_androideabi = "$ndkBin\llvm-ar.exe"
$env:CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER = "$ndkBin\armv7a-linux-androideabi26-clang.cmd"

Set-Location $root

foreach ($abi in $Abis) {
    $triple = if ($abi -eq "arm64-v8a") { "aarch64-linux-android" } else { "armv7-linux-androideabi" }
    cargo build --release --target $triple -p philive --lib
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    powershell -ExecutionPolicy Bypass -File "$root\platforms\android\build-apk.ps1" -Version $Version -Abi $abi -SdkRoot $SdkRoot
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

if ($Install) {
    $adb = "$SdkRoot\platform-tools\adb.exe"
    & $adb install -r "$root\release\PLC-$Version-android-arm64-v8a.apk"
}
