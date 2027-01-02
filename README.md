# PhiLive

基于 [Phira](https://github.com/TeamFlos/phira)（v0.8.3）衍生的音游客户端、直播与赛事套件。由 **MINI OpenSource** 维护，**kaokao221** 开发。

## 界面预览

### 导播与直播合成（PLH / PLD）

![PhiLive Hub](docs/images/plh-hub.png)

### 回放与判定调试（PLP）

![PhiLive Player](docs/images/plp-player.png)

### 独立渲染端（PLR）

![PhiLive Renderer](docs/images/plr-renderer.png)

## 组件

- **PLC（PhiLive Client）**：客户端。
- **PLS（PhiLive Server）**：无头服务端。
- **PLR（PhiLive Renderer）**：渲染与画面输出端（Spout2 / Syphon）。
- **PLD（PhiLive Dashboard）**：导播控制台。
- **PLH（PhiLive Hub）**：内置 `PLS` + `PLR` + `PLD` 的一体化桌面端。
- **PLP（PhiLive Player）**：独立回放播放器、判定调试器与 MP4 导出工具。
- **PLU（PhiLive Unified）**：聚合可执行文件，通过命令行参数按需隔离启动单个组件（macOS 不含 Client，Android / iOS 不构建）。
- **bili-relay**：B 站直播开放平台代签中转服务。

### 画面分区

- **PLG（Game）**：主游戏与结算画面。
- **PLT（Track）**：音符时间轴、偏移曲线与直方图。
- **PLM（Meta）**：曲目排队、弹幕、动态与赛事榜单。

## 发布产物

### `PLC`

| 平台 | 文件名 |
| :--- | :--- |
| Windows (`x86` / `x86_64` / `arm64`) | `PLC-<ver>-windows-<arch>.exe` |
| Linux (`x86` / `x86_64` / `arm64`) | `PLC-<ver>-linux-<arch>` |
| Android (`arm64-v8a` / `armeabi-v7a`) | `PLC-<ver>-android-<abi>.apk` |
| iOS / iPadOS (`arm64`) | `PLC-<ver>-ios-arm64.ipa` |
| HarmonyOS (`arm64`) | `PLC-<ver>-ohos-arm64.hap` |

### `PLS` / `PLR` / `PLD` / `PLH` / `PLP`

| 平台 | 文件名 |
| :--- | :--- |
| Windows (`x86` / `x86_64` / `arm64`) | `<COMP>-<ver>-windows-<arch>.exe` |
| Linux (`x86` / `x86_64` / `arm64`) | `<COMP>-<ver>-linux-<arch>` |
| macOS (`arm64` / `x86_64`) | `<COMP>-<ver>-macos-<arch>` |
| HarmonyOS (`arm64`) | `<COMP>-<ver>-ohos-arm64.hap` |

### `PLU`

| 平台 | 文件名 | 包含组件 |
| :--- | :--- | :--- |
| Windows (`x86` / `x86_64` / `arm64`) | `PLU-<ver>-windows-<arch>.exe` | `PLH` / `PLD` / `PLP` / `PLR` / `PLS` / `PLC` |
| Linux (`x86` / `x86_64` / `arm64`) | `PLU-<ver>-linux-<arch>` | `PLH` / `PLD` / `PLP` / `PLR` / `PLS` / `PLC` |
| macOS (`arm64` / `x86_64`) | `PLU-<ver>-macos-<arch>` | `PLH` / `PLD` / `PLP` / `PLR` / `PLS` |

## 目录结构

```text
├── apps/
│   ├── client-core/   # 多端客户端核心
│   ├── client-win/    # PLC 桌面端
│   ├── server-win/    # PLS
│   ├── plr/           # PLR
│   ├── pld/           # PLD
│   ├── plh/           # PLH
│   ├── plp/           # PLP
│   ├── unified/       # PLU
│   └── bili-relay/    # B 站开放平台代签服务 (Go)
├── core/              # prpr 引擎与核心库
├── docs/              # 文档与演示截图
├── platforms/         # Android / HarmonyOS / iOS 工程
├── scripts/           # 构建与测试脚本
├── assets/            # 资源文件
└── vendor/            # 第三方源码
```

## 文档

- 使用指南：[GUIDELINE.md](GUIDELINE.md)
- 构建与测试：[DEVELOPMENT.md](DEVELOPMENT.md)
- 贡献指南：[CONTRIBUTING.md](CONTRIBUTING.md)
- 更新日志：[CHANGELOG.md](CHANGELOG.md)

## 协议与声明

本项目采用 [GPL-3.0](LICENSE) 协议，基于 `TeamFlos/phira`（v0.8.3）衍生，与 Phira 官方、南京鸽游网络有限公司及《Phigros》官方无关联。
