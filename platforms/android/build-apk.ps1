param(
    [string]$Version = "0.3.0",
    [ValidateSet("arm64-v8a", "armeabi-v7a")]
    [string]$Abi = "arm64-v8a",
    [string]$SdkRoot = "D:\android-sdk",
    [string]$BuildTools = "35.0.0",
    [string]$Platform = "android-35"
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path "$PSScriptRoot\..\..").Path
$projDir = $PSScriptRoot
$outDir = "$projDir\build-$Abi"
$bt = "$SdkRoot\build-tools\$BuildTools"
$androidJar = "$SdkRoot\platforms\$Platform\android.jar"

$deveco = if (Test-Path "D:\Huawei\DevEcoStudio") { "D:\Huawei\DevEcoStudio" } else { "D:\Huawei\DevEco Studio" }
$jbrBin = "$deveco\jbr\bin"
$javac = if (Get-Command javac -ErrorAction SilentlyContinue) { (Get-Command javac).Source } else { "$jbrBin\javac.exe" }
$keytool = if (Get-Command keytool -ErrorAction SilentlyContinue) { (Get-Command keytool).Source } else { "$jbrBin\keytool.exe" }
$javaHome = Split-Path (Split-Path $javac)
$env:JAVA_HOME = $javaHome
$env:PATH = "$javaHome\bin;$env:PATH"

$triple = if ($Abi -eq "arm64-v8a") { "aarch64-linux-android" } else { "armv7-linux-androideabi" }
$sysrootTriple = if ($Abi -eq "arm64-v8a") { "aarch64-linux-android" } else { "arm-linux-androideabi" }

$soSrc = "$repoRoot\target\$triple\release\libphilive.so"
if (-not (Test-Path $soSrc)) {
    throw "Missing $soSrc — compile libphilive.so for $triple first!"
}

if (Test-Path $outDir) { Remove-Item -Recurse -Force $outDir }
New-Item -ItemType Directory -Force -Path "$outDir\res_flat", "$outDir\classes", "$outDir\dex" | Out-Null

$manifestText = [System.IO.File]::ReadAllText("$projDir\AndroidManifest.xml")
$manifestText = $manifestText -replace 'android:versionName="[^"]*"', "android:versionName=`"$Version`""
$tmpManifest = "$outDir\AndroidManifest.xml"
[System.IO.File]::WriteAllText($tmpManifest, $manifestText, (New-Object System.Text.UTF8Encoding($false)))

& "$bt\aapt2.exe" compile --dir "$projDir\res" -o "$outDir\res_flat\res.zip"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& "$bt\aapt2.exe" link `
    -I $androidJar `
    --manifest $tmpManifest `
    -R "$outDir\res_flat\res.zip" `
    --java "$outDir\gen" `
    -o "$outDir\base.apk"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$javaFiles = @(
    "$projDir\src\moe\mivik\inputbox\InputBox.java",
    "$projDir\src\quad_native\QuadNative.java",
    "$projDir\src\org\miniopensource\philive\client\MainActivity.java"
)
& $javac --release 11 -classpath $androidJar -d "$outDir\classes" @javaFiles
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$classFiles = Get-ChildItem -Recurse -Filter "*.class" "$outDir\classes" | ForEach-Object { $_.FullName }
$extraJars = Get-ChildItem -Filter "*.jar" "$projDir\libs" -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName }
& "$bt\d8.bat" --lib $androidJar --min-api 26 --output "$outDir\dex" @classFiles @extraJars
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ndkDir = if ($env:ANDROID_NDK_HOME -and (Test-Path $env:ANDROID_NDK_HOME)) { $env:ANDROID_NDK_HOME } else { "$SdkRoot\ndk\android-ndk-r27c" }
$cxxSrc = "$ndkDir\toolchains\llvm\prebuilt\windows-x86_64\sysroot\usr\lib\$sysrootTriple\libc++_shared.so"
if (-not (Test-Path $cxxSrc)) {
    throw "Missing $cxxSrc!"
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
Copy-Item -Force "$outDir\base.apk" "$outDir\unaligned.apk"
$zip = [System.IO.Compression.ZipFile]::Open("$outDir\unaligned.apk", [System.IO.Compression.ZipArchiveMode]::Update)
try {
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, "$outDir\dex\classes.dex", "classes.dex", [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $cxxSrc, "lib/$Abi/libc++_shared.so", [System.IO.Compression.CompressionLevel]::NoCompression) | Out-Null
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $soSrc, "lib/$Abi/libphilive.so", [System.IO.Compression.CompressionLevel]::NoCompression) | Out-Null
    $assetsRoot = (Resolve-Path "$repoRoot\assets").Path.TrimEnd('\')
    Get-ChildItem -Path $assetsRoot -Recurse -File | ForEach-Object {
        if ($_.Name -eq "icon.ico" -or $_.Name.EndsWith(".bak")) { return }
        $rel = $_.FullName.Substring($assetsRoot.Length + 1).Replace('\', '/')
        $lvl = if ($_.Extension -in @('.ogg', '.png', '.jpg', '.jpeg', '.webp', '.ttf', '.otf')) {
            [System.IO.Compression.CompressionLevel]::NoCompression
        } else {
            [System.IO.Compression.CompressionLevel]::Optimal
        }
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, "assets/$rel", $lvl) | Out-Null
    }
} finally {
    $zip.Dispose()
}

& "$bt\zipalign.exe" -f -p 4 "$outDir\unaligned.apk" "$outDir\aligned.apk"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$ks = "$projDir\philive-debug.jks"
if (-not (Test-Path $ks)) {
    & $keytool -genkeypair -v -keystore $ks -storepass philive -keypass philive -alias philive -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=PhiLive, OU=MINIOpenSource, O=PhiLive, L=CN, S=CN, C=CN"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$releaseDir = "$repoRoot\release"
New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null
$finalApk = "$releaseDir\PLC-$Version-android-$Abi.apk"
& "$bt\apksigner.bat" sign --ks $ks --ks-pass pass:philive --key-pass pass:philive --out $finalApk "$outDir\aligned.apk"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Remove-Item -Force "$finalApk.idsig" -ErrorAction SilentlyContinue

Write-Output "APK_BUILD_OK: $finalApk"
