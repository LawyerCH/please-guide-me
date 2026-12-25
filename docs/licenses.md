# 许可与合规管理

本文说明 please-guide-me 的许可分层、仓库标注、应用内「开源许可」页面以及未来调整许可时的做法。一般工程实践，不构成法律意见；正式商用、融资或重大许可变更前请由权利人确认文本。

## 1. 为什么不能只放一个 LICENSE

这个仓库有两类来源不同的材料：

1. **please-guide-me 自己的新增部分**：引导球、引导卡片、许可查看器、产品品牌、自写文档等。它们可以由项目所有者决定许可方式。
2. **从上游 Kiri 和第三方继承的部分**：上游 Kiri 的代码（MIT）、内置 OCR 运行时（Apache-2.0）、`package.json` / `Cargo.lock` 中的 JavaScript 与 Rust 依赖（各自许可）。

MIT、Apache-2.0 等许可要求保留原版权与许可声明；项目所有者**不能收回**这些材料已经获得的授权。所以根目录 `LICENSE` 只声明自己的默认政策，不能替代或覆盖上游/第三方的许可。

## 2. 仓库里的许可文件各自做什么

| 路径 | 作用 |
| --- | --- |
| `LICENSE` | **please-guide-me 自有部分**的默认条款：专有、保留所有权利（SPDX `LicenseRef-PleaseGuideMe-Proprietary`），并明确不限制上游/第三方许可 |
| `LICENSES/KIRI-MIT.txt` | 上游 Kiri 原始 MIT 许可与版权声明，逐字保留，不修改 |
| `LICENSES/Apache-2.0.txt` | 内置 OCR 运行时的 Apache License 2.0 全文；与 `src-tauri/ocr/LICENSE` 内容一致 |
| `src-tauri/ocr/NOTICE.txt` | OCR 运行时原始 NOTICE，保留上游署名与来源 |
| `NOTICE` | 产品级归属摘要：上游、内置 OCR、第三方依赖在哪看 |
| `THIRD_PARTY_NOTICES.md` | 由脚本生成的第三方依赖清单（npm 生产依赖 + 当前主机目标的 Cargo 依赖）与上游许可全文 |
| `LICENSES/README.md` | 许可目录导航 |
| `package.json` 的 `"license": "UNLICENSED"` | 告诉 npm 生态不要把这套私有包当作开源包；真正的许可说明以 `LICENSE` 为准 |

应用安装后会把上述文件复制到安装包资源目录的 `licenses/` 下（见 `src-tauri/tauri.conf.json` 的 `bundle.resources`），方便离线查看与随分发保留。

## 3. 应用内「开源许可」怎么工作

- 入口：控制面板 → 设置 → 关于 → **开源许可** 按钮。
- 打开的是应用内弹窗（不跳转外部网页），展示三块：
  1. **项目许可**：please-guide-me 当前专有、保留所有权利；
  2. **上游与内置组件**：Kiri（MIT）、OCR 运行时（Apache-2.0），可展开查看完整许可原文；
  3. **第三方依赖**：JavaScript 与 Rust 清单，每项显示名称、版本与 SPDX 许可表达式。
- 数据和界面是分开的：清单由 `scripts/generate-license-notices.mjs` 生成到 `src/features/licenses/licenses.generated.json`，界面在 `src/features/licenses/LicenseDialog.tsx`。UI 有 18 种语言；新增依赖不需要改界面代码。
- 这类页面通常**不把所有依赖的全文都塞进界面**，因为依赖列表变化快、界面会非常臃肿。常规做法是：应用内保留关键上游原文 + 可读的依赖许可清单；仓库生成物 `THIRD_PARTY_NOTICES.md` 作为完整清单随安装包一起分发。若未来需要逐个第三方包的完整版权声明，可在生成器里接入 `cargo-about` / `license-checker` 一类工具，把每包 LICENSE 文件原文汇总进生成物。

## 4. 依赖或许可文件变化后怎么做

修改 `package.json`、`pnpm-lock.yaml`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`LICENSE`、`NOTICE`、`LICENSES/*` 或 `src-tauri/ocr/LICENSE` / `NOTICE.txt` 后，运行：

```bash
pnpm licenses:generate
pnpm licenses:verify
```

