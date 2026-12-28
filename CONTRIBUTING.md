# 贡献指南

## 开发环境

各平台工具链与依赖见 [DEVELOPMENT.md](DEVELOPMENT.md)。

## 代码要求

- Rust 代码必须通过 `cargo check --workspace --exclude prpr-weblive --tests` 且无新增编译警告。
- Go 代码（`apps/bili-relay`）仅使用标准库，必须通过 `go vet ./...`。
- 禁止在仓库源码、测试、脚本或配置文件中硬编码任何密钥、令牌或私有凭据。
- 新增静态资源放入 `assets/` 前需确认实际引用；移除功能时同步清理对应资源与死代码。
- 桌面专属依赖需按平台条件编译隔离，保证移动端与 HarmonyOS 编译通过。
- 新增或调整组件时同步更新构建脚本与 CI 工作流。

## 测试要求

提交前需在本地通过以下检查（CI 将在 Windows、Linux、macOS 与 iOS 模拟器上自动执行）：

```bash
# Rust 单元与本地化测试
cargo test -p prpr --features "server client log" --lib
cargo test -p prpr --test l10n
cargo test -p prpr-l10n -p prpr-auto-offset -p philive

# 联机弱网与 StudioBus 集成测试
cargo test -p prpr --features "server client" --test network_stability

# Go 中转服务测试
cd apps/bili-relay && go test ./...
```

Linux 一键测试脚本：`bash scripts/test-linux.sh`  
Windows 一键测试脚本：`.\scripts\test-stability.ps1`

## 提交与 Pull Request

- 单个提交保持职责单一，提交说明直接陈述改动事实。
- 不提交构建产物（`target/`、`release/`、`.apk`、`.hap`、`static-lib/`）与本地配置。
- PR 需关联对应问题或列出改动点及已执行的测试平台。

## 协议

提交的代码默认遵循本项目 [GPL-3.0](LICENSE) 协议。
