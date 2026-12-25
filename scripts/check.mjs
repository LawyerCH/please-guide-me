#!/usr/bin/env node
/**
 * 改完就跑这一条（agents-kit 通用门禁）
 *
 * 门禁项读 `.agents/kit.json` 的 gateScripts，默认两项：
 *   1. sync-agent-entry.mjs --check   stub 与入口指针一致性
 *   2. handoff.mjs check              交接包体检（无交接包时放行）
 *
 * 项目专属的检查（lint / 单测 / 构建）自己加进 gateScripts，不写在文档里让人记。
 *
 * 用法：
 *   node scripts/check.mjs            # 跑全部门禁项（含 fullOnly 项目全量检查）
 *   node scripts/check.mjs --fast     # 跳过 fullOnly 门禁，供迭代与 CI 快速检查
 *   node scripts/check.mjs --help
 *
 * 超时：
 *   AGENTS_GATE_TIMEOUT_MS   单道门禁默认超时，默认 1200000ms（20 分钟）
 *   gate.timeoutMs           在 kit.json 单道门禁上覆盖默认值
 *   超时后终止子进程并打印门禁名、时限与已运行时间；可调大环境变量后重试。
 */
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const ROOT = path.resolve(import.meta.dirname, '..')
const KIT_FILE = path.join(ROOT, '.agents', 'kit.json')
const DEFAULT_TIMEOUT_MS = parsePositiveInt(process.env.AGENTS_GATE_TIMEOUT_MS, 1200000)

const DEFAULT_GATES = [
  { script: 'scripts/sync-agent-entry.mjs', args: ['--check'], label: 'stub 与入口指针' },
  { script: 'scripts/handoff.mjs', args: ['check'], label: '交接包体检' },
]

const args = process.argv.slice(2)
if (args.includes('--help') || args.includes('-h')) {
  console.log(`用法：node scripts/check.mjs [--fast] [--help]

  --fast     跳过 fullOnly 的项目全量门禁（适合迭代/CI）
  --help     显示本帮助

环境变量：
  AGENTS_GATE_TIMEOUT_MS  单道门禁超时毫秒，默认 1200000`)
  process.exit(0)
}
const unknownArgs = args.filter((arg) => arg !== '--fast')
if (unknownArgs.length) {
  console.error(`✗ 未知参数：${unknownArgs.join(' ')}（可用：--fast、--help）`)
  process.exit(2)
}
const fast = args.includes('--fast')

let gates = DEFAULT_GATES
if (fs.existsSync(KIT_FILE)) {
  try {
    const kit = JSON.parse(fs.readFileSync(KIT_FILE, 'utf8'))
    if (Array.isArray(kit.gateScripts) && kit.gateScripts.length) gates = kit.gateScripts
  } catch (e) {
    console.error(`✗ .agents/kit.json 解析失败：${e.message}`)
    process.exit(1)
  }
}

if (fast) {
  const skipped = gates.filter((gate) => gate.fullOnly === true).length
  gates = gates.filter((gate) => gate.fullOnly !== true)
  console.log(`--fast：跳过 ${skipped} 项全量门禁\n`)
}
if (!gates.length) {
  console.error('✗ 没有可执行的门禁项')
  process.exit(1)
}

let failed = 0
for (const gate of gates) {
  const started = Date.now()
  if (!gate.script || !fs.existsSync(path.join(ROOT, gate.script))) {
    console.error(`✗ ${gate.label || gate.script} 无法执行：脚本不存在 ${gate.script || '(未填写)'}\n`)
    failed++
    continue
  }
  const timeoutMs = parsePositiveInt(gate.timeoutMs, DEFAULT_TIMEOUT_MS)
  const r = spawnSync(process.execPath, [gate.script, ...(gate.args || [])], {
    cwd: ROOT,
    stdio: 'inherit',
    timeout: timeoutMs,
  })
  const elapsed = Date.now() - started
  if (r.error?.code === 'ETIMEDOUT') {
    console.error(`✗ ${gate.label} 超时（${timeoutMs}ms，已运行 ${elapsed}ms）；可设 AGENTS_GATE_TIMEOUT_MS 调大时限\n`)
    failed++
  } else if (r.error) {
    console.error(`✗ ${gate.label} 无法执行：${r.error.message}\n`)
    failed++
  } else if (r.signal) {
    console.error(`✗ ${gate.label} 未通过（被信号 ${r.signal} 终止，${elapsed}ms）\n`)
    failed++
  } else if (r.status !== 0) {
    console.error(`✗ ${gate.label} 未通过（退出码 ${r.status ?? '未知'}，${elapsed}ms）\n`)
    failed++
  } else {
    console.log(`✓ ${gate.label}（${elapsed}ms）\n`)
  }
}

if (failed) {
  console.error(`门禁未通过：${failed}/${gates.length} 项`)
  process.exit(1)
}
console.log(`✓ 门禁全部通过（${gates.length} 项）`)

function parsePositiveInt(value, fallback) {
  const parsed = Number(value)
  return Number.isFinite(parsed) && parsed > 0 ? Math.floor(parsed) : fallback
}
