#!/usr/bin/env node
import { spawnSync } from 'node:child_process'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..')

function run(command) {
  return spawnSync(command, ['scripts/ci/check-repo-invariants.py'], {
    cwd: ROOT,
    stdio: 'inherit',
  })
}

let result = run('python3')
if (result.error?.code === 'ENOENT') result = run('python')
if (result.error) {
  console.error(`无法执行仓库红线检查脚本：${result.error.message}`)
  process.exit(1)
}
process.exit(result.status ?? 1)