- `pnpm licenses:generate` 需要本机有 `cargo`、`rustc` 和 `pnpm`；它读取 Cargo 元数据、pnpm 生产依赖清单以及上述源文件，写入 `THIRD_PARTY_NOTICES.md` 和 `src/features/licenses/licenses.generated.json`。
- 生成物只包含 SPDX 表达式、版本、仓库地址（Cargo）、源文件哈希与上游许可全文；**不含本机绝对路径**。
- Rust 依赖按当前主机的 `rustc` target 过滤；JSON 里的 `rustTarget` 会记录目标平台。跨平台发布前应在对应平台重跑生成并提交，避免只反映 macOS 的依赖树。
- `pnpm licenses:verify` 不调用 Cargo：核对源文件哈希未变、生成 JSON 自洽、`THIRD_PARTY_NOTICES.md` 可由 JSON 精确重建、根 `LICENSE` 没有误含 MIT 授权句。CI 的快速检查应当运行它。
- `scripts/licenses.test.mjs` 额外验证生成物与真实仓库一致，并拒绝缺少许可元数据的依赖。生成器遇到没有 `license` / `license_file` 的包会直接失败，而不是悄悄写 `UNKNOWN`。

## 5. 未来调整项目许可时怎么做

如果项目未来决定开源、改为源码可用（source-available）或双许可：

1. **只改自有部分**：新 `LICENSE` 声明自有代码、品牌与文档采用的新许可；在 `NOTICE`、README、`docs/please-guide-me.md` 和 `package.json` 的 `license` 字段同步说明。
2. **保留上游与第三方许可**：不要删除 `LICENSES/KIRI-MIT.txt`、`LICENSES/Apache-2.0.txt`、`src-tauri/ocr/NOTICE.txt`，也不要改写其中的版权行。
3. **区分时间点**：新许可默认只覆盖将来发布的版本；已经按旧条款发布的版本，其已授予的权利不能追溯撤销。可在 CHANGELOG 或发布说明中写清从哪个版本开始生效。
4. **重新生成**：运行 `pnpm licenses:generate`，确认 `licenses.generated.json` 里的 `project.license` 与 `project.nameLabel` 更新（目前生成器固定为 `LicenseRef-PleaseGuideMe-Proprietary`；改许可时要同步改 `scripts/generate-license-notices.mjs` 的项目许可常量与校验）。
5. **检查兼容性**：若新许可是 MIT/Apache/BSD 等宽松许可，通常与现有 MIT/Apache-2.0/第三方依赖兼容；若考虑 GPL/AGPL 等强著佐权许可，需要重新核对所有依赖许可、内置 OCR 与上游 Kiri 的兼容性，以及更新分发链路。
6. **更新门禁**：`scripts/ci/check-repo-invariants.py` 会检查根 `LICENSE` 的专有声明与 MIT 文件哈希；改许可时同步更新检查与测试，保持“代码、文档、生成物、安装包”一致。

不要通过把根 `LICENSE` 直接替换成上游 MIT 文本来“清空”许可问题：那会丢掉对自有新增部分的专有声明，也会让应用内许可弹窗与仓库不一致。

## 6. 分发与贡献注意事项

- 对外分发安装包时，确保 `licenses/` 资源随应用一起分发（`bundle.resources` 已配置），不要把 `LICENSES/KIRI-MIT.txt`、`LICENSES/Apache-2.0.txt`、`src-tauri/ocr/NOTICE.txt` 或 `NOTICE` 从发行包中移走。
- 新增第三方依赖或内置二进制前，先确认其许可与分发方式兼容，并重新生成许可清单。
- 贡献 PR 时不要手动编辑 `THIRD_PARTY_NOTICES.md` 或 `licenses.generated.json`；改依赖后运行生成命令提交结果。
- 若未来增加 AI 服务或远程接口，需同时更新隐私说明，并遵守本地优先约束：默认不静默上传、不自动重试、不向 WebView 暴露凭据。

## 7. 常见问题

**我们之前发布过 MIT 版本，现在还能改成专有吗？**  
可以从新版本起不再按 MIT 发布自有新增部分，但不能收回任何人依据旧 MIT 版本已经获得的权利。仓库中来自 Kiri 的 MIT 部分也继续受 MIT 约束。

**应用里的列表要不要把每个依赖的完整许可全文都放进去？**  
不要求；更常见的是上游原文 + 依赖 SPDX 清单一览。若法务要求逐包全文，可在生成器中扩展逐包 LICENSE 汇总，并保持界面按需折叠显示。

**用户能在离线时查看许可吗？**  
能。弹窗数据随前端打包，安装包资源目录也带 `licenses/`，不依赖联网。

**可以删除 `NOTICE` 或 `LICENSES/` 来简化安装包吗？**  
不可以。它们承载上游与第三方的署名与许可原文，是 MIT / Apache-2.0 等许可的合规要求。
