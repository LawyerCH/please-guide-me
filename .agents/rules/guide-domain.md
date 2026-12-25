# guide 引导功能域规范

## 何时读

改引导球（`guide-ball`）、引导卡片（`guide-card`）、引导选区提示、平台适配器 `platforms.json`、知识库 `knowledge/*.json`、匹配/朗读流程或 guide 窗口权限时必读。

## 领域边界

| 层 | 位置 | 职责 |
| --- | --- | --- |
| 后端域 | `src-tauri/src/guide/`（`mod.rs`、`window.rs`、`knowledge.rs`、`speech.rs`） | 状态、命令、窗口/菜单/位置、数据加载匹配、朗读 |
| 数据 | `src-tauri/resources/guide/platforms.json`、`knowledge/<id>.json` | 适配器识别规则、capture hint、知识库正文 |
| 前端域 | `src/features/guide/`（`GuideBall.tsx`、`GuideCard.tsx`、`types.ts`、`guide-ball.css`、`guide-card.css`） | 悬浮球与引导卡片 UI，只依赖 React/Tauri API/自身目录 |
| 共用覆盖层 | `src/windows/OverlayWindow.tsx` | 通用选区覆盖层，消费 guide 会话的提示/hint，不把 guide 逻辑写回覆盖层 |

- 窗口标签固定 `guide-ball` / `guide-card`；权限只在 `src-tauri/capabilities/guide.json`，不得并入默认权限或其它 capability `[机检 G2]`。
- guide 模块的 Tauri 命令统一 `guide_` 前缀，并在 `src-tauri/src/lib.rs` 注册 `[机检 G4]`。
- guide 前端不得 `import` 域外模块（只允许 `react`、`@tauri-apps/*`、`./` 自身文件），不得直接使用网络 API `[机检 G5]`。

## 数据驱动（必须遵守）

- 平台名称、bundle ids、exe 名、宿主应用、窗口标题包含词、capture hint、知识库都由 `platforms.json` + `knowledge/*.json` 驱动；生产代码（`src/` 与 `src-tauri/src/guide/*.rs` 的 `#[cfg(test)]` 之前部分）不得出现 `platforms.json` 里的应用显示名或 `app_names` `[机检 G3]`。测试夹具可写死，但必须放在 `#[cfg(test)]` 模块或测试文件。
- `platforms.json` 条目字段：`id`、`name`、`knowledge`、`capture_hint`，以及至少一个识别字段（`bundle_ids` / `exe_names` / `app_names` / `window_title_contains`，可用 `host_bundle_ids` / `host_app_names` 限定浏览器宿主）。
- 知识库顶层：`{"app": "<必须与适配器 name 相同>", "version": "<来源版本>", "entries": [...]}`；每条 entry 需 `id/title/category/summary/example/tip` 与 `steps/keywords`，`id` 唯一 `[机检 G1]`。
- 新增一个应用：在 `platforms.json` 加入适配器、在 `knowledge/` 放入知识文件，并在 `knowledge.rs` 注册该知识库（当前模式为 `include_str!` 内嵌 + `knowledge_for_adapter` 分发）；只放数据不注册会由 `[机检 G1]` 拒绝。
- 未适配应用必须返回明确未知结果，不套用其它软件的知识；已适配但未匹配到条目时提供重新选区/重试。用户卡片来源/版本/提示从数据读取，不写死文案里的软件名。

## 流程约束

1. 左键点击球只进入待命（armed），不立即截图；Esc/再次点击/超时等退出路径保持可取消；右键弹出原生菜单（打开控制面板、隐藏悬浮球等）。
2. 真正开始选区前必须先隐藏引导卡片并停止朗读，防止卡片被冻结进截图/选区背景；相关顺序改动要跑 Rust guide 测试与真实开发验证。
3. 目标应用上下文由 `platform::frontmost_application`（目标窗口栈）解析，不用 `NSWorkspace.frontmostApplication` 判断目标（悬浮球自己会成为前台）；适配器匹配失败/未知要走未知分支。
4. 鼠标位置：悬浮球默认贴屏幕右下安全区；卡片默认位于球的正上方（按最后上报高度定位并夹取在屏幕/球范围内）；球和卡片都可拖动，位置只存在于当前运行期状态，重启回到默认。
5. 原生右键菜单必须锚定在球上方并位于球窗口层级之上（`popup_menu_at` + 平台窗口层级处理），否则会出现「菜单与悬浮球重叠/被球盖住」——这是已验证过的真实坑点，改菜单定位时保留 `platform::set_window_below_popup_menu` 逻辑。
6. 点击命中/拖动区域由 DOM 上报到 Rust（`guide_set_card_hit_rects` / `guide_sync_card_hit_test`）；改卡片布局、按钮或字体后检查 hit rect 与窗口高度同步。

## 调试排查

- 引导日志带 `[guide]` 前缀（`log::warn!`/`log::error!`）；排查时先看控制台日志与窗口状态，不要靠猜。
- 本地验证优先：`cargo test --manifest-path src-tauri/Cargo.toml guide`（或 `--quick rust`）；数据/边界改动跑 `node scripts/qa/check-guide-boundaries.mjs`；真实点击/截图/OCR 链路需在开发 app 人工或隔离 harness 验证，不在真实用户素材库上做合成截图。
- 不要用 ad-hoc 签名或 `tccutil reset` 修开发权限，按 `.agents/rules/project-boundaries.md`。

## 验证清单

- `node scripts/qa/check-guide-boundaries.mjs` 通过（`[机检 G1]`–`[机检 G5]`）。
- `pnpm exec tsc --noEmit` 与 `cargo check --manifest-path src-tauri/Cargo.toml` / `cargo test --manifest-path src-tauri/Cargo.toml`。
- 改 UI/样式时跑 `pnpm build`；改数据时验证新增平台在未知/已适配两类样例上的结果；未做的真机验证如实写在交接/回复中。
