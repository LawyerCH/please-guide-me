# AGENTS.md · please-guide-me 常驻铁律

唯一权威源。这里只放「忘了会出事故」的铁律；细则按文档地图进 `.agents/`、`docs/` 按需读。开工前按 `.agents/rules/workflow.md` 执行，接手会话先跑 `node scripts/handoff.mjs start`。

## 项目速览

- please-guide-me：本地优先的 Tauri v2 桌面截图/OCR/录屏/素材库应用，带引导球（guide）按钮指引；支持 macOS / Windows / Linux。
- 兼容保留名：Rust crate/可执行 `kiri`、`kiri://` 协议、`Kiri Library` 素材库目录、`KiriIcon` / `kiri-*` 样式与事件；产品身份是 `please-guide-me` / `com.pleaseguideme.app`。
- 技术栈：`src/` React/TypeScript/Vite；`src-tauri/` Rust（唯一 Cargo/Tauri 工程）；包管理 pnpm。

## 铁律（忘了会出事）

1. **本地优先与网络边界**：前端只走 `kiri://` 本地加载；外部网络只在 Rust、且只在用户明确动作时发生。禁止静默上传、分析统计、账号、定时更新、自动远程 OCR 重试；远程 OCR 必须逐图披露来源/模型/尺寸/字节数，凭证永不进 WebView。
2. **截图完成行为**：剪贴板优先并恢复原应用焦点；不要每次截图后自动打开素材库。
3. **素材库与 QA**：保持 `AssetLibrary` 向后兼容与可恢复回收站；QA 不碰真实用户素材库；shipping app 不得加入运行时合成截图模式。
4. **macOS 权限**：权限相关改动必须用 `./scripts/install-app.sh` + 稳定 `PLEASE_GUIDE_ME_SIGNING_IDENTITY` 验证；禁止 ad-hoc 签名与 `tccutil reset`；Xvfb/浏览器模拟不能替代原生验收。
5. **Tauri 边界**：窗口只按 `src-tauri/capabilities/` 白名单授权；guide 窗口权限独立在 `src-tauri/capabilities/guide.json`，不得并入默认权限；前端不碰 Node/文件系统，跨层走 `invoke`/事件；不新增并行 Cargo workspace 或第二个 Tauri app。
6. **guide 数据驱动**：适配器与知识库在 `src-tauri/resources/guide/`；界面与后端生产代码不写死应用名、知识库或选区提示；未适配应用明确说明，不硬套其它软件知识。
7. **发布说明**：公开 release notes 必须英文在前、简体中文在后（`## English` / `## 中文`）；用户可见文案保持 locale 键完整。
8. **验证诚实**：以 `.agents/rules/verification.md` 为准；改动后先跑 `node scripts/check.mjs --fast`，交付前跑 `node scripts/check.mjs`；没跑或没验证必须明说，不谎报。

## 文档地图（按需读）

- 流程与交接：`.agents/rules/workflow.md`
- 隐私、权限、截图、素材库红线：`.agents/rules/project-boundaries.md`
- Tauri 窗口、IPC、能力、跨平台：`.agents/rules/tauri-desktop.md`
- Rust 后端分层与测试：`.agents/rules/backend.md`
- 界面设计、token、i18n、按钮态：`.agents/rules/frontend-design.md`
- 引导球、适配器、知识库：`.agents/rules/guide-domain.md`
- 验证与门禁：`.agents/rules/verification.md`
- 产品、结构、发布、上游同步：`docs/please-guide-me.md`
- 贡献与构建环境：`CONTRIBUTING.md`

## 技能与门禁

- 项目技能在 `.agents/skills/`：`tauri-dev`、`backend-dev`、`frontend-design`、`guide-dev`；客户端入口由 `node scripts/sync-agent-entry.mjs --write` 生成，不手改 `.claude/skills/`、`.trae/skills/`、`.claude/rules/`、`.trae/rules/`（`.trae/rules/agents.md` 是手写入口）。
- 配置唯一源 `.agents/kit.json`；门禁 `node scripts/check.mjs` 会跑 stub、交接、红线预算、规则机制、guide 边界与全量 `./scripts/check.sh`；迭代用 `node scripts/check.mjs --fast` 或 `./scripts/check.sh --quick frontend|rust|ci`，改门禁脚本跑 `pnpm test:agent-gates`。
- 会话交接在 `.agents/handoff/`：`node scripts/handoff.mjs new --title "..."`、`start`、`done`；不要手改 `CURRENT.md`、`LOG.md` 与 archive 目录生成物。
