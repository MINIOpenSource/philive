param(
    [string]$Version = "0.3.1",
    [string[]]$Roles = @("PLC", "PLS", "PLR", "PLD", "PLH", "PLP"),
    [string]$HdcTarget = ""
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..").Path
$env:PHILIVE_VERSION = $Version

$env:OHOS_NDK_HOME = "D:\Huawei\DevEcoStudio\sdk\default\openharmony"
$env:DEVECO_SDK_HOME = "D:\Huawei\DevEcoStudio\sdk"
$env:JAVA_HOME = "D:\Huawei\DevEcoStudio\jbr"
$env:CMAKE = "$root\.cargo\cmake-wrapper.cmd"
$env:CMAKE_TOOLCHAIN_FILE_aarch64_unknown_linux_ohos = "D:/Huawei/DevEcoStudio/sdk/default/openharmony/native/build/cmake/ohos.toolchain.cmake"
$env:CMAKE_GENERATOR = "Ninja"
$env:CMAKE_MAKE_PROGRAM = "D:/Huawei/DevEcoStudio/sdk/default/openharmony/native/build-tools/cmake/bin/ninja.exe"
$env:PATH = "$env:JAVA_HOME\bin;D:\Huawei\DevEcoStudio\tools\node;D:\Huawei\DevEcoStudio\tools\hvigor\bin;D:\Huawei\DevEcoStudio\sdk\default\openharmony\toolchains;$env:PATH"

$ohosLibs = "$root\platforms\ohos\entry\libs\arm64-v8a"
$ohosAssets = "$root\platforms\ohos\entry\src\main\resources\resfile\assets"
$appJsonPath = "$root\platforms\ohos\AppScope\app.json5"
$appStrPath = "$root\platforms\ohos\AppScope\resources\base\element\string.json"
$entryStrPath = "$root\platforms\ohos\entry\src\main\resources\base\element\string.json"
$origAppJson = [System.IO.File]::ReadAllText($appJsonPath)
$origAppStr = [System.IO.File]::ReadAllText($appStrPath)
$origEntryStr = [System.IO.File]::ReadAllText($entryStrPath)

New-Item -ItemType Directory -Force -Path $ohosLibs,$ohosAssets,"$root\release" | Out-Null
robocopy "$root\assets" $ohosAssets /MIR /XF icon.ico *.bak /NFL /NDL /NJH /NJS /NC /NS | Out-Null

$roleConfigs = @{
    "PLC" = @{ Feature = "video,ohos-plc"; Bundle = "org.miniopensource.philive.client";    Label = "PhiLive" }
    "PLS" = @{ Feature = "ohos-pls";       Bundle = "org.miniopensource.philive.server";    Label = "PhiLive Server" }
    "PLR" = @{ Feature = "video,ohos-plr"; Bundle = "org.miniopensource.philive.renderer";  Label = "PhiLive Renderer" }
    "PLD" = @{ Feature = "video,ohos-pld"; Bundle = "org.miniopensource.philive.dashboard"; Label = "PhiLive Dashboard" }
    "PLH" = @{ Feature = "video,ohos-plh"; Bundle = "org.miniopensource.philive.hub";       Label = "PhiLive Hub" }
    "PLP" = @{ Feature = "video,ohos-plp"; Bundle = "org.miniopensource.philive.player";    Label = "PhiLive Player" }
}

try {
    foreach ($role in $Roles) {
        $cfg = $roleConfigs[$role.ToUpper()]
        if (-not $cfg) { throw "Unknown OHOS role: $role" }

        Set-Location "$root\apps\client-core"
        ohrs build --release --arch arm64 -- --no-default-features --features $cfg.Feature
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        Copy-Item -Force "$root\apps\client-core\dist\arm64-v8a\libphilive.so" "$ohosLibs\libphilive.so"

        $newAppJson = $origAppJson -replace "bundleName:\s*'[^']*'", "bundleName: '$($cfg.Bundle)'"
        $newAppJson = $newAppJson -replace "versionName:\s*'[^']*'", "versionName: '$Version'"
        [System.IO.File]::WriteAllText($appJsonPath, $newAppJson, (New-Object System.Text.UTF8Encoding($false)))

        $newAppStr = "{`n  `"string`": [`n    {`n      `"name`": `"app_name`",`n      `"value`": `"$($cfg.Label)`"`n    }`n  ]`n}`n"
        [System.IO.File]::WriteAllText($appStrPath, $newAppStr, (New-Object System.Text.UTF8Encoding($false)))

        $newEntryStr = $origEntryStr -replace '("name":\s*"EntryAbility_label",\s*"value":\s*)"[^"]*"', "`$1`"$($cfg.Label)`""
        [System.IO.File]::WriteAllText($entryStrPath, $newEntryStr, (New-Object System.Text.UTF8Encoding($false)))

        Set-Location "$root\platforms\ohos"
        hvigorw assembleHap --no-daemon
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        $hap = "$root\release\$($role.ToUpper())-$Version-ohos-arm64.hap"
        Copy-Item -Force "$root\platforms\ohos\entry\build\default\outputs\default\entry-default-unsigned.hap" $hap
        Write-Output "OHOS_BUILD_OK: $hap"

        if ($HdcTarget) {
            $hdc = "D:\Huawei\DevEcoStudio\sdk\default\openharmony\toolchains\hdc.exe"
            & $hdc tconn $HdcTarget
            & $hdc -t $HdcTarget file send $hap "/storage/media/100/local/files/Docs/Download/$($role.ToUpper())-$Version-ohos-arm64.hap"
        }
    }
} finally {
    [System.IO.File]::WriteAllText($appJsonPath, $origAppJson, (New-Object System.Text.UTF8Encoding($false)))
    [System.IO.File]::WriteAllText($appStrPath, $origAppStr, (New-Object System.Text.UTF8Encoding($false)))
    [System.IO.File]::WriteAllText($entryStrPath, $origEntryStr, (New-Object System.Text.UTF8Encoding($false)))
    Set-Location $root
}
