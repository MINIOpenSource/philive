# wad更新日志

## 0.4.0

### 界面与布局

- 更新为类 WinUI 主题。
- 推流主画面支持自定义总分辨率、拖拽调整分区比例、锁定布局及 4 种布局切换。
- 修复退出游玩后 Track 画面刷新延迟及部分非官方谱面封面/元数据上传异常导致 Track 状态错乱的问题。
- 若干优化和改进。

### 新组件与平台支持

- 新增 **PLU**（`PhiLive Unified`），通过 `-h/-d/-p/-r/-s/-c` 隔离启动单个组件；macOS 不含 Client，Android / iOS 不构建。
- 补全自制谱兼容。
- 修复 iOS 文件选择器 `.zip` 无法点选导入、Windows 中文输入法字序倒置及 Linux / Windows 窗口图标与标题广播问题。
- 修复客户端着色器切换卡顿、字体渲染偶发卡顿与暂停时触控点残留问题。

### 赛事模式

- 重绘赛事选手标签与选图界面，新增初见谱（盲谱）隐藏曲名/曲绘支持。
- 客户端断线重连后支持自动补传整首回放缓存，修复重连后 Track 结算无法显示的问题。

### 回放播放器（PLP）

- 导出 MP4 迁至 PLP，支持原始分辨率导出、H.264 / HEVC / AV1、CRF 与高级渲染选项，修复导出黑屏问题。
- 舞台放大改为子区域 2× SSAA 渲染。
- 优化暂停与重打时的 `.rephi` 保存逻辑，时间轴标记暂停点并支持快捷跳转。

### 工程与稳定性

- 按模块划分原则拆分原大型单文件（`mirror`、`rephi_player`、`dashboard`、`track_window`、`meta_window`、`rephi`、`bili_open`、`studio_bus` 等）为独立子模块目录，清理编译器警告。
- 扩充测试。

### 下载（63 个发布产物）

