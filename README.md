# PhiLive

基于 [Phira](https://github.com/TeamFlos/phira)（v0.8.3）衍生的音游客户端、直播与赛事套件。由 **MINI OpenSource** 维护，**kaokao221** 开发。

## 组件

- **PLC（PhiLive Client）**：客户端。
- **PLS（PhiLive Server）**：服务端。
- **PLR（PhiLive Renderer）**：画面渲染与输出端（支持 Spout2 与 Syphon 输出）。
- **PLD（PhiLive Dashboard）**：导播控制台。
- **PLH（PhiLive Hub）**：服务端、渲染器与导播控制台一体化版本。
- **PLP（PhiLive Player）**：独立回放播放器与判定调试器。
- **bili-relay**：哔哩哔哩直播开放平台代签中转守护程序。

### 画面分区

- **PLG（PhiLive Game）**：主游戏与结算画面。
- **PLT（PhiLive Tap）**：顶部轨道、误差与直方图。
- **PLM（PhiLive Meta）**：排队、弹幕、动态与实时战况。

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
│   └── bili-relay/    # B 站开放平台代签服务 (Go)
├── core/              # prpr 引擎与基础库
├── platforms/         # Android / HarmonyOS / iOS 工程
├── scripts/           # 构建与测试脚本
├── assets/            # 资源文件
└── vendor/            # 第三方源码
```

## 文档

- 构建与测试：[DEVELOPMENT.md](DEVELOPMENT.md)
- 贡献指南：[CONTRIBUTING.md](CONTRIBUTING.md)
- 更新日志：[CHANGELOG.md](CHANGELOG.md)

## 协议与声明

本项目采用 [GPL-3.0](LICENSE) 协议，基于 `TeamFlos/phira`（v0.8.3）衍生，与 Phira 官方、南京鸽游网络有限公司及《Phigros》官方无关联。
