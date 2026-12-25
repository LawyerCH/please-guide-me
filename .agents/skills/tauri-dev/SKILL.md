---
name: tauri-dev
description: 改 please-guide-me 的 Tauri v2 窗口、IPC 命令或事件、capability 权限、托盘或菜单、自启或单实例、跨平台模块、桌面打包或产品身份时使用。
---

# Tauri 开发（please-guide-me）

先读 `AGENTS.md` 与 `.agents/rules/tauri-desktop.md`；只改界面时配合 `frontend-design` 技能，纯 Rust 业务逻辑配合 `backend-dev` 技能。

## 动手前

1. 有交接包先 `node scripts/handoff.mjs start`；新任务较大时 `node scripts/handoff.mjs new --title "主题"`。
2. 判断改动层：前端窗口组件 / Rust 命令与状态 / capability / 平台模块 / 托盘·菜单·自启·单实例 / 打包与身份脚本；不跨层顺手改。
3. 列出受影响窗口 label、capability 文件与命令名；确认不把 `guide-ball`/`guide-card` 权限写进默认能力。
4. 查现有实现与相邻窗口模式；Tauri v2 API 不确定时查对应版本文档或仓库现有用法。

## 改动时

- 命令入口做参数边界校验（label、有限数值、长度/范围），错误以可读文案返回；关键窗口操作失败至少 `log::warn!` 带模块前缀，不静默吞。
- 新窗口同时处理：label、capability、前端懒加载入口、显示/隐藏/关闭/失焦、原生坐标与多显示器、平台差异和测试。
- 平台差异放 `src-tauri/src/platform/`（按目标条件编译），业务模块不堆 `#[cfg(target_os)]`；非目标平台保留编译桩/明确回退。
- 产品身份统一 `please-guide-me` / `com.pleaseguideme.app` / `PLEASE_GUIDE_ME_*` / `app.pleaseguideme.desktop`（应用标识）；保留内部兼容名 `kiri` crate、`kiri://`、`Kiri Library`、`KiriIcon`、`kiri-*` 样式/事件，不改它们。
- 不新增并行 Cargo workspace 或第二个 Tauri app；不把前端逻辑塞进 Rust 命令，也不让 WebView 直接访问文件系统/Node/网络。
- 改权限敏感路径时按 `.agents/rules/project-boundaries.md`：稳定签名身份 + `./scripts/install-app.sh` 验证，禁 ad-hoc 与 `tccutil reset`。

## 收尾

- 至少跑与改动对应的检查：`node scripts/qa/check-guide-boundaries.mjs`（涉及 guide 窗口/权限时）、`cargo check --manifest-path src-tauri/Cargo.toml`、`./scripts/check.sh --quick rust`（改 Rust）、`./scripts/check.sh --quick frontend`（改前端入口/UI）、`pnpm test:release-tools` 中相关发布/仓库测试（改脚本/身份/窗口装配时）。
- 交付前跑 `node scripts/check.mjs` 与 `./scripts/check.sh`；`git diff --check` 无输出。
- 回复说明：改了哪些窗口/命令/权限/平台文件，实际跑了什么，原生验证（macOS/Windows/Linux）哪些没条件做，下一步是什么。