| 组件 | Windows | Linux | macOS | Android | iOS | HarmonyOS |
| --- | --- | --- | --- | --- | --- | --- |
| **PLC** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-linux-arm64) | - | [arm64-v8a](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-android-arm64-v8a.apk) / [armeabi-v7a](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-android-armeabi-v7a.apk) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-ios-arm64.ipa) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLC-0.4.0-ohos-arm64.hap) |
| **PLS** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-linux-arm64) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-macos-arm64) / [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-macos-x86_64) | - | - | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLS-0.4.0-ohos-arm64.hap) |
| **PLR** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-linux-arm64) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-macos-arm64) / [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-macos-x86_64) | - | - | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLR-0.4.0-ohos-arm64.hap) |
| **PLD** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-linux-arm64) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-macos-arm64) / [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-macos-x86_64) | - | - | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLD-0.4.0-ohos-arm64.hap) |
| **PLH** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-linux-arm64) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-macos-arm64) / [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-macos-x86_64) | - | - | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLH-0.4.0-ohos-arm64.hap) |
| **PLP** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-linux-arm64) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-macos-arm64) / [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-macos-x86_64) | - | - | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLP-0.4.0-ohos-arm64.hap) |
| **PLU** | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-windows-x86_64.exe) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-windows-x86.exe) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-windows-arm64.exe) | [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-linux-x86_64) / [x86](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-linux-x86) / [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-linux-arm64) | [arm64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-macos-arm64) / [x86_64](https://github.com/MINIOpenSource/philive/releases/download/0.4.0/PLU-0.4.0-macos-x86_64) | - | - | - |

## 0.3.1

### 回放播放器与判定调试（PLP）

- 新增独立组件 **PLP**（`PhiLive Player`），支持 2× SSAA 谱面渲染与保调变速播放。
- 回放列表按录制时间倒序排列，支持状态筛选、滚轮与键盘切换。
- 调试面板新增事件查看器，复原原始判定顺序并修正触控连线范围；支持舞台缩放平移、音符检视与音符轨道定位。

### 回放、判定与界面

- `.rephi` 升级至 v3 二进制格式；修复同名谱面缓存匹配错位、负偏移音频不同步与判定粒子位置偏差。
- “Phigros 判定”更名为“增强判定”，对应配置字段改为 `enhanced`。
- 字体切换为 Google Sans Flex / Google Sans Code 与 Noto Sans SC，优化标题栏图标抗锯齿。
- 全平台 Studio 组件新增启动画面（Splash Screen）。

### 多平台构建（55 个发布产物）

- **PLC**：Windows（`x86` / `x86_64` / `arm64`）、Linux（`x86` / `x86_64` / `arm64`）、Android（`arm64-v8a` / `armeabi-v7a`）、iOS（`arm64`）、HarmonyOS（`arm64`），共 10 个产物。
- **PLS / PLR / PLD / PLH / PLP**：Windows（`x86` / `x86_64` / `arm64`）、Linux（`x86` / `x86_64` / `arm64`）、macOS（`arm64` / `x86_64`）、HarmonyOS（`arm64`），共 45 个产物。

## 0.3.0

### 组件与架构

- 原服务端拆分为 **PLS**（无头服务端）、**PLR**（`2× SSAA` 渲染输出端）与 **PLD**（`1× SSAA` 导播控制台），同时提供一体化版本 **PLH**。
- 画面分区统一为 **PLG**（主游戏与结算）、**PLT**（顶部轨道与直方图）、**PLM**（排队、弹幕、动态与战况）。
- `PLS` 通过 `StudioBus`（TCP `:29485` / UDP `:29486`）同步状态、指令与谱面缓存；支持可选 HMAC-SHA256 节点鉴权。
- Windows、Linux（X11 / Wayland）、macOS 与 HarmonyOS 2-in-1 统一支持无边框窗口与标题栏交互。

### 直播互动、资源包与回放

- 接入哔哩哔哩直播开放平台互动玩法，支持 `@PL` 弹幕点歌与 10 类官方直播间事件，新增清空 PLM 功能。
- 新增 `apps/bili-relay` Go 代签中转服务，客户端默认走中转模式并附带连接前隐私提示与免责声明确认，高级设置保留自定义中转与直连配置。
- 内置 `PhiLive A` 与 `PhiLive B` 两套资源包，支持渲染端跟随客户端打击动效。
- `.rephi` 升级至 v2 格式：保存完整判定与触控序列，按哈希与名称关联谱面；PLD 新增独立离线渲染标签页与 `.rephi` / `.pez` / `.zip` 拖入处理。
- 修复断连重连后的结算展示异常、新谱面 SMTC 封面偶发缺失、离线编码弹出外部命令行窗口及 32 位 Windows OpenGL 调用约定崩溃问题。

### 多平台构建（46 个发布产物）

- **PLC**：Windows（`x86` / `x86_64` / `arm64`）、Linux（`x86` / `x86_64` / `arm64`）、Android（`arm64-v8a` / `armeabi-v7a`）、iOS（`arm64`）、HarmonyOS（`arm64`），共 10 个产物。
- **PLS / PLR / PLD / PLH**：Windows（`x86` / `x86_64` / `arm64`）、Linux（`x86` / `x86_64` / `arm64`）、macOS（`arm64` / `x86_64`）、HarmonyOS（`arm64`），共 36 个产物。

## 0.2.2

### 联机与网络

- 修复多网卡与虚拟网卡环境下的局域网自动发现问题，新增赛事模式自动发现与子网扫描回退。
- 普通模式与赛事模式新增手动输入主机 IP 入口。
- 新增弱网丢包与临时断链保护：支持断链期间判定缓存、重连补发与去重、普通模式 15 秒重连宽限期、赛事模式中局断链保留席位与成绩、谱面校验与中断重传。

### 赛事模式

- 新增参赛设备持久化绑定（选手名称、席位、红蓝阵营）。
- 新增 BO1 / BO3 / BO5 / BO7 与积分赛制管理，支持单局重赛回滚。
- 新增赛事图池管理与双端协同选图，同步传递谱面封面与基础元数据。
- 新增单路 Spout2 下的 1P / 2P / 4P 多机位同屏播出。

### 直播与界面

- 合成画面布局调整为顶部 PLT、左下 PLM、右下 PLG。
- 移除客户端着色器卸载，服务端新增独立的屏元着色器开关。
- 新增直播事件接口与弹幕点歌队列。

### 修复与工具

- 修复 PLC Windows 部分界面黑屏、谱面封面黑块与文本输入问题。
- 修复 SMTC 等待阶段缺少默认封面及结算阶段提前回退进度的问题。
- 新增网络环境控制代理与自动化稳定性测试脚本 `scripts/test-stability.ps1`。

## 0.2.1

- 初始公开发布，提供 Windows Server 单文件程序与 Windows / Android / HarmonyOS / iOS 四端 Client。
