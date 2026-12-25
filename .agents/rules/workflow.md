# 工作流程与交接

## 何时读

开始非平凡改动前、任务收尾前、接手或移交会话时。常驻铁律见 `AGENTS.md`，这是执行流程细则。

## 开工

1. 先读 `AGENTS.md`，再按文档地图读本任务对应的 `.agents/rules/` 与 `.agents/skills/`；不要一次把全部文档灌进上下文。
2. 接手已有交接包：`node scripts/handoff.mjs start`。复杂或跨会话任务建议留交接包：`node scripts/handoff.mjs new --title "主题"`，按 `.agents/handoff/TEMPLATE.md` 七段填写；小任务可跳过。
3. 看 `git status --short` 与当前分支；工作区已有改动先弄清楚归属，不覆盖、不清理、不随意 `git restore`。
4. 一次只做一个目标；范围外问题只报告，不顺手改。需求不清先问 1–3 个关键问题；能合理假设就先做并在回复里说明假设。
5. 改动前先判断归属：产品核心 / guide 功能域 / 平台适配 / 文档与机制；按对应规则开工。新功能默认放 `src/features/<域>/`（后端 `src-tauri/src/<域>/`，并在 `capabilities/` 独立授权）；旧模块只在修改现有功能时跟随现状，不顺手搬家。

## 改动中

- 不删除、不移动用户文件；不跑 `rm -rf`、`git clean`、`cargo clean`；清理前先列清单等用户确认。
- 不 commit、不 push、不改 remote 或 git 历史，除非用户明确要求。
- 装依赖、动全局配置、对外发布、花钱、可能联网下载大文件：先说明命令、体积和副作用，得到确认再做。
- 密钥、Token、账号信息不进仓库、不进日志、不进对话。
- 包管理用项目锁文件：`pnpm-lock.yaml` → pnpm；Rust/Node 版本按仓库配置；不 `sudo` 装语言包。
- 可能交互的命令加 `</dev/null`；长任务/构建套超时或后台运行，结束后停掉临时进程；不长跑 dev server 不告知端口。
- 改 `.agents/` 只改 `.agents/rules|skills/`、`kit.json`、`handoff/TEMPLATE.md`；`.claude/skills/`、`.claude/rules/`、`.trae/skills/`、`.trae/rules/<主题>.md` 是生成 stub，用 `node scripts/sync-agent-entry.mjs --write` 更新，不手改。

## 规则维护与坑点

- `.agents/` 是规则的唯一权威源，`AGENTS.md` 是常驻入口；不要在 README、聊天记录、多个规则里复制同一段规则。
- 能脚本判断的规则不靠人记：优先写进门禁脚本（`scripts/agents/`、`scripts/qa/`、`scripts/ci/`），在脚本正文留下 `[机检 Xn]` 编号，登记到 `.agents/kit.json` 的 `machineCheckScripts` 与 `gateScripts`，再在规则/技能用 `[机检 Xn]` 引用。
- 真实踩坑后再补规则：把「症状 → 原因 → 防再犯检查」写进对应主题规则，并尽量加一条测试/机检；不要凭想象堆规则。
- 过时规则直接改或删，不留「仅供参考」的僵尸段落。

## 收尾

1. 改过 `.agents/`：跑 `node scripts/sync-agent-entry.mjs --write`，确认客户端 stub 更新。
2. 跑 `node scripts/check.mjs`（全部已登记门禁：stub、交接、红线预算、机制、guide 边界、项目全量）；迭代可先跑 `node scripts/check.mjs --fast`（跳过 `fullOnly` 项目全量检查）或 `./scripts/check.sh --quick frontend|rust|ci`；改门禁/同步/交接脚本再跑 `pnpm test:agent-gates`。
3. 交付前必须全量 `node scripts/check.mjs`（或等效全量 `./scripts/check.sh`）通过，并跑 `git diff --check`。
4. 有交接包时更新 `.agents/handoff/CURRENT.md` 的「现在在哪 / 已验证 / 下一步」，或完成后 `node scripts/handoff.mjs done` 归档；确保 `node scripts/handoff.mjs check` 通过。
5. 回复用中文、结论先行：改了哪些文件、怎么验证、哪些没验证、下一步；不谎报未执行的检查。

## 交接包

- 位置：`.agents/handoff/`；模板七段：目标、现在在哪、已验证、下一步、不要做、落点、背景（receiver 是 human 时必填）。
- `CURRENT.md`、`LOG.md`、`archive/` 是生成/本地交接物，已 `.gitignore`，不进提交。
- `node scripts/handoff.mjs start` 输出接手所需上下文；`done` 完成并归档。
