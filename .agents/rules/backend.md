# Rust 后端开发规范

## 何时读

改 `src-tauri/src/` 下 Rust 模块、Tauri 命令、状态、捕获/OCR 流程、guide 知识匹配与语音、更新器或后端测试时。

## 目录分层与归属

- 产品核心：`src-tauri/src/lib.rs`（装配/托盘/单实例/启动）、`commands.rs`（共享 DTO 与命令模块转发）、`commands/`（按领域拆分的 `library`、`media`、`capture`、`capture_confirm`、`capture_io`、`editor`、`recording`、`recording_control`、`recording_engine`、`recording_finalize`、`app` 与 `tests/<领域>`）、`state.rs`、`core/`、`capture/`、`ocr/`、`platform/`、`microphone/`、`updates/`、`portal_shortcuts/`。
- 新命令按领域写入 `commands/<领域>.rs`，不堆回 `commands.rs`；跨模块 helper 用 `pub(crate)` 并由父模块转发。单文件硬上限 2000 行与 legacy 基线见 `.agents/rules/feature-modules.md`（`[机检 F5]`）。
- guide 功能域：`src-tauri/src/guide/`（`mod.rs` 状态与命令、`window.rs` 窗口与菜单/位置、`knowledge.rs` 数据加载与匹配、`speech.rs` 朗读）；只把 `guide/` 内部实现放这里，不把适配器逻辑散回 `commands.rs` 或 `lib.rs`。
- 依赖方向：入口/装配 → 功能域/核心服务 → 平台/基础设施；guide 可以调用 `commands` 暴露的捕获入口、`platform` 的窗口/前台应用工具与 `state::CaptureMode::Guide`，核心不要反向依赖 guide 的私有类型。
- 共享工具（窗口显示/激活策略、屏幕坐标、前台应用、持久化）放 `platform/` 或对应核心模块；不要复制粘贴平台逻辑。
- 数据与知识：`src-tauri/resources/guide/platforms.json`、`knowledge/*.json`；适配器标识、capture hint 与知识都从数据读取，Rust 只负责加载/匹配/校验。

## 代码规范

- 命名表达意图：函数用动词+对象；布尔用 `is/has/should`；避免 `data`/`handle`/`temp` 这类无信息命名。
- 边界只校验一次：Tauri 命令入口校验窗口 label、有限数值、长度/范围并 clamp；内部函数接收已校验类型，不重复防御。
- 错误分层：命令返回 `Result<T, String>` 并用中文用户可理解文案；内部纯函数用 `Result<_, String>` 或明确错误类型；不静默 catch、不对关键路径用 `let _ =` 丢错误（窗口隐藏/定位/状态更新失败至少 `log::warn!` 带 `[guide]`/模块前缀）。
- 锁与并发：`Mutex` 不跨 `.await` 或 IPC 调用持有；窗口状态、捕获锁、Esc 监听器、语音状态变更保持已有顺序，改流程先写测试；隐藏/关闭窗口后再开始截图前，确认隐藏已生效避免抓进自身 UI。
- 日志：结构化、带上下文（模块前缀、窗口/适配器 id），不打印凭证、用户素材路径或隐私文本；不要用 `println!` 代替日志。
- 对外/持久化数据（设置、知识库）解析失败要报出具体文件与原因；兼容读取旧结构，写操作幂等或给出明确失败。
- 不新增 `unsafe`（平台 FFI 既有代码除外），不引入未在仓库声明的重型依赖；如需要新 crate 先确认并检查许可证/平台支持。

## 测试与验证

- 纯逻辑、匹配、解析、高度/位置计算、平台匹配写模块内 `#[cfg(test)]` 单测；数据驱动逻辑用真实数据文件 + 边界样例（大小写、中文、未知宿主等）。
- 运行：

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
# 或快速循环：./scripts/check.sh --quick rust
```

- 改了用户可见错误、协议/数据格式、持久化结构时必须补测试；平台/窗口行为无法单测的部分在交接/回复中明确标为「未做原生验证」。
- 不谎报测试结果；贴实际命令与关键输出；失败不要用 `|| true` 掩盖。
- 相关门禁：`./scripts/check.sh --quick rust`、`node scripts/check.mjs`；guide 边界见 `.agents/rules/guide-domain.md` 与 `scripts/qa/check-guide-boundaries.mjs`（`[机检 G4]`）。
