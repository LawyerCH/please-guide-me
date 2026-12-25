# 验证与门禁

## 何时读

每次改动完成后、交付或提交前；不确定该跑哪些命令时。

## 原则

- 验证方式以本页与仓库脚本为准；项目没写的不要自己发明重型流程，也不要漏跑已知门禁。
- 先快后全：迭代时跑 `node scripts/check.mjs --fast` 或对应 `./scripts/check.sh --quick` 子集，交付前跑全量 `node scripts/check.mjs` 与全量 `./scripts/check.sh`。
- 没跑、跑不了、只做了静态检查，都在回复里说明「未验证」；不要用猜测或模拟输出冒充通过。
- 不为了通过检查而放宽断言、删测试或加 `|| true`；规则/机制脚本本身也是代码，改它同样要跑 `pnpm test:agent-gates` 与检查。

## 门禁入口

`node scripts/check.mjs` 读取 `.agents/kit.json` 的 `gateScripts`，依次跑：

| 门禁 | 脚本 | 作用 |
| --- | --- | --- |
| stub 与入口指针 | `node scripts/sync-agent-entry.mjs --check` | `.agents/skills`、`.agents/rules`、`AGENTS.md`/`CLAUDE.md`/`.trae/rules/agents.md` 与客户端 stub 一致 |
| 交接包体检 | `node scripts/handoff.mjs check` | 交接包结构/日期/路径（无交接包放行） |
| 常驻红线与预算 | `node scripts/agents/check-repo-invariants.mjs`（包装 `python3 scripts/ci/check-repo-invariants.py`） | `AGENTS.md` 字节/行数预算（唯一源 `.agents/kit.json` 的 `agentsBudget`，当前 ≤6144 B / ≤80 行）、CSP/网络、敏感路径、文档链接、i18n、Rust/脚本禁区 |
| 许可清单与第三方声明 | `node scripts/generate-license-notices.mjs --verify` | `THIRD_PARTY_NOTICES.md`、`LICENSES/` 与内置应用许可清单是否和生成物一致（离线，无需 Cargo） |
| 规则机制自检 | `node scripts/agents/check-agent-mechanism.mjs` | `[机检 A1]`–`[机检 A6]`：预算、规则/技能实体、交接模板、门禁登记、文档地图、机检编号真实存在 |
| guide 领域边界 | `node scripts/qa/check-guide-boundaries.mjs` | `[机检 G1]`–`[机检 G5]`：适配器/知识库结构、权限隔离、数据驱动、命令前缀注册、前端自包含 |
| 功能模块边界与后端预算 | `node scripts/qa/check-feature-boundaries.mjs` | `[机检 F1]`–`[机检 F5]`：features 登记与 `featureBoundaries` 配置、命令前缀与注册、独立 capability、前端跨域/网络边界、Rust 后端文件预算（上限/基线在 `.agents/kit.json`） |
| 项目全量检查（`fullOnly`） | `node scripts/agents/check-project.mjs` → `./scripts/check.sh` | 前端构建与 release-tools、CI 不变量、Rust check/test、diff 检查 |

## 快速门禁、超时与门禁测试

- 迭代/CI：`node scripts/check.mjs --fast`（`pnpm check:fast`）跳过标记 `fullOnly: true` 的项目全量检查；交付前必须跑全量 `node scripts/check.mjs`（`pnpm check`）。
- 门禁脚本自身改动：`pnpm test:agent-gates`（`node --test scripts/agents/agent-gates.test.mjs`），覆盖机制自检、guide 边界、stub 同步、交接包和超时提示；CI `fast-checks` 会跑 `node scripts/check.mjs --fast` 与 `pnpm test:agent-gates`。
- 超时：`node scripts/check.mjs` 默认单道门禁 1200000ms，可用 `AGENTS_GATE_TIMEOUT_MS` 调整，单道可在 `.agents/kit.json` 用 `timeoutMs` 覆盖；`scripts/agents/check-project.mjs` 默认 900000ms，可用 `AGENTS_PROJECT_TIMEOUT_MS` 调整。
- 超时会报门禁名、时限与已运行毫秒数；冷编译超时先调大环境变量再重试，不要跳过全量门禁或删测试。
- `node scripts/check.mjs --help` 查看参数与环境变量；未知参数退出码为 2。

