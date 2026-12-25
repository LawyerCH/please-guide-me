# CLAUDE.md

本仓库的常驻规则在根目录 `AGENTS.md`，Claude Code 在这里内联导入它；主题规则与技能的唯一权威源在 `.agents/`，`.claude/rules/`、`.claude/skills/`、`.trae/skills/`、`.trae/rules/<主题>.md` 是由 `node scripts/sync-agent-entry.mjs --write` 生成的 stub，不要手改。

@AGENTS.md

开工先按 `.agents/rules/workflow.md` 执行；接手会话先跑 `node scripts/handoff.mjs start`；收尾跑 `node scripts/check.mjs` 与 `./scripts/check.sh`。需要时按 `AGENTS.md` 的文档地图读 `.agents/rules/<主题>.md` 与 `.agents/skills/<名>/SKILL.md`。
