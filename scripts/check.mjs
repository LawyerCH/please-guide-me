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
 *   node scripts/check.mjs            # 跑全部门禁项
 */
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const ROOT = path.resolve(import.meta.dirname, '..')
const KIT_FILE = path.join(ROOT, '.agents', 'kit.json')

const DEFAULT_GATES = [
  { script: 'scripts/sync-agent-entry.mjs', args: ['--check'], label: 'stub 与入口指针' },
  { script: 'scripts/handoff.mjs', args: ['check'], label: '交接包体检' },
]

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

let failed = 0
for (const gate of gates) {
  const started = Date.now()
  const r = spawnSync(process.execPath, [gate.script, ...(gate.args || [])], {
    cwd: ROOT,
    stdio: 'inherit',
    timeout: 300000,
  })
  if (r.status !== 0) {
    console.error(`✗ ${gate.label} 未通过\n`)
    failed++
  } else {
    console.log(`✓ ${gate.label}（${Date.now() - started}ms）\n`)
  }
}

if (failed) {
  console.error(`门禁未通过：${failed}/${gates.length} 项`)
  process.exit(1)
}
console.log(`✓ 门禁全部通过（${gates.length} 项）`)
