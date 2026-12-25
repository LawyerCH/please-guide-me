<div align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="please-guide-me">
  <h1>please-guide-me</h1>
  <p>截图、文字识别和录屏，素材保存在本机；不懂某个按钮怎么用，就点悬浮球让它一步步告诉你。</p>
  <p><a href="docs/please-guide-me.md"><strong>功能与开发说明</strong></a> · <a href="docs/usage.zh-CN.md">使用指南（沿用上游）</a> · <a href="https://github.com/yuxino/kiri">上游 Kiri</a></p>
</div>

![please-guide-me 引导球与操作指引卡片示意](docs/assets/readme-preview.png)

## 引导球能做什么

- 桌面右下角默认显示一个可拖动悬浮球；**控制面板默认不打开，macOS 上 Dock 图标也默认隐藏**。
- 右键悬浮球可打开控制面板并退出；顶部菜单栏图标也会弹出菜单，同样能打开控制面板。
- 点击悬浮球进入待命，切到目标软件再点一次开始选区；也可直接单击或拖拽框选目标按钮。
- 后端结合截图、OCR 词框和按钮边缘识别目标，再按平台适配器与本地知识库给出步骤、示例、提示，并可朗读。
- 弹出的指引卡片会记在悬浮球上方，也支持拖动；没认出按钮时可以重新选区，不会把别的软件的操作硬套过来。
- 当前内置首个适配为 WorkBuddy；其它应用未适配时会明确说明，而不是猜测。

## 保留的上游能力

- 截取窗口或区域，添加文字、箭头和马赛克，也能把截图置顶作参考；保存后可放大查看并继续编辑。
- 上下滚动拼成长截图；滚动后点「标注」编辑长图，再点「保存并复制」。
- 内置离线 OCR、文字历史、可选截图文字搜索和二维码识别。
- 录制 MP4（可选系统声音和麦克风）或无声 GIF；macOS 与 Windows 支持边录屏边标注；可裁切、重排并导出视频片段。
- 搜索、打标签、收藏和导出本地素材，误删可从回收站恢复；支持 18 种界面语言，默认跟随系统。

## 开始使用

1. 右键悬浮球，或点击顶部菜单栏的 please-guide-me 图标，选择「打开控制面板」。
2. 在控制面板选择截图、录屏、OCR 或引导功能；全局快捷键默认 `⇧⌘A`（macOS）/ `Shift+Ctrl+A`（Windows / Linux X11）。
3. 截图按 `Enter` 完成，`Esc` 取消；完成后会复制到剪贴板并保存在素材库。

[引导球与产品说明](docs/please-guide-me.md) · [使用与常见问题](docs/usage.zh-CN.md) · [视频剪辑](docs/video-editing.zh-CN.md) · [Linux](docs/linux.md)

## 参与贡献

欢迎提交 PR，也欢迎使用 AI 辅助贡献。请理解并验证提交的改动，详见[贡献指南](CONTRIBUTING.md)。fork 与上游同步方式见 [docs/please-guide-me.md](docs/please-guide-me.md)；AI 开发规则、技能与脚本门禁见 [AGENTS.md](AGENTS.md) 和 [.agents/README.md](.agents/README.md)。

## 感谢

please-guide-me 基于 [yuxino/kiri](https://github.com/yuxino/kiri)（MIT）和它的贡献者。感谢每一位写代码、提问题、试用和分享的朋友，也感谢上游社区的反馈与分享（完整致谢见 [上游 README](https://github.com/yuxino/kiri#readme)）。

[隐私说明](docs/privacy/zh-CN.md) · [MIT](LICENSE) · 上游版权 © 2026 yuxino
