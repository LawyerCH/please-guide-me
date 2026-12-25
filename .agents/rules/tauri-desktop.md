# Tauri 桌面架构与跨平台

## 何时读

新增/改动窗口、IPC 命令、事件、capability/权限、托盘/菜单/自启/单实例、平台差异或桌面打包脚本时。

## 分层与边界

- 前端：`src/` React + TypeScript + Vite，只通过 `@tauri-apps/api` 的 `invoke`/事件与 Rust 通信；不直接碰 Node、文件系统或原生窗口 API（Tauri API 白名单内除外）。
- 后端：`src-tauri/` 是唯一的 Cargo/Tauri 工程；`src-tauri/src/lib.rs` 负责装配（state、invoke_handler、托盘/菜单、单实例、启动行为），命令处理按产品核心与 `guide/` 功能域分层。
- 业务逻辑优先放 Rust 可测试模块；命令函数保持薄，做参数边界校验后调用内部函数；错误用 `Result<T, String>` 返回给前端展示，不静默吞掉。
- 新能力先查 Tauri v2 对应版本文档/现有插件用法，不凭记忆写 v1 API。

## 窗口与权限

- 窗口标签固定并由 capability 白名单授权：默认能力在 `src-tauri/capabilities/default.json`；guide 窗口独立在 `src-tauri/capabilities/guide.json`。
- 不得把 `guide-ball` / `guide-card` 加进默认或其它 capability；guide 权限只能覆盖自身窗口，不扩权到文件系统/shell/网络。
- guide 悬浮球与卡片的窗口创建、显示/隐藏、层级、位置记忆集中在 `src-tauri/src/guide/window.rs` 与 `src-tauri/src/guide/mod.rs`；不要散落到其它模块或前端。
- 产品级窗口生命周期（控制面板、素材库、覆盖层、编辑器、托盘控制面板入口、单实例唤醒）留在核心模块；功能域窗口由功能域自己管理。
- 新增窗口：同时考虑 label、capability、前端入口（懒加载）、隐藏/关闭/失焦行为、多显示器坐标、平台差异与测试。
- 相关机检/测试：`node scripts/qa/check-guide-boundaries.mjs`（`[机检 G2]`、`[机检 G5]`）、`scripts/capture-runtime-boundary.test.mjs`。

## 产品身份与上游兼容

- 用户可见产品名：`please-guide-me`；bundle identifier：`com.pleaseguideme.app`；macOS 开发 runner：`com.pleaseguideme.app.dev`；环境变量前缀：`PLEASE_GUIDE_ME_`；桌面文件/自启/日志/Keychain/更新源标识按 `docs/please-guide-me.md`。
- 兼容保留：Rust crate 与可执行名 `kiri`、自定义协议 `kiri://`、托管素材库目录 `Kiri Library`、`KiriIcon` / `kiri-*` 样式与事件。不要为了改名破坏这些兼容名。
- 改产品身份时同步检查：`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`package.json`、桌面/自启设置、更新器、macOS runner（`scripts/tauri-cli.mjs`）、安装/打包/发布脚本、日志与 Keychain service、文档与测试。相关检查见 `docs/please-guide-me.md`。

## 跨平台与构建

- 平台差异收敛在 `src-tauri/src/platform/`（`mod.rs` + `macos.rs` / `windows.rs` / `linux.rs` 等，按目标条件编译）；不要在业务模块散落大量 `#[cfg(target_os)]`。平台模块缺实现时提供明确的非目标平台回退/编译桩。
- Windows：WebView 常驻（resident WebViews）的派发不得阻塞 IPC；Linux：原生 Wayland 需原生环境验收；macOS：权限/签名按 `.agents/rules/project-boundaries.md`。
- 构建/运行：`pnpm tauri dev` / `pnpm tauri build`；`pnpm build` 先 `icons:verify` 再 `tsc && vite build`；`pnpm test:release-tools` 跑脚本/仓库测试。普通 `cargo build` 不产出完整前端资源，不把它当桌面验收。
- 不新增第二个 `Cargo.toml`/Tauri app 或并行 workspace；仓库不变量测试会检查。
- 相关机检/测试：`scripts/repository-hygiene.test.mjs`、`scripts/capture-runtime-boundary.test.mjs`、`./scripts/check.sh`。
