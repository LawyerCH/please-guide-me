---
name: guide-dev
description: 改 please-guide-me 的引导球或引导卡片、platforms.json 平台适配器、knowledge 知识库、选区提示、匹配与朗读流程、guide 菜单或权限时使用。
---

# guide 引导功能开发（please-guide-me）

先读 `AGENTS.md`、`.agents/rules/guide-domain.md`；窗口/权限装配读 `tauri-desktop.md`，界面改动配合 `frontend-design`，Rust 改动配合 `backend-dev`。

## 动手前

1. 有交接包先 `node scripts/handoff.mjs start`；确认改动属于 `src-tauri/src/guide/`、`src-tauri/resources/guide/`、`src/features/guide/` 还是共用覆盖层/能力文件。
2. 跑一次 `node scripts/qa/check-guide-boundaries.mjs` 了解当前边界状态，再改。
3. 改数据前看 `platforms.json` 与目标 `knowledge/<id>.json` 现有字段；不凭记忆改 schema（字段要求见 `.agents/rules/guide-domain.md`）。

## 改动时

- 权限只放 `src-tauri/capabilities/guide.json`，窗口只能是 `guide-ball`/`guide-card`，不进默认能力（`[机检 G2]`）。
- 生产代码（`src/`、`src-tauri/src/guide/*.rs` 的 `#[cfg(test)]` 前）不写死适配器应用名或 hint（`[机检 G3]`）；新增应用要同时改 `platforms.json`、`knowledge/` 文件并在 `knowledge.rs` 注册（`[机检 G1]`）。
- guide 命令统一 `guide_` 前缀并在 `lib.rs` 注册（`[机检 G4]`）；前端文件自包含、无网络 API、不 import 域外模块（`[机检 G5]`）。
- 保留已验证流程与坑点：开始选区前隐藏并停止朗读卡片；目标应用从窗口栈上下文取而不是 `NSWorkspace.frontmostApplication`；右键原生菜单锚定在球上方并处理窗口层级避免重叠；卡片位置跟球与上报高度同步、可拖动；球/卡片位置只在运行期记忆。
- 未适配/未知应用走明确未知分支，绝不套用其它软件知识；测试夹具中写死应用名必须放在 `#[cfg(test)]` 或测试文件内。
- 不把 guide 逻辑散回 `src/windows/`、`commands.rs` 或 i18n 共享文案；不扩大 guide 权限/网络能力。

## 收尾

- 跑 `node scripts/qa/check-guide-boundaries.mjs`、`pnpm exec tsc --noEmit`（改前端时）、`cargo test --manifest-path src-tauri/Cargo.toml guide` 或 `./scripts/check.sh --quick rust`（改后端时）、`./scripts/check.sh --quick frontend`（改 UI/数据展示时）。
- 交付前跑 `node scripts/check.mjs` 与全量 `./scripts/check.sh`；`git diff --check` 无输出。
- 回复写明：改了哪些文件/适配器条目、机检结果、真实点击/截图/OCR 链路是否人工验证；未验证的原生平台行为如实标注，不谎报。
