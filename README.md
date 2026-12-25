<div align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="please-guide-me">
  <h1>please-guide-me</h1>
  <p><strong>不懂某个按钮怎么用，就点一下桌面上的悬浮球。</strong><br/>本地优先的桌面操作引导工具：识别你点的按钮，结合当前软件的知识给出步骤、示例和语音讲解。</p>
  <p><a href="docs/please-guide-me.md"><strong>产品与开发说明</strong></a> · <a href="docs/licenses.md">许可与合规</a> · <a href="docs/usage.zh-CN.md">操作指南（沿用上游）</a> · <a href="https://github.com/yuxino/kiri">上游 Kiri</a></p>
</div>

![please-guide-me 引导球与操作指引卡片示意](docs/assets/readme-preview.png)

## 现在能做什么

- **悬浮球优先的入口**：桌面右下角常驻一个可拖动的引导球；**控制面板默认不打开，macOS 上 Dock 图标默认隐藏**。
- **只有两种方式打开控制面板**：右键点击悬浮球，或在顶部菜单栏的 please-guide-me 菜单中点击「打开控制面板」。菜单栏图标也支持左键单击弹出菜单。
- **两步引导**：单击悬浮球进入待命，切到目标软件再点一次（或再次点击待命状态的球）开始选区；单击目标按钮，或拖拽框选后松开。
- **本地识别与讲解**：后端用截图、OCR 词框和按钮边缘识别目标，再按平台适配器与本地知识库返回步骤、示例、提示，并可用系统语音朗读。
- **可拖动、可重试的指引卡片**：卡片默认出现在悬浮球正上方并跟随球的位置；用户可以拖动卡片；没认出按钮时可以重新选区。未适配的应用会明确说明，不会把其它软件的知识硬套过来。
- **当前内置适配**：WorkBuddy（知识库随安装包离线提供）；平台适配器与知识库按应用拆分，新增应用只需增加数据与适配器注册。
- **本地优先**：引导所需的截图、选区、知识库和识别都在本机处理，不要求账号，不上传截图；没有静默上传、遥测或自动远程 OCR 重试。
- **保留的上游 Kiri 能力**：控制面板中仍可使用截图与标注、滚动长截图、离线 OCR 与文字历史、二维码识别、MP4/GIF 录屏与视频剪辑、本地素材库与回收站；支持 18 种界面语言。

## 预设目标

以下是产品方向，**不代表当前版本已经全部实现**：

- **从 WorkBuddy 扩展到更多桌面软件**：为常见办公与创作工具建立独立的平台适配器和可离线更新的知识库，并明确标注“已适配 / 未适配”。
- **更完整的引导体验**：从“解释单个按钮”扩展到分步任务引导、可回看的操作示例与更自然的语音讲解；保持引导入口不打断用户手头操作。
- **可选、可解释的 AI 增强**：在用户明确触发、明确告知服务来源、模型、发送范围与数据大小的前提下，才可能把选区或问题发送给用户配置的 AI 服务；默认保持本地规则运行，不做静默上传或后台自动重试。
- **清晰的扩展与贡献机制**：让新增应用知识、平台适配与界面语言可以独立验证，不把某个应用名称写死在通用界面里。

> 当前版本的引导由本地规则、OCR 与知识库驱动，**不包含云端大模型问答**；任何 AI 增强需要重新评估隐私说明、用户确认流程和发布说明。

## 开始使用

1. 启动 please-guide-me。控制面板不会自动打开，macOS 上 Dock 也不会出现图标。
2. 需要控制面板时：**右键悬浮球**，或点击**顶部菜单栏的 please-guide-me 图标**，选择「打开控制面板」。
3. 引导：点击悬浮球进入待命，切到要请教的软件，再点一次悬浮球；单击目标按钮或拖拽框选，查看卡片并点击「再听一遍」或「换一个按钮」。
4. 控制面板中的截图、录屏、OCR 等沿用上游操作：截图快捷键默认 `⇧⌘A`（macOS）/ `Shift+Ctrl+A`（Windows / Linux X11）；截图按 `Enter` 完成，`Esc` 取消。

[产品与开发说明](docs/please-guide-me.md) · [使用与常见问题](docs/usage.zh-CN.md) · [视频剪辑](docs/video-editing.zh-CN.md) · [Linux](docs/linux.md) · [隐私说明](docs/privacy/zh-CN.md)

## 开发与 AI 协作

- 常驻规则与入口见 [`AGENTS.md`](AGENTS.md)；唯一权威规则、技能和门禁配置在 [`.agents/`](.agents/README.md)，客户端入口由脚本同步。
- 常用命令：`pnpm check:fast`（快速门禁）、`node scripts/check.mjs`（完整门禁）、`./scripts/check.sh --quick frontend|rust|ci`（迭代检查）。
- 新功能模块契约与后端拆分规范见 [`.agents/rules/feature-modules.md`](.agents/rules/feature-modules.md)：功能在 `.agents/kit.json` 的 `features` 登记，后端单文件硬上限 2000 行；暂不做插件系统。
- 改动依赖或许可文件后运行 `pnpm licenses:generate`，提交前运行 `pnpm licenses:verify`（无需 Cargo 的离线校验）。
- 贡献流程见 [CONTRIBUTING.md](CONTRIBUTING.md)；目录结构、发布清单与上游同步见 [docs/please-guide-me.md](docs/please-guide-me.md)。

## 许可与第三方声明

这个仓库包含**不同许可层**，不是整库单一开源协议：

- **please-guide-me 自有代码、品牌与文档**：当前默认专有，保留所有权利，尚未选定开源许可。见根目录 [`LICENSE`](LICENSE)。
- **上游 Kiri 衍生部分**：继续遵循 MIT，原始版权与许可全文保留在 [`LICENSES/KIRI-MIT.txt`](LICENSES/KIRI-MIT.txt)。
- **内置离线 OCR 运行时**（nbocr / PaddleOCR / MNN）：Apache-2.0，全文见 [`LICENSES/Apache-2.0.txt`](LICENSES/Apache-2.0.txt) 与 [`src-tauri/ocr/NOTICE.txt`](src-tauri/ocr/NOTICE.txt)。
- **JavaScript / Rust 第三方依赖**：许可清单见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)；安装后的应用可在「设置 → 关于 → 开源许可」中查看。
- **归属说明**：见 [`NOTICE`](NOTICE)；管理方式与未来变更许可的步骤见 [`docs/licenses.md`](docs/licenses.md)。

## 致谢

please-guide-me 基于 [yuxino/kiri](https://github.com/yuxino/kiri)（MIT）及其贡献者。感谢上游社区和每一位写代码、提问题、试用与分享的朋友；完整上游致谢见 [上游 README](https://github.com/yuxino/kiri#readme)。
