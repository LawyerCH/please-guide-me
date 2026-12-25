---
name: backend-dev
description: 在 please-guide-me 的 src-tauri 中改 Rust 后端、Tauri 命令、状态、捕获或 OCR 流程、guide 知识匹配与朗读、更新器或补 Rust 测试时使用。
---

# Rust 后端开发（please-guide-me）

先读 `AGENTS.md` 与 `.agents/rules/backend.md`；涉及窗口/权限/IPC 装配配合 `tauri-dev`，涉及 guide 知识/适配器配合 `guide-dev`。

## 动手前

1. 有交接包先 `node scripts/handoff.mjs start`；确定改动归属：产品核心 `commands.rs`/`state.rs`/`core`/`capture`/`ocr`/`platform`/`updates`，或 guide 域 `src-tauri/src/guide/`。
2. 找现有同类命令、状态结构与测试，确认调用链（前端 `invoke` → 命令 → 内部函数 → 数据/平台）。
3. 明确契约：命令名、参数/返回结构、错误文案、持久化/数据文件字段；涉及前后端契约时同步检查 `src/features/guide/types.ts` 或对应前端调用。

## 改动时

- 边界只校验一次：Tauri 命令入口校验窗口 label、有限数值与范围并 clamp，内部函数信任类型；返回 `Result<T, String>` 用用户能理解的中文错误。
- 分层不越界：业务逻辑放可单测内部函数，命令保持薄；guide 专属逻辑留在 `guide/`，共享窗口/前台应用/屏幕工具放 `platform/`，不要复制粘贴。
- 锁不跨 `.await`/IPC 持有；改窗口隐藏/录音/截图状态顺序时先看现有锁与注释，必要时补测试；开始选区前确认引导卡片已隐藏。
- 不静默吞关键错误（不做空 `let _ =` 丢弃窗口隐藏/定位失败，至少 `log::warn!`）；日志不打印凭证、隐私文本或用户素材路径。
- 数据驱动：适配器/知识库字段从 `src-tauri/resources/guide/` 读取并校验具体错误；生产代码不写死应用显示名或 hint（测试夹具放 `#[cfg(test)]`）。
- 新依赖、平台 FFI、`unsafe` 或数据库/持久化结构变更先说明理由与影响；不擅自扩大范围。

## 收尾

- 跑 `./scripts/check.sh --quick rust`（`cargo check` + `cargo test`）；只跑相关测试可 `cargo test --manifest-path src-tauri/Cargo.toml <过滤词>`，但交付前必须全量 quick rust。
- 改 guide 数据/边界加跑 `node scripts/qa/check-guide-boundaries.mjs`；改命令前缀/注册检查 `[机检 G4]`，改数据驱动检查 `[机检 G1]`/`[机检 G3]`。
- 交付前 `node scripts/check.mjs` 与全量 `./scripts/check.sh`；回复实际命令与结果；平台/窗口行为未原生验证的部分如实标注。
