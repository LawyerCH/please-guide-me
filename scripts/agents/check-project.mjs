#!/usr/bin/env node
/**
 * 项目全量检查包装器：让 `node scripts/check.mjs` 能统一跑 `scripts/check.sh`。
 * 直接继承输出与退出码，不重复实现检查逻辑。
 *
 * 超时：默认 900000ms（15 分钟），可用 AGENTS_PROJECT_TIMEOUT_MS 覆盖；
 * 外层 `node scripts/check.mjs` 默认 1200000ms（20 分钟）。
 */
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const ROOT = path.resolve(import.meta.dirname, '..', '..')
const DEFAULT_TIMEOUT_MS = 900000
const timeoutMs = parsePositiveInt(process.env.AGENTS_PROJECT_TIMEOUT_MS, DEFAULT_TIMEOUT_MS)
const started = Date.now()
const result = spawnSync('bash', ['scripts/check.sh'], {
  cwd: ROOT,
  stdio: 'inherit',
  timeout: timeoutMs,
})
const elapsed = Date.now() - started

if (result.error?.code === 'ETIMEDOUT') {
  console.error(`✗ scripts/check.sh 超时（${timeoutMs}ms，已运行 ${elapsed}ms）；可设 AGENTS_PROJECT_TIMEOUT_MS 调大时限`)
  process.exit(1)
}
if (result.error) {
  console.error(`✗ 无法启动 scripts/check.sh：${result.error.message}`)
  process.exit(1)
}
if (result.signal) {
  console.error(`✗ scripts/check.sh 被信号 ${result.signal} 终止（${elapsed}ms）`)
  process.exit(1)
}
process.exit(result.status === null ? 1 : result.status)

function parsePositiveInt(value, fallback) {
  const parsed = Number(value)
  return Number.isFinite(parsed) && parsed > 0 ? Math.floor(parsed) : fallback
}