## `./scripts/check.sh` 子集

| 命令 | 内容 | 何时用 |
| --- | --- | --- |
| `./scripts/check.sh --quick frontend` | `pnpm build` + `pnpm test:release-tools` | 改前端/样式/i18n/脚本测试 |
| `./scripts/check.sh --quick ci` | `scripts/qa` Python 单测 + 图像裁剪指针测试 + `check-repo-invariants.py` 与其变异测试 | 改规则文档、CI 脚本、红线约束 |
| `./scripts/check.sh --quick rust` | `cargo check` + `cargo test`（`--manifest-path src-tauri/Cargo.toml`） | 改 Rust 后端/guide 命令/数据解析 |
| `./scripts/check.sh` | frontend + ci + rust + `git diff --check` | 交付/提交前全量 |

补充命令：

- 快速类型检查：`pnpm exec tsc --noEmit`。
- 只跑 guide 边界：`node scripts/qa/check-guide-boundaries.mjs`；只跑功能契约与后端预算：`node scripts/qa/check-feature-boundaries.mjs`；只跑 Rust guide 测试：`cargo test --manifest-path src-tauri/Cargo.toml guide`。
- 规则/门禁脚本单测：`pnpm test:agent-gates`；写规则后同步客户端 stub：`pnpm agents:sync`。
- 源码扫描测试：读取 Rust 命令源码用 `scripts/helpers/rust-commands-source.mjs` 的 `readCommandsSource`（只拼接生产命令模块，排除 `commands/tests.rs` 与 `commands/tests/`）；提取单个函数体用 `scripts/helpers/rust-source.mjs` 的 `extractRustFunction`（处理嵌套括号、字符串/原始字符串、字符字面量与注释），不要用跨函数区间的正则切片；断言限定在目标函数体内。
- 平台脚本相关：`pnpm test:dev-signing`、`pnpm test:shortcuts-native`（按改动范围选择）。
- Rust 改动条件允许时也跑 `cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`（CONTRIBUTING 要求；本机缺少组件时如实说明）。
- 原生 macOS 权限/签名只能由 `./scripts/install-app.sh` + 稳定签名身份验证，不能由 CI/Xvfb/浏览器替代。

## 按改动类型选择

- 只改 `.agents/`、`AGENTS.md`、文档：`node scripts/sync-agent-entry.mjs --write` → `node scripts/check.mjs --fast`（迭代）→ 交付前 `node scripts/check.mjs`；改门禁/sync/handoff 脚本另跑 `pnpm test:agent-gates`。
- 改前端 UI/交互：`pnpm exec tsc --noEmit`、`./scripts/check.sh --quick frontend`；按 `.agents/rules/frontend-design.md` 检查 token/按钮态/i18n；需要时人工视觉确认。
- 改 Rust：`./scripts/check.sh --quick rust`；加/改适配器数据与 guide 边界：`node scripts/qa/check-guide-boundaries.mjs` + `./scripts/check.sh --quick rust`。
- 改权限/签名/发布脚本：`./scripts/repository-hygiene.test.mjs` 相关测试（经 `pnpm test:release-tools`）与 `./scripts/check.sh`；涉及真实 macOS 权限时用 `install-app.sh` 验证并记录结果。
- 交付前统一：`node scripts/check.mjs`，并确认输出里每道门禁都是勾；`git diff --check` 无输出。

## 回复里的验证说明

交付回复至少包含：

1. 改了哪些文件/模块；
2. 实际跑过的命令与结果（通过/失败数量、关键输出）；
3. 没跑或没条件验证的内容（例如原生 Windows DPI、Wayland、真实 macOS 权限/真机视觉确认）；
4. 下一步建议（若有占位配置/人工确认）。

不要把未执行为说成通过；如果检查失败且未修复，直接说明失败项与当前阻塞点。
