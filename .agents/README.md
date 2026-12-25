# .agents 目录说明（please-guide-me）

本目录是项目 AI 开发机制的**唯一权威源**；根目录 `AGENTS.md` 是常驻入口与铁律。所有客户端入口与 stub 都从这里分发。

## 结构

```
AGENTS.md                  常驻铁律（唯一权威入口，≤80 行 / ≤6144 B；预算见 `.agents/kit.json` `agentsBudget`）
CLAUDE.md                  Claude Code 入口（@AGENTS.md）
.trae/rules/agents.md      Trae 入口 stub
.agents/
├── README.md              本文件
├── kit.json               唯一配置源：客户端、技能白名单、入口指针、机检脚本、门禁列表
├── rules/                 主题规则正文（workflow、project-boundaries、tauri-desktop、backend、
│                          feature-modules、frontend-design、guide-domain、verification）
├── skills/                项目技能源（tauri-dev、backend-dev、frontend-design、guide-dev）
└── handoff/               会话交接（TEMPLATE.md 入库；CURRENT.md/LOG.md/archive/ 本地生成）
.claude/skills/<name>/     生成 stub（勿手改）
.claude/rules/<topic>.md   生成 stub（勿手改）
.trae/skills/<name>/       生成 stub（勿手改）
.trae/rules/<topic>.md     生成 stub（勿手改；agents.md 为手写入口）
```

## 日常命令

```bash
node scripts/handoff.mjs start                    # 接手会话：打印 CURRENT.md 与提示
node scripts/handoff.mjs new --title "主题"       # 新任务交接包
node scripts/handoff.mjs check                    # 交接包体检（无交接包放行）
node scripts/handoff.mjs done                     # 完成并归档当前交接包
node scripts/sync-agent-entry.mjs --write         # 改完 .agents/ 后生成/覆盖客户端 stub
node scripts/check.mjs --fast                     # 迭代快速门禁（跳过 fullOnly 项目全量检查）
node scripts/check.mjs                            # 跑 kit.json 登记的全部门禁（含项目全量检查）
pnpm test:agent-gates                             # 门禁/同步/交接脚本自身测试
./scripts/check.sh                                # 项目全量检查（check.mjs 也会调用）
./scripts/check.sh --quick frontend|rust|ci       # 分项快速循环
```

## 改规则与技能

- 只改 `.agents/rules/`、`.agents/skills/` 或 `AGENTS.md`；不要手改 `.claude/skills/`、`.claude/rules/`、`.trae/skills/`、`.trae/rules/<主题>.md`（生成物）。
- 新增技能：放 `.agents/skills/<名>/SKILL.md`，frontmatter 必须有 `name` 与 `description`；需要锁定白名单时改 `.agents/kit.json` 的 `skills`；然后 `--write` + `node scripts/check.mjs`。
- 新增规则：放 `.agents/rules/<主题>.md`，并在 `AGENTS.md` 文档地图与 `.agents/rules/README.md` 引用；然后 `--write` + `node scripts/check.mjs`。
- 改客户端或门禁：只改 `.agents/kit.json`；门禁脚本用 Node（`scripts/check.mjs` 用 node 调用它们），项目全量检查由 `scripts/agents/check-project.mjs` 包装 `scripts/check.sh`。
- 能机检的规则写成脚本，在脚本正文留 `[机检 Xn]` 编号，登记到 `machineCheckScripts` 与 `gateScripts`，再在规则/技能用 `[机检 Xn]` 引用；`[机检 A6]` 会检查编号是否真实存在。

## 项目门禁

`.agents/kit.json` 登记了 8 项：stub 与入口指针、交接包体检、常驻红线与预算（`check-repo-invariants.mjs` → `scripts/ci/check-repo-invariants.py`）、许可清单与第三方声明（`generate-license-notices.mjs --verify`）、规则机制自检（`check-agent-mechanism.mjs`）、guide 领域边界（`check-guide-boundaries.mjs`）、功能模块边界与后端文件预算（`check-feature-boundaries.mjs`）、项目全量检查（`check-project.mjs` → `scripts/check.sh`，标记 `fullOnly: true`）。`node scripts/check.mjs --fast` 跳过 `fullOnly` 项；超时环境变量与门禁脚本单测见 `.agents/rules/verification.md`。

## 来源

通用骨架与脚本来自 `agents-kit`（`scripts/sync-agent-entry.mjs`、`scripts/check.mjs`、`scripts/handoff.mjs`、交接模板与 Trae 入口 stub），规则与技能按本项目（Tauri v2 + Rust + React/TS + guide 功能域）改写；详细产品/架构/发布说明见 `docs/please-guide-me.md`。
