# 功能模块契约与后端拆分规范

## 何时读

新增用户可感知功能、拆分后端大文件、新增 Tauri 命令/窗口/capability、移动前端模块，或调整 `.agents/kit.json` 的 `features` 登记时。每次改动收尾跑 `node scripts/qa/check-feature-boundaries.mjs`（`[机检 F1]`–`[机检 F5]`）。

## 目标与边界

- 目标：让新功能能作为独立功能域名正言顺地加入产品，旧 Kiri 功能不必一次性迁移；**当前不做插件系统**，不要引入运行时动态加载、插件市场或第二套应用壳。
- 避免两种极端：单文件堆到几千行；或者把功能切成一命令一文件、一组件一包导致频繁打包/开发预览等待。
- 新功能优先独立成域；老功能（截图、OCR、录屏、素材库等）保留在原有编排层，遇到必须改动时按职责渐进拆分，不做大爆炸重写。

## 功能契约（登记在 `.agents/kit.json` → `features`）

每个功能条目至少包含：

- `id`：小写 kebab-case，如 `guide`、`licenses`，也是目录和命令前缀的根。
- `label`：用户可读名称。
- 可选路径字段：`backend`（`src-tauri/src/<id>/`）、`data`（`src-tauri/resources/<id>/`）、`frontend`（`src/features/<id>/`）、`capability`（`src-tauri/capabilities/<id>.json`）。
- 有后端时必须写 `commandPrefix`，默认 `<id 下划线>_`（`guide` → `guide_`）。
- 有窗口时写 `windows`，窗口 label 统一 `<id>-*`，且与独立 capability 的 `windows` 一致。

现有已登记功能：`guide`（全栈、引导球/卡片）与 `licenses`（仅前端、许可查看器）。新增功能必须新增登记，不能只写目录不登记。

## 后端拆分规则

- 目录分层：入口/装配（`lib.rs`）→ 功能域/核心服务 → 平台/基础设施；功能域不反向依赖共享编排层的私有实现，跨功能调用走公开命令入口或明确接口。
- 命令层按领域拆分：`src-tauri/src/commands/` 下按 `library`、`media`、`capture`、`capture_confirm`、`capture_io`、`editor`、`recording`、`recording_engine`、`recording_control`、`recording_finalize`、`app`、`tests/<领域>` 维护；`commands.rs` 只保留共享 DTO/转发与模块注册，不把新命令直接堆回 `commands.rs`。新命令函数写到对应领域模块，共享 helper 需要跨模块时用 `pub(crate)` 并由 `commands.rs` 用显式 `pub(crate) use` 转发（不用 glob，平台专用项加 `#[cfg]`）；新 Tauri 命令的隐藏宏项也由 `commands.rs` 显式导出。
- 状态层：功能私有状态放功能域目录，不往 `state.rs` / `AppState` 里堆；必须共享时通过窄接口，并在规则/交接里说明。
- 单文件预算：`src-tauri/src/**/*.rs` 每个文件上限取 `.agents/kit.json` 的 `featureBoundaries.maxBackendLines`（当前 **2000 行**，含 `mod.rs`）；新功能后端单文件建议 500–1500 行。现有 legacy 文件（`core/library.rs`、`linux_media.rs`、`video_export.rs`、`core/scroll_document.rs`）的行数基线在 `.agents/kit.json` 的 `featureBoundaries.legacyBackendLineBaseline` 维护，按 `[机检 F5]` **只减不增**，需要改动时先把职责拆出去再继续加逻辑；前端共享导入白名单在同节 `sharedFrontendImport` 维护。
- 拆分粒度按职责（领域、流程、平台适配），不要按每个命令/每个函数拆；每个模块保持可独立阅读和测试，避免产生大量 30–80 行的碎片文件。
- 测试：功能域自带单测；大测试模块可拆到同名目录 `tests.rs`（如 `state/tests.rs`、`scroll_capture/tests.rs`）；`commands/tests.rs` 只保留 `mod <领域>;` 声明，各领域测试放在 `commands/tests/<领域>.rs`。生产文件只保留 `#[cfg(test)] mod tests;`。源码扫描测试只读生产命令模块，排除 `tests.rs` 与 `tests/` 目录。
- 命令注册：功能域命令统一在 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册；`guide` 仍走 `.agents/rules/guide-domain.md` 的更严格约束。

## 前端边界

- 新功能前端放 `src/features/<id>/`；入口和窗口加载放 `src/main.tsx` 的懒加载列表，不把功能实现塞进已有共享窗口（老 Kiri 窗口保留原状，逐步迁移）。
- 功能前端只允许依赖 `react`、`@tauri-apps/*`、自身目录，以及明确共享层：`src/components/`、`src/i18n`、`src/lib/`、`src/settings/useDialogFocusTrap.*`；**禁止跨功能 import**（例如 `src/features/guide` 不能引用 `src/features/licenses`），禁止直接访问 `fetch`/`XMLHttpRequest`/`WebSocket`/`EventSource`/`navigator.sendBeacon`，网络必须走 Rust 且由用户明确触发。
- `guide` 前端保持更严格的 `[机检 G5]`：只允许 React/Tauri API/自身目录；新功能不要模仿老 Kiri 共享窗口把逻辑互相 import。

## 窗口与权限

- 功能窗口使用 `<id>-*` label；独立 capability 的 `identifier` 与功能 `id` 一致，窗口只出现在自己的 capability，不进入 `src-tauri/capabilities/default.json` 或其它功能 capability `[机检 F3]`。
- 窗口生命周期、隐藏/恢复、焦点归还属于功能域或明确的共享窗口服务，不散落在无关命令中；涉及 `library`/`overlay` 等共享窗口时在交接里写明顺序。

## 新增功能步骤

1. 在 `.agents/kit.json` → `features` 登记条目（路径、前缀、窗口、capability）。
2. 后端需要时建 `src-tauri/src/<id>/mod.rs` 与职责子文件，命令 `<id>_*` 并注册到 `lib.rs`；数据放 `src-tauri/resources/<id>/` 并在功能域内校验/加载。
3. 前端需要时建 `src/features/<id>/`，遵守共享层白名单，补 i18n 键（全部 locale）与四态。
4. 窗口需要时建 `src-tauri/capabilities/<id>.json` 与 `<id>-*` 窗口；`src/main.tsx` 懒加载入口。
5. 写功能测试与门禁边界用例：跑 `node scripts/qa/check-feature-boundaries.mjs`、`node scripts/qa/check-guide-boundaries.mjs`（如涉及 guide）、`pnpm test:agent-gates`（如改门禁）、按 `.agents/rules/verification.md` 做交付前检查。

## 验证与门禁

- `node scripts/qa/check-feature-boundaries.mjs`：`[机检 F1]` 登记/目录（含未登记的 `src/features/*` 目录、有窗口必须登记独立 capability）与 `kit.json` 的 `featureBoundaries` 配置；`[机检 F2]` 命令前缀与 lib.rs 注册；`[机检 F3]` capability 隔离；`[机检 F4]` 前端跨域/网络边界；`[机检 F5]` 后端文件预算与 legacy 只减不增。调整白名单或 legacy 基线只改 `.agents/kit.json`，并同步补 `scripts/agents/agent-gates.test.mjs`。
- 改门禁脚本/契约测试：`pnpm test:agent-gates`；改结构规则：`node scripts/sync-agent-entry.mjs --write` 后跑 `node scripts/check.mjs --fast`。
- 交付说明中写明新增/调整了哪个功能域、拆分的后端文件、未验证的原生行为。
