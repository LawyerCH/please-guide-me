# LICENSES

本目录保存**项目自身许可之外**的完整许可文本与查找说明。

| 文件 | 适用对象 | 说明 |
| --- | --- | --- |
| `KIRI-MIT.txt` | 上游 [Kiri](https://github.com/yuxino/kiri) 衍生部分 | 原样保留的 MIT 许可与版权声明，不得删除或改写 |
| `Apache-2.0.txt` | 内置 OCR 运行时（nbocr / PaddleOCR / MNN） | Apache License 2.0 全文；随应用打包为 `licenses/LICENSES/Apache-2.0.txt` |
| `../LICENSE` | please-guide-me 自有代码、品牌与文档 | 当前默认：专有，保留所有权利（未选定开源许可） |
| `../NOTICE` | 产品级归属说明 | 上游与内置组件摘要 |
| `../THIRD_PARTY_NOTICES.md` | JavaScript / Rust 第三方依赖 | 由 `pnpm licenses:generate` 生成，包含完整依赖清单与许可全文 |

管理规则和未来变更开源许可时的步骤见 [`docs/licenses.md`](../docs/licenses.md)。

不要手工修改 `KIRI-MIT.txt`、`Apache-2.0.txt` 或 `THIRD_PARTY_NOTICES.md`；更新依赖后运行：

```bash
pnpm licenses:generate
pnpm licenses:verify
```
