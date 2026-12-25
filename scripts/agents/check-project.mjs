#!/usr/bin/env node
/**
 * 项目全量检查包装器：让 `node scripts/check.mjs` 能统一跑 `scripts/check.sh`。
 * 直接继承输出与退出码，不重复实现检查逻辑。
 */
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const ROOT = path.resolve(import.meta.dirname, '..', '..')
const result = spawnSync('bash', ['scripts/check.sh'], {
  cwd: ROOT,
  stdio: 'inherit',
  timeout: 300000,
})
if (result.error) {
  console.error(`✗ 无法启动 scripts/check.sh：${result.error.message}`)
  process.exit(1)
}
process.exit(result.status === null ? 1 : result.status)
