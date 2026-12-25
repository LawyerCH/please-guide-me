# 前端设计与交互规范

## 何时读

新增/改动页面、窗口 UI、布局、组件、样式、交互状态、文案或 i18n 时；做 UI 评审时对照使用。

## 改动前

- 先在回复/交接里写三行设计读法：① 窗口/页面类型与使用者；② 用户在这里最重要的一个动作；③ 三个可见特征与主路径。三行写不出就先别写代码。
- 先读现有实现与相邻样式，复用已有组件/token；优先沿用同类窗口的布局、间距与交互，不另起一套。
- 一屏一个观点：一个主操作；不默认做仪表盘、总览统计、说明段落、多语言切换、多主题切换。

## 设计系统与 token

- 上游共享界面颜色/间距/圆角/动效只用 `src/styles/design-system.css` 的 `--kiri-*` token（例：`--kiri-accent`、`--kiri-canvas`、`--kiri-label`、`--kiri-surface-border`、`--kiri-space-standard`、`--kiri-radius-control/card`、`--kiri-motion-hover`）；不要散落魔法 hex/rgba。
- 深浅主题：共享界面所有文字、边框、背景走主题变量（`:root` 与 `.kiri-dark`）；不要写死亮色导致暗色主题失真。`.kiri-hud` 是暗色半透明覆盖层语义。
- guide 专属视觉（悬浮球暖色 radial gradient、引导卡片暖色系）在 `src/features/guide/guide-ball.css` 与 `guide-card.css` 内维护；颜色留在 CSS，不在 TSX 里写内联色值；引导卡片是固定浅色卡片，不强行套全局主题变量。
- 间距优先 4/8/12/16/24/32 阶梯，字号 3–5 级，圆角 2–3 级；新组件不要堆魔法数字。

## 交互与状态

- 动态区域四态齐备：空态、加载态、错误态、边界态（超长文本/缺字段/无结果）；guide 卡片覆盖加载、错误、已适配结果、已适配未认出、未适配未知应用。
- 按钮/可点控件：使用 `<button>` 或明确语义；可交互按钮必须有带样式表 `:hover` 的类名、`:focus-visible` 焦点样式、禁用时至可见（禁用态不能被 hover 样式覆盖）；hover 效果写在样式表，不用 `onMouseEnter` 改样式。
- 类名遵循交互态测试约定（`kiri-` 等前缀 + 对应样式表有 `:hover` / disabled 规则）；新增共享控件同时满足 focus/press/disabled 契约。
- 浮动窗口（overlay、guide 卡片/悬浮球、pin、ripple 等）根节点 `overflow: hidden`，不出现多余滚动条；内容加长时先改高度同步/布局，不留被裁切的操作。
- 悬浮窗口位置/点击区域若依赖 DOM 尺寸，改布局或字体后必须同步相关 hit rect/高度逻辑，并检查多显示器/缩放边界。
- 反廉价清单：不用渐变横幅/大阴影堆砌/无意义动效；不用 emoji 代替正式图标；一屏 ≥3 个强调色、正文用主题色而非中性色、空态只写「暂无数据」都算未完成。

## 文案与 i18n

- 上游共享界面：所有用户可见文案走 `src/i18n/` 的 18 种 locale key，`en` 为基准；新增/改名/删除 key 同步全部语言文件，不留孤儿 key；不得新增静态非 `en` locale import。
- guide 专属界面当前中文优先，文案放组件/数据文件并保持与知识库一致；若未来引入多语言，沿用共享 i18n 约束。
- 错误/空态给用户可执行下一步，不只报错原因；不暴露内部路径/堆栈。

## 验证

- 改完跑 `pnpm exec tsc --noEmit` 与 `pnpm build`；UI/交互改动跑 `pnpm test:release-tools`（含 interaction-states、i18n 等测试），交付前 `./scripts/check.sh`。
- 视觉改动按真实操作在桌面宽度与窄宽度各看一遍；无法人工确认时在交接/回复里写明「未做人工视觉确认」，不谎称看过。
- 相关机检：`scripts/qa/check-guide-boundaries.mjs`（`[机检 G3]`、`[机检 G5]`）、`scripts/repository-hygiene.test.mjs`、`scripts/interaction-states.test.mjs`。
