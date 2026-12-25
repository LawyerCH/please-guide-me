# please-guide-me

please-guide-me 是在 [Kiri](https://github.com/yuxino/kiri) 基础上做的本地优先桌面工具：保留截图、OCR、长截图、录屏与素材库能力，并围绕「引导球」增加软件按钮识别与分步指引。

## 和上游 Kiri 的关系

- 产品名、安装包名、macOS Bundle ID（`com.pleaseguideme.app`）、Linux 桌面文件、Windows 自启动项和更新源标识属于 please-guide-me。
- 为兼容已有素材库、内部协议和后续同步上游，以下内部名称继续保留 `kiri`：
  - Rust crate / 可执行文件名 `kiri`、`kiri_lib`
  - WebView 内部协议 `kiri://`
  - 托管素材库目录名 `Kiri Library`
  - `KiriIcon`、`kiri-*` 样式类与 `kiri-*` 事件名
- 上游的 README、历史发布说明和多数使用指南仍指向 Kiri，供对照查阅；本文件与根目录 README 是 please-guide-me 自己的说明。

## 桌面入口

- 控制面板默认不打开；macOS 上 Dock 图标默认隐藏。
- 打开控制面板的方式：
  1. 右键点击悬浮球，在菜单中选择「打开控制面板」。
  2. 点击顶部菜单栏的 please-guide-me 图标，在菜单中选择「打开控制面板」。
- 顶部菜单栏图标左键单击也会弹出菜单；菜单中的退出、偏好设置等行为沿用上游。
- 单实例：再次启动时只唤起已有实例并显示控制面板，不再另开一份。
- macOS 使用 `ActivationPolicy::Accessory`；隐藏/显示 Dock 图标可在控制面板中切换，状态保存在应用配置目录的 `dock-visibility.json`。

## 引导球

1. 点击悬浮球后进入待命状态，切到目标应用再点一次悬浮球，或再次点击待命状态的球，开始选区。
2. 也可以按住悬浮球拖动到任意位置；位置会记住，重新出现时仍回到球的正上方。
3. 选区覆盖层会直接给出当前应用可用的操作提示；单击目标按钮或拖拽框选后松开。
4. 后端用截图、OCR 词框与按钮边缘分割匹配目标，再查平台适配器和知识库；结果由可拖拽的卡片展示，包含步骤、示例、提示与语音朗读。
5. 没有适配器的应用不会硬套其它软件的知识；已适配但没认出按钮时，提供重新选区。

### 数据位置

- 平台适配器与识别规则：`src-tauri/resources/guide/platforms.json`
- 应用知识库：`src-tauri/resources/guide/knowledge/<id>.json`
- 卡片上的知识库版本、来源说明、选区提示都由数据生成，不在界面代码里写死某个应用名。

新增一个应用时，在 `platforms.json` 增加适配器条目、在 `knowledge/` 放入对应知识文件，并在 `src-tauri/src/guide/knowledge.rs` 注册该知识库（当前为 `include_str!` 内嵌 + 分发）；再运行 `node scripts/qa/check-guide-boundaries.mjs` 与截图选区/知识匹配测试。

## 代码结构

| 位置 | 职责 |
| --- | --- |
| `src-tauri/src/guide/` | 后端 guide 功能域：识别、平台上下文、知识库、悬浮球/卡片窗口、选区与结果命令 |
| `src-tauri/resources/guide/` | 平台适配器与知识库数据 |
| `src/features/guide/` | 引导球（`GuideBall.tsx`）与结果卡片（`GuideCard.tsx`）及样式 |
| `src/windows/OverlayWindow.tsx` | 与上游共用的选区覆盖层，接收 `guide` 模式与提示 |
| `src/features/capture`、其余 `src/` | 上游截图、录屏、OCR、素材库界面 |

前端窗口标签为 `guide-ball`、`guide-card`；权限在 `src-tauri/capabilities/guide.json` 单独声明，不放进默认权限文件。

## 构建与验证

```bash
pnpm install
pnpm exec tsc --noEmit
pnpm build
pnpm test:release-tools
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
./scripts/check.sh
```

macOS 本地调试：

```bash
pnpm tauri dev
```

权限相关改动需要用 `./scripts/install-app.sh` 和稳定的 `PLEASE_GUIDE_ME_SIGNING_IDENTITY` 验证；不要使用 ad-hoc 签名或 `tccutil reset`。

## AI 开发机制

- 常驻铁律：根目录 `AGENTS.md`（≤80 行 / ≤4096 B，由 `check-repo-invariants.py` 机检）。
- 唯一权威源：`.agents/`——主题规则在 `.agents/rules/`，项目技能在 `.agents/skills/`，配置唯一源 `.agents/kit.json`，会话交接在 `.agents/handoff/`。
- 客户端入口：`CLAUDE.md`、`.trae/rules/agents.md`；`.claude/skills/`、`.claude/rules/`、`.trae/skills/`、`.trae/rules/<主题>.md` 由 `node scripts/sync-agent-entry.mjs --write` 生成，不手改。
- 门禁：`node scripts/check.mjs` 依次跑 stub 与入口指针、交接包体检、常驻红线与预算、规则机制自检、guide 领域边界、项目全量检查；迭代用 `./scripts/check.sh --quick frontend|rust|ci`。
- 交接：新任务 `node scripts/handoff.mjs new --title "..."`；接手 `node scripts/handoff.mjs start`；收尾 `node scripts/handoff.mjs done`。`CURRENT.md`、`LOG.md`、`archive/` 为本地生成物，已忽略。
- 维护规则只改 `.agents/` 与 `AGENTS.md`；能机检的规则必须落到门禁脚本并登记到 `.agents/kit.json`，详见 `.agents/README.md`、`.agents/rules/workflow.md`、`.agents/rules/verification.md`。

## 发布前必须替换的产品配置

仓库里的以下项目是占位值，第一次对外发布前要改成自己的：

- `src-tauri/tauri.conf.json`：`plugins.updater.endpoints`、`plugins.updater.pubkey`
- `src-tauri/src/updates.rs`、`scripts/updater-manifest.mjs`、README 中的 GitHub 仓库地址
- 发布签名证书：设置 `PLEASE_GUIDE_ME_SIGNING_IDENTITY`，或创建 `scripts/please-guide-me-release-identity.txt`；不要复用上游 Kiri 的签名身份
- 更新签名私钥：`PLEASE_GUIDE_ME_UPDATER_KEY_PATH`，默认在用户目录的 `please-guide-me Release Signing/updater.key`
- CI 工作流与密钥（`.github/workflows/` 仍继承自上游结构，需要换成本仓库的 secrets 和签名配置）

## 同步上游

上游远程保留为只读来源：

```bash
git remote add upstream https://github.com/yuxino/kiri.git
git fetch upstream
git merge upstream/main
```

冲突通常集中在 `src-tauri/src/lib.rs`、`src-tauri/src/commands.rs`、`src-tauri/tauri.conf.json` 和 i18n 文案。优先保持 guide 功能域目录与数据文件独立，避免把 guide 代码重新写回 `src/windows/` 或默认 capability；品牌替换后先跑完整测试，再检查是否又出现单独的 `Kiri` 用户文案。
