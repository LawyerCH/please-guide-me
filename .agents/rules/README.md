# .agents/rules 索引

规则正文只在这里维护；客户端 stub 由 `node scripts/sync-agent-entry.mjs --write` 生成到 `.claude/rules/` 与 `.trae/rules/`，不要手改生成物。常驻铁律在仓库根 `AGENTS.md`，它是入口与预算上限所在。

| 规则 | 用途 | 何时读 |
| --- | --- | --- |
| [`workflow.md`](workflow.md) | 开工/改动中/收尾流程、交接包、规则与坑点维护 | 开始任务、收尾、接手会话 |
| [`project-boundaries.md`](project-boundaries.md) | 本地优先与网络、隐私、截图、素材库/QA、macOS 权限签名、发布说明 | 涉及网络/OCR/更新、截图、素材库、签名、发布时 |
| [`tauri-desktop.md`](tauri-desktop.md) | Tauri 分层、窗口与 capability、产品身份/上游兼容、跨平台与构建 | 改窗口/IPC/权限/托盘/跨平台/打包时 |
| [`backend.md`](backend.md) | Rust 目录分层、边界校验、错误/锁/日志、测试 | 改 `src-tauri/src` 或 guide 后端时 |
| [`feature-modules.md`](feature-modules.md) | 功能模块契约、feature 登记、前端/命令/权限边界、后端文件预算与拆分粒度 | 新增功能、拆后端大文件、加命令/窗口/capability 时 |
| [`frontend-design.md`](frontend-design.md) | 设计读法、token/主题、按钮交互态、四态、文案与 i18n | 改任何界面/样式/交互时 |
| [`guide-domain.md`](guide-domain.md) | guide 引导功能域的目录边界、数据驱动、流程与已知坑点 | 改悬浮球/引导卡片/适配器/知识库/选区提示时 |
| [`verification.md`](verification.md) | 门禁入口、quick 子集、按改动类型选验证、回复要求 | 每次收尾与交付前 |

技能在 `.agents/skills/`（`tauri-dev`、`backend-dev`、`frontend-design`、`guide-dev`）；门禁登记在 `.agents/kit.json`。
