# 开发指南

## 环境要求

- **通用**：Rust 工具链（`stable`）、Go `1.22+`（构建 `apps/bili-relay`）
- **Windows**：MSVC 工具链、Windows 10/11 SDK（含 `rc.exe`）、LLVM `clang`（`arm64` 构建所需）
- **Linux**：GCC / 多架构交叉工具链、`libasound2-dev`、`libwayland-dev`
- **macOS / iOS**：Xcode Command Line Tools / Xcode SDK
- **Android**：Android SDK（API 35 / Build-Tools 35.0.0）、NDK r27c、JDK 17
- **HarmonyOS**：DevEco Studio SDK（6.0.0 / API 20）、`ohrs`、`hvigorw`、`ohpm`

## 构建命令

所有构建产物统一输出至根目录 `release/`，默认版本号为 `0.4.0`。

### 精简静态 FFmpeg（`prpr-avc`）

```bash
bash scripts/build-minimal-ffmpeg.sh <rust-target-triple>
```

### Windows `PLS` / `PLR` / `PLD` / `PLH` / `PLP`

```powershell
.\scripts\build-win-server.ps1 -Version 0.4.0 -Arch x86_64
```

可选 `-Arch`：`x86`、`x86_64`、`arm64`。

### Windows `PLC`

```powershell
.\scripts\build-win-client.ps1 -Version 0.4.0 -Arch x86_64
```

### Windows `PLU`

```powershell
.\scripts\build-win-unified.ps1 -Version 0.4.0 -Arch x86_64
```

### Linux `PLC` / `PLS` / `PLR` / `PLD` / `PLH` / `PLP` / `PLU`

```bash
bash scripts/wsl-build-linux-all.sh 0.4.0
```

### macOS `PLS` / `PLR` / `PLD` / `PLH` / `PLP` / `PLU`

```bash
cargo build --release --target aarch64-apple-darwin -p philive-server
cargo build --release --target aarch64-apple-darwin -p philive-player
cargo build --release --target aarch64-apple-darwin -p philive-renderer -p philive-dashboard -p philive-hub
cargo build --release --target aarch64-apple-darwin -p philive-unified
```

### Android（`arm64-v8a` / `armeabi-v7a`）

```powershell
.\scripts\build-android.ps1 -Version 0.4.0
```

### HarmonyOS（`PLC` / `PLS` / `PLR` / `PLD` / `PLH` / `PLP`）

```powershell
.\scripts\build-ohos.ps1 -Version 0.4.0
```

### iOS / iPadOS（`arm64`）

```bash
./scripts/build-ios-lib.sh
```

### `bili-relay`（Go 服务端守护程序）

```bash
cd apps/bili-relay
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -ldflags="-s -w" -o ../../release/philive-bili-relay-linux-amd64 .
```

CI 工作流：
- 每次提交自动测试：`.github/workflows/test.yml`
- 每次提交多平台构建：`.github/workflows/build.yml`
- 标签发布全平台 63 产物：`.github/workflows/release.yml`

## 测试

Windows 稳定性与启动检查：

```powershell
.\scripts\test-stability.ps1
```

Linux 全套单元与集成测试：

```bash
bash scripts/test-linux.sh
```

本地网络损伤代理：

```powershell
.\scripts\test-stability.ps1 -StartLiveProxy -Listen 127.0.0.1:29583 -Target 127.0.0.1:29483 -LatencyMs 60 -JitterMs 40 -LossPct 20 -BandwidthKbps 256 -DropEveryMs 15000 -BlackoutMs 2500
```

## 运行目录

- Windows：`%APPDATA%\PhiLive\{client,server,renderer,dashboard,player}`
- Linux / macOS：`~/.philive/{client,server,renderer,dashboard,player}`
