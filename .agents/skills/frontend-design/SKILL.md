---
name: frontend-design
description: 为 please-guide-me 新增或修改窗口界面、布局、组件、样式、交互态、文案或 i18n 时使用，按项目设计系统与 token 执行。
---

# 前端设计与实现（please-guide-me）

先读 `AGENTS.md` 与 `.agents/rules/frontend-design.md`；涉及 guide 悬浮球/引导卡片再读 `.agents/rules/guide-domain.md`。

## 动手前

1. 有交接包先 `node scripts/handoff.mjs start`。
2. 写三行设计读法（窗口/页面类型与使用者、一个最重要的动作、三个可见特征与主路径），放进交接或回复；写不出就先别写代码。
3. 找同类窗口/组件与现有样式，确认用哪些 token、主题、状态与按钮类；不引入与项目无关的视觉风格。

## 改动时

- 上游共享界面只用 `src/styles/design-system.css` 的 `--kiri-*` token 与 `.kiri-dark`/`.kiri-hud` 语义；不散落魔法色值/间距；需要新 token 先在 `:root` 与 `.kiri-dark` 成对定义。
- guide 专属视觉留在 `src/features/guide/guide-ball.css` / `guide-card.css`，颜色在 CSS 不在 TSX；引导前端只允许引入 `react`、`@tauri-apps/*` 与自身目录（`[机检 G5]`），不写死平台名（`[机检 G3]`）。
- 一屏一个观点、一个主操作；不做多余仪表盘/说明段落/多语言切换。
- 动态区域给齐空/加载/错误/边界四态；错误与空态给可执行下一步，不暴露内部路径或堆栈。
- 按钮用语义化元素与带 `:hover` 样式表的类名（`kiri-` 等前缀），补齐 `:focus-visible`、禁用可见态；hover 写在样式表，不用 JS 改样式。
- 浮动窗口根节点 `overflow: hidden`、无多余滚动条；布局/字体变化影响窗口高度或点击区域时同步 hit rect/高度逻辑并验证。
- 上游共享界面文案进 `src/i18n/` 18 种 locale key（`en` 基准），不留孤儿 key、不静态 import 非 en locale；guide 中文文案与知识库数据保持一致。
- 不顺手改范围外 UI；发现既有问题只报告。

## 收尾

- 跑 `pnpm exec tsc --noEmit`、`./scripts/check.sh --quick frontend`（`pnpm build` + `pnpm test:release-tools`）；交付前 `node scripts/check.mjs` 与全量 `./scripts/check.sh`。
- 按反廉价清单自查：无渐变横幅/大阴影堆砌/无意义动效、无 emoji 代图标、强调色 ≤1 处、正文中性色、空态不是只有「暂无数据」。
- 回复附上三行设计读法、改动文件、验证结果；无法做人工视觉/真机确认时明确写「未做人工视觉确认」，不谎称看过。
