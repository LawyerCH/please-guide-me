# .agents/skills 索引

技能正文只在这里维护；客户端 stub（`.claude/skills/<name>/SKILL.md`、`.trae/skills/<name>/SKILL.md`）由 `node scripts/sync-agent-entry.mjs --write` 生成，不要手改。

| 技能 | 何时用 | 对应规则 |
| --- | --- | --- |
| [`tauri-dev`](tauri-dev/SKILL.md) | 窗口、IPC、capability、托盘/菜单/自启/单实例、跨平台、打包与产品身份 | `tauri-desktop.md`、`project-boundaries.md` |
| [`backend-dev`](backend-dev/SKILL.md) | Rust 后端、Tauri 命令、状态、捕获/OCR、更新器与后端测试 | `backend.md`、`verification.md` |
| [`frontend-design`](frontend-design/SKILL.md) | 窗口界面、布局、组件、样式、交互态、文案与 i18n | `frontend-design.md`、`project-boundaries.md` |
| [`guide-dev`](guide-dev/SKILL.md) | 引导球/卡片、平台适配器、知识库、选区提示、匹配与朗读、guide 菜单/权限 | `guide-domain.md`、`tauri-desktop.md`、`backend.md` |

技能里的 `[机检 Xn]` 标注必须能在 `.agents/kit.json` 的 `machineCheckScripts` 对应脚本正文里找到（`[机检 A6]` 会验证）。新增技能：在 `.agents/skills/<名>/SKILL.md` 写 frontmatter（`name`、`description`）与步骤，必要时把技能名加入 `.agents/kit.json` 的 `skills`，再跑 sync `--write` 与 `node scripts/check.mjs`。
