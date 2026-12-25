# 项目红线：本地优先、隐私、截图与素材库

## 何时读

改网络请求、OCR、更新、遥测、账号、截图流程、素材库（AssetLibrary）、权限/签名、发布说明时必读；做代码评审时用于对照。

## 本地优先与网络边界

- 应用是 local-first 桌面工具：用户素材、截图、OCR 默认只在本机处理与保存。
- 前端只允许通过 `kiri://` 加载本地资源；禁止在 WebView 里直接 `fetch`/XHR/WebSocket/EventSource/sendBeacon 或加载外部脚本、样式、字体、图片。CSP 的 `connect-src` 只允许自身、Tauri IPC 与 `kiri`。
- 外部网络请求只能发生在 Rust 端，且必须由用户明确动作触发（例如用户主动检查更新、用户逐次确认后的远程 OCR、语音合成）；每个外部主机/端点要显式列入允许范围与测试。
- 禁止新增：静默上传、埋点/分析统计、账号/登录、定时更新检查、后台自动下载、远程 OCR 自动重试或自动回退到远程模型。
- 远程 OCR：必须逐图向用户披露图片来源/目标、模型、图像尺寸、字节数，由用户明确确认后才发送；凭证只在 Rust 侧读取/使用，永不传进 WebView、日志或前端存储。
- 相关机检：`scripts/ci/check-repo-invariants.py`（CSP、前端网络 API、白名单 fetch、敏感信息/个人路径）；修改边界行为要同步检查其测试 `scripts/ci/check-repo-invariants-test.py`。

## 截图完成行为

- 截图完成后剪贴板优先，并恢复触发截图前的应用焦点；不要每次截图后自动打开素材库窗口。
- 截图/选区窗口不得抓进自身 UI 或上一次的引导卡片；需要隐藏/禁用捕获的窗口必须显式处理并测试。
- 捕获测试只能注入数据/使用隔离测试夹具；不要用真实桌面/真实素材库做自动化验证。
- 相关机检/测试：`scripts/check.sh --quick ci`、`scripts/capture-runtime-boundary.test.mjs`、Rust 捕获相关测试。

## 素材库（AssetLibrary）与 QA

- `AssetLibrary` 必须兼容已有用户素材库；数据结构变更要提供迁移/兼容读取。
- 回收站必须可恢复；不要新增不可逆删除或绕过回收站的清理。
- 自动化 QA 不读写真实用户素材库；测试用临时目录/夹具。
- shipping app 禁止加入运行时合成截图模式（synthetic-capture mode）；合成数据只能存在于测试/开发夹具，不得由运行时开关启用。
- 相关机检/测试：`scripts/capture-runtime-boundary.test.mjs`、`scripts/repository-hygiene.test.mjs`。

## macOS 权限与签名

- 权限敏感改动（屏幕录制、辅助功能、输入监控、TCC 相关）必须用 `./scripts/install-app.sh` 与稳定 `PLEASE_GUIDE_ME_SIGNING_IDENTITY`（旧版环境变量仅兼容 fallback）验证。
- 禁止 ad-hoc 签名（`CODE_SIGN_IDENTITY=-`/`SIGNING_IDENTITY=-` 等）与 `tccutil reset`；不要在脚本/仓库里写入这两个绕过方式。
- Xvfb、浏览器模拟、Linux/Windows 测试不能替代原生 macOS 权限、Windows DPI、原生 Wayland 验收；回复里必须说明未做原生验证的部分。
- 相关机检/测试：`scripts/repository-hygiene.test.mjs`（macOS 签名/发布脚本约束）、`scripts/ci/check-repo-invariants.py`（禁止 `tccutil reset`）。

## 许可与合规标注

- 自有代码/品牌/文档保持 [`LICENSE`](../../LICENSE) 的 `LicenseRef-PleaseGuideMe-Proprietary`；不要把它改成 MIT/Apache 等开源许可，也不要删掉 `NOTICE`、`LICENSES/` 与第三方依赖归属。
- 上游 Kiri 的 MIT 文本（`LICENSES/KIRI-MIT.txt`）和 OCR 运行时 Apache-2.0 文本（`LICENSES/Apache-2.0.txt`）是法律原文，只读保留；不因项目改为闭源/专有而收回既有授权。
- 依赖变更后用 `pnpm licenses:generate` 更新 `THIRD_PARTY_NOTICES.md` 与 `src/features/licenses/licenses.generated.json`，并提交生成物；不要手改生成文件或把许可界面写死。
- 相关机检/测试：`pnpm licenses:verify`、`scripts/licenses.test.mjs`、`scripts/ci/check-repo-invariants.py` 的 `check_license_notices` 与其变异测试；规则与操作见 [`docs/licenses.md`](../../docs/licenses.md)。

## 发布说明与用户可见文案

- 公开 release notes 必须英文在前、简体中文在后，标题为 `## English` / `## 中文`。
- 上游通用界面的用户可见文案保持 18 种 locale 键完整，`en` 为基准；不得新增静态非 en locale import。
- 相关机检/测试：release notes 测试、`scripts/i18n.test.mjs`、`scripts/repository-hygiene.test.mjs`（translation dictionaries aligned）。
