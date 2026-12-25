# please-guide-me

please-guide-me 是一个**本地优先的桌面操作引导工具**：用户遇到不知道用途的按钮时，点击桌面悬浮球，选择目标按钮，就能得到该按钮在当前软件里的用途、操作步骤、示例和语音讲解。它同时是 [Kiri](https://github.com/yuxino/kiri) 的本地优先分支，保留了截图、OCR、长截图、录屏与本地素材库能力。

## 产品定位与预设目标

### 当前版本已经实现

- 引导球常驻桌面、可拖动并记住位置；单击进入待命，再单击或拖选区开始识别。
- 选区支持单击或拖拽；后端使用截图、OCR 词框与按钮边缘识别目标，再用平台适配器与本地知识库生成讲解卡片。
- 卡片默认显示在悬浮球正上方、支持拖动，可重新选区、再听一遍或换一个按钮。
- 控制面板默认不打开；macOS 默认使用 `Accessory` 策略隐藏 Dock 图标。用户只能通过悬浮球右键菜单或顶部菜单栏菜单打开控制面板；Dock 图标可在控制面板里重新显示。
- 单实例运行；保持 Kiri 的本地优先约束：不上传截图、无账号、无遥测、无自动远程 OCR 重试；远程 OCR 必须逐图明确告知并确认。
- 当前内置平台适配器与知识库：WorkBuddy；数据位于 `src-tauri/resources/guide/`。

### 预设目标（规划中，尚未全部实现）

- 扩展更多桌面软件的平台适配器与知识库，并在界面与文档里清楚区分“已适配 / 未适配”。
- 从单个按钮讲解扩展为分步任务引导、可回看的示例与更自然的语音交互。
- 可选的 AI 增强：只有用户明确触发、明确看到服务来源、模型、发送数据大小与范围并确认后，才调用用户配置的服务；默认保持本地规则运行，不做后台静默上传或自动重试。
- 让应用知识包、适配器与语言资源可以独立验证、独立贡献。

> 当前引导不调用云端大模型；上面列出的 AI 能力属于目标，不应在发布说明或界面中当作已上线功能宣传。

## 和上游 Kiri 的关系

- 产品名、安装包名、macOS Bundle ID（`com.pleaseguideme.app`）、Linux 桌面文件、Windows 自启动项、日志与更新源标识属于 please-guide-me。
- 为了兼容既有素材库、内部协议和后续合并上游，以下内部名称继续保留 `kiri`：
  - Rust crate / 可执行文件名 `kiri`、`kiri_lib`
  - WebView 内部协议 `kiri://`
  - 托管素材库目录名 `Kiri Library`
  - `KiriIcon`、`kiri-*` 样式类与 `kiri-*` 事件名
- `docs/readme/`、`docs/usage*`、历史发布说明等大多仍沿用上游 Kiri 文案，供对照查阅；根目录 [README](../README.md) 与本文件是 please-guide-me 自己的产品说明。

## 桌面入口

- 控制面板默认不打开；macOS 上 Dock 图标默认隐藏。
- 打开控制面板的两种方式：
  1. 右键点击悬浮球，在菜单中选择「打开控制面板」。
  2. 点击顶部菜单栏的 please-guide-me 图标，在菜单中选择「打开控制面板」。
- 顶部菜单栏图标左键单击同样弹出菜单；退出、偏好设置等行为沿用上游。
- 单实例：再次启动时只唤起已有实例并显示控制面板，不再另开一份。
- macOS 使用 `ActivationPolicy::Accessory`；隐藏/显示 Dock 图标可在控制面板中切换，状态保存在应用配置目录的 `dock-visibility.json`。

## 引导球

1. 单击悬浮球进入待命；切到目标应用后再点一次（或再次点击待命状态的球）开始选区。
2. 也可以按住悬浮球拖到任意位置；位置会记住，重新出现时卡片仍显示在球的正上方。
3. 选区覆盖层会给出当前应用可用的操作提示；单击目标按钮或拖拽框选后松开。
4. 后端用截图、OCR 词框与按钮边缘分割定位目标，再查平台适配器和知识库；结果由可拖拽的卡片展示，包括步骤、示例、提示与系统语音朗读。
5. 未适配的应用不会套用其它软件的知识；已适配但没认出按钮时，提供重新选区；卡片可拖动并记住位置。

### 数据位置

- 平台适配器与识别规则：`src-tauri/resources/guide/platforms.json`
- 应用知识库：`src-tauri/resources/guide/knowledge/<id>.json`
- 卡片上的知识库版本、来源说明、选区提示来自上述数据，不把具体应用名写死在通用界面里。

新增应用：在 `platforms.json` 增加适配器条目，在 `knowledge/` 放入对应知识文件，并在 `src-tauri/src/guide/knowledge.rs` 注册知识库（当前使用 `include_str!` 内嵌并分发）；随后运行 `node scripts/qa/check-guide-boundaries.mjs` 以及相关的选区、知识匹配测试。

## 代码结构

| 位置 | 职责 |
| --- | --- |
| `src-tauri/src/guide/` | 后端引导功能域：平台上下文、识别、知识库、悬浮球/卡片窗口、选区与结果命令 |
| `src-tauri/src/commands/` | 共享命令编排按领域拆分：`library`、`media`、`capture`、`capture_confirm`、`capture_io`、`editor`、`recording`、`recording_control`、`recording_engine`、`recording_finalize`、`app` 与 `tests/<领域>`；`commands.rs` 只保留共享 DTO 与转发 |
| `.agents/rules/feature-modules.md` | 新功能模块契约：登记 `.agents/kit.json` 的 `features`、目录/命令/权限边界与后端 2000 行预算 |
| `src-tauri/resources/guide/` | 平台适配器与知识库数据 |
| `src/features/guide/` | 引导球（`GuideBall.tsx`）、结果卡片（`GuideCard.tsx`）与样式 |
| `src/windows/OverlayWindow.tsx` | 与上游共用的选区覆盖层，接收 `guide` 模式与提示 |
| `src/features/licenses/` | 开源许可查看器、样式与生成的许可清单 |
| `src/features/capture`、其余 `src/` | 上游截图、录屏、OCR、素材库界面 |
| `.agents/` | AI 开发规范、项目技能、规则与门禁配置的唯一权威源 |
| `LICENSES/` | 上游与内置组件的许可全文及说明 |

前端引导窗口标签为 `guide-ball`、`guide-card`；权限在 `src-tauri/capabilities/guide.json` 单独声明，不放进默认权限文件。

## 许可与合规

本仓库不是单一许可证项目，各层分别处理：

- **自有代码、品牌与文档**：当前为专有（All Rights Reserved，SPDX `LicenseRef-PleaseGuideMe-Proprietary`），见根目录 [`LICENSE`](../LICENSE)。未来是否开源、采用哪种许可，由项目所有者另行决定。
- **上游 Kiri（MIT）**：原始版权与许可全文逐字保留在 [`LICENSES/KIRI-MIT.txt`](../LICENSES/KIRI-MIT.txt)。
- **内置 OCR 运行时（Apache-2.0）**：全文保留在 [`LICENSES/Apache-2.0.txt`](../LICENSES/Apache-2.0.txt)，原始 NOTICE 在 `src-tauri/ocr/NOTICE.txt`。
- **第三方 JavaScript / Rust 依赖**：由 `scripts/generate-license-notices.mjs` 生成 [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md)，并在「设置 → 关于 → 开源许可」中展示。
- 安装包打包时会带上根目录 `LICENSE`、`NOTICE`、`THIRD_PARTY_NOTICES.md` 与 `LICENSES/` 目录（见 `src-tauri/tauri.conf.json` 的 `bundle.resources`）。

依赖或许可文件变化后运行：

```bash
pnpm licenses:generate
pnpm licenses:verify
```

详细规则、变更许可时的步骤与常见问题见 [docs/licenses.md](licenses.md)。

## 构建与验证

```bash
pnpm install
pnpm check:fast
pnpm build
pnpm test:release-tools
pnpm test:agent-gates
pnpm licenses:verify
node scripts/check.mjs
./scripts/check.sh
cargo test --locked --manifest-path src-tauri/Cargo.toml --all-targets
```

- 迭代单层用 `./scripts/check.sh --quick frontend|rust|ci`；完整门禁用 `./scripts/check.sh` 或 `node scripts/check.mjs`。
- 门禁超时可用 `AGENTS_GATE_TIMEOUT_MS` / `AGENTS_PROJECT_TIMEOUT_MS` 临时调整。
- `pnpm licenses:generate` 需要本机 `cargo`、`rustc` 与 `pnpm`，用于读取当前主机的 Rust 目标；`pnpm licenses:verify` 不调用 Cargo，适合 CI 与提交前快速检查。

macOS 本地调试：

```bash
pnpm tauri dev
```

权限相关改动需要用 `./scripts/install-app.sh` 和稳定的 `PLEASE_GUIDE_ME_SIGNING_IDENTITY` 验证；不要使用 ad-hoc 签名或 `tccutil reset`。

## AI 开发机制

- 常驻铁律：根目录 `AGENTS.md`（≤80 行 / ≤6144 B；预算唯一源是 `.agents/kit.json` 的 `agentsBudget`，由 `check-repo-invariants.py` 与 `check-agent-mechanism.mjs` 共同机检）。
- 唯一权威源：`.agents/`——主题规则在 `.agents/rules/`，项目技能在 `.agents/skills/`，配置唯一源 `.agents/kit.json`，会话交接在 `.agents/handoff/`。
- 客户端入口：`CLAUDE.md`、`.trae/rules/agents.md`，以及 `.claude/`、`.trae/` 下的技能与规则副本，由 `node scripts/sync-agent-entry.mjs --write` 生成，不手改。
- 门禁：`node scripts/check.mjs` 依次跑入口指针、交接包体检、常驻红线与预算、许可清单校验、规则机制自检、guide 领域边界、功能模块边界与后端预算、项目全量检查；迭代用 `node scripts/check.mjs --fast`；门禁/同步/交接脚本改动跑 `pnpm test:agent-gates`，CI 的 fast-checks 会跑 `--fast` 与这份测试。
- 功能契约：新增功能或拆分后端前先读 `.agents/rules/feature-modules.md`，在 `.agents/kit.json` 的 `features` 登记，并跑 `node scripts/qa/check-feature-boundaries.mjs`（`[机检 F1]`–`[机检 F5]`）；当前不做插件系统，后端单文件上限与 legacy 基线、前端共享白名单都在 `.agents/kit.json` 的 `featureBoundaries` 配置。
- 交接：复杂或跨会话任务建议留交接包：`node scripts/handoff.mjs new --title "..."`；接手 `node scripts/handoff.mjs start`；收尾 `node scripts/handoff.mjs done`。`CURRENT.md`、`LOG.md`、`archive/` 为本地生成物，已忽略。
- 维护规则只改 `.agents/` 与 `AGENTS.md`；能机检的规则必须落到门禁脚本并登记到 `.agents/kit.json`，详见 `.agents/README.md`、`.agents/rules/workflow.md`、`.agents/rules/verification.md`。

## 发布前必须替换的产品配置

GitHub 仓库地址已按 `origin` 写入 `CONTRIBUTING.md`、`src-tauri/src/updates.rs`、`scripts/updater-manifest.mjs` 与 `src-tauri/tauri.conf.json` 的 updater endpoints。第一次对外发布前仍必须处理：

- **更新签名公钥**：`src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 目前仍是上游 Kiri 的 minisign 公钥，不能用于本项目发布。请用 Tauri CLI 生成自己的更新签名密钥，替换该公钥，并把对应私钥与密码配置为仓库 secrets `TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`；公钥与私钥不一致会让已安装客户端拒绝更新。
- 发布签名证书：设置 `PLEASE_GUIDE_ME_SIGNING_IDENTITY`，或创建 `scripts/please-guide-me-release-identity.txt`；不要复用上游 Kiri 的签名身份。
- 更新签名私钥：`PLEASE_GUIDE_ME_UPDATER_KEY_PATH`，默认在用户目录的 `please-guide-me Release Signing/updater.key`。
- CI 工作流与密钥（`.github/workflows/` 仍继承自上游结构，需要换成本仓库的 secrets 和签名配置）。
- 如果计划在非 macOS 平台发布，请在对外发布前于对应系统重新运行 `pnpm licenses:generate`（生成的依赖清单记录了 `rustTarget`）。

## 同步上游

上游远程保留为只读来源：

```bash
git remote add upstream https://github.com/yuxino/kiri.git
git fetch upstream
git merge upstream/main
```

冲突通常集中在 `src-tauri/src/lib.rs`、`src-tauri/src/commands.rs` 与 `src-tauri/src/commands/` 各领域模块、`src-tauri/tauri.conf.json` 和 i18n 文案。优先保持 guide 功能域目录与数据文件独立，避免把 guide 代码重新写回 `src/windows/` 或默认 capability；上游改动落到 `commands/*.rs` 对应领域，不要重新堆回 `commands.rs`。合并上游时注意保护根 `LICENSE` 的专有声明以及 `LICENSES/KIRI-MIT.txt`；不要直接把上游的许可文件覆盖到本仓库根目录。
