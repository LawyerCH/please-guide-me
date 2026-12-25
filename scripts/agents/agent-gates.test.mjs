import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const ROOT = path.resolve(import.meta.dirname, '..', '..')

function run(script, args = [], { cwd = ROOT, env = {} } = {}) {
  return spawnSync(process.execPath, [script, ...args], {
    cwd,
    encoding: 'utf8',
    env: { ...process.env, ...env },
    timeout: 20000,
  })
}

function copyFixture(t, entries) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'please-guide-me-agents-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  for (const rel of entries) {
    const from = path.join(ROOT, rel)
    if (!fs.existsSync(from)) throw new Error(`测试 fixture 缺少 ${rel}`)
    const to = path.join(dir, rel)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.cpSync(from, to, { recursive: true })
  }
  return dir
}

function write(dir, rel, content) {
  const file = path.join(dir, rel)
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, content)
  return file
}

const MECHANISM_ENTRIES = [
  'AGENTS.md',
  'CLAUDE.md',
  'README.md',
  'CONTRIBUTING.md',
  '.agents',
  '.claude',
  '.trae',
  'docs',
  'scripts',
]

test('check.mjs --fast 在真实仓库通过且跳过 fullOnly 项目全量检查', () => {
  const r = run('scripts/check.mjs', ['--fast'])
  assert.equal(r.status, 0, r.stdout + r.stderr)
  assert.match(r.stdout, /规则机制自检全部通过/)
  assert.match(r.stdout, /guide 领域边界门禁全部通过/)
  assert.match(r.stdout, /功能模块边界门禁全部通过/)
  assert.doesNotMatch(r.stdout, /项目全量检查/)
  assert.match(r.stdout, /门禁全部通过/)
})

test('check.mjs 支持 --help 且未知参数以退出码 2 拒绝', () => {
  const help = run('scripts/check.mjs', ['--help'])
  assert.equal(help.status, 0, help.stderr)
  assert.match(help.stdout, /--fast/)
  assert.match(help.stdout, /AGENTS_GATE_TIMEOUT_MS/)

  const bad = run('scripts/check.mjs', ['--bogus'])
  assert.equal(bad.status, 2)
  assert.match(bad.stderr, /未知参数/)
})

test('check.mjs 超时会打印门禁名与时限并失败', (t) => {
  const dir = copyFixture(t, ['scripts/check.mjs'])
  write(dir, '.agents/kit.json', JSON.stringify({
    gateScripts: [{ script: 'scripts/hang.mjs', label: '挂起门禁' }],
  }))
  write(dir, 'scripts/hang.mjs', 'setTimeout(() => {}, 10000)\n')
  const r = run('scripts/check.mjs', [], { cwd: dir, env: { AGENTS_GATE_TIMEOUT_MS: '150' } })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /挂起门禁 超时（150ms/)
  assert.match(r.stderr, /门禁未通过：1\/1 项/)
})

test('check-project.mjs 传递成功退出码，超时报告 scripts/check.sh 与时限', (t) => {
  const dir = copyFixture(t, ['scripts/agents/check-project.mjs'])
  const script = write(dir, 'scripts/check.sh', '#!/usr/bin/env bash\necho project-ok\n')
  fs.chmodSync(script, 0o755)

  let r = run('scripts/agents/check-project.mjs', [], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  assert.match(r.stdout, /project-ok/)

  fs.writeFileSync(script, '#!/usr/bin/env bash\nwhile :; do :; done\n')
  r = run('scripts/agents/check-project.mjs', [], {
    cwd: dir,
    env: { AGENTS_PROJECT_TIMEOUT_MS: '150' },
  })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /scripts\/check\.sh 超时（150ms/)
  assert.match(r.stderr, /AGENTS_PROJECT_TIMEOUT_MS/)
})

test('机制自检：基准通过；预算、文档路径与 fullOnly 标记异常会失败', (t) => {
  const dir = copyFixture(t, MECHANISM_ENTRIES)
  fs.mkdirSync(path.join(dir, 'src'), { recursive: true })
  fs.cpSync(path.join(ROOT, 'src-tauri', 'capabilities'), path.join(dir, 'src-tauri', 'capabilities'), {
    recursive: true,
  })
  fs.mkdirSync(path.join(dir, 'src-tauri', 'resources', 'guide'), { recursive: true })
  const checker = 'scripts/agents/check-agent-mechanism.mjs'
  const agentsPath = path.join(dir, 'AGENTS.md')
  const originalAgents = fs.readFileSync(agentsPath, 'utf8')

  let r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  assert.match(r.stdout, /规则机制自检全部通过/)

  const kitPath = path.join(dir, '.agents', 'kit.json')
  const originalKit = fs.readFileSync(kitPath, 'utf8')
  const budgetKit = JSON.parse(originalKit)
  const budgetBytes = budgetKit.agentsBudget.maxBytes
  fs.writeFileSync(agentsPath, `${originalAgents}\n${'x'.repeat(budgetBytes + 100)}\n`)
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, new RegExp(`\\[A1\\].*超过 ${budgetBytes} B 预算`))

  budgetKit.agentsBudget.maxBytes = 100
  fs.writeFileSync(kitPath, JSON.stringify(budgetKit, null, 2))
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[A1\].*超过 100 B 预算/)
  fs.writeFileSync(kitPath, originalKit)

  fs.writeFileSync(agentsPath, `${originalAgents}\n- 不存在：\`docs/not-exist.md\`\n`)
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[A5\].*docs\/not-exist\.md/)
  fs.writeFileSync(agentsPath, originalAgents)

  const kit = JSON.parse(fs.readFileSync(kitPath, 'utf8'))
  const projectGate = kit.gateScripts.find((gate) => gate.script === 'scripts/agents/check-project.mjs')
  delete projectGate.fullOnly
  fs.writeFileSync(kitPath, JSON.stringify(kit, null, 2))
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[A4\].*fullOnly/)
})

test('sync-agent-entry --check 能发现客户端 stub 漂移并能用 --write 修复', (t) => {
  const dir = copyFixture(t, MECHANISM_ENTRIES)
  const script = 'scripts/sync-agent-entry.mjs'

  let r = run(script, ['--check'], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)

  const stub = path.join(dir, '.claude', 'skills', 'tauri-dev', 'SKILL.md')
  fs.appendFileSync(stub, '\n drifted\n')
  r = run(script, ['--check'], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stdout + r.stderr, /tauri-dev/)

  r = run(script, ['--write'], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  r = run(script, ['--check'], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)

  const staleRule = path.join(dir, '.claude', 'rules', 'stale.md')
  const staleSkill = path.join(dir, '.claude', 'skills', 'stale-skill', 'SKILL.md')
  write(dir, '.claude/rules/stale.md', 'stale\n')
  write(dir, '.claude/skills/stale-skill/SKILL.md', 'stale\n')
  r = run(script, ['--check'], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stdout + r.stderr, /多余的客户端规则 stub.*stale\.md/)
  assert.match(r.stdout + r.stderr, /多余的客户端技能 stub.*stale-skill/)
  fs.rmSync(staleRule)
  fs.rmSync(path.dirname(staleSkill), { recursive: true, force: true })
  r = run(script, ['--check'], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
})

test('handoff 体检：无交接包放行，新建包在未填写时被拒', (t) => {
  const dir = copyFixture(t, ['.agents/handoff/TEMPLATE.md', 'scripts/handoff.mjs'])
  const script = 'scripts/handoff.mjs'

  let r = run(script, ['check'], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)

  r = run(script, ['new', '--title', '门禁测试'], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  assert.ok(fs.existsSync(path.join(dir, '.agents', 'handoff', 'CURRENT.md')))

  r = run(script, ['check'], { cwd: dir })
  assert.notEqual(r.status, 0, r.stdout + r.stderr)
  assert.ok((r.stdout + r.stderr).trim().length > 0)
})

test('guide 边界门禁：基准通过；缺失独立权限或写死平台名会失败', (t) => {
  const entries = [
    'src-tauri/resources/guide',
    'src-tauri/src/guide',
    'src-tauri/src/lib.rs',
    'src-tauri/capabilities',
    'src/features/guide',
    'src/main.tsx',
    'scripts/qa/check-guide-boundaries.mjs',
    'scripts/helpers/gate-runner.mjs',
  ]
  const dir = copyFixture(t, entries)
  const checker = 'scripts/qa/check-guide-boundaries.mjs'

  let r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  assert.match(r.stdout, /guide 领域边界门禁全部通过/)

  const cap = path.join(dir, 'src-tauri', 'capabilities', 'guide.json')
  const originalCap = fs.readFileSync(cap, 'utf8')
  fs.rmSync(cap)
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[G2\]/)
  fs.writeFileSync(cap, originalCap)

  fs.appendFileSync(path.join(dir, 'src', 'main.tsx'), '\n// WorkBuddy\n')
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[G3\].*硬编码应用名/)
})

test('功能模块边界门禁：基准通过；命令前缀、权限隔离、前端跨域与后端预算异常会失败', (t) => {
  const dir = copyFixture(t, ['scripts/qa/check-feature-boundaries.mjs', 'scripts/helpers/gate-runner.mjs'])
  const checker = 'scripts/qa/check-feature-boundaries.mjs'
  const kit = {
    features: [
      {
        id: 'guide',
        label: '引导',
        backend: 'src-tauri/src/guide',
        frontend: 'src/features/guide',
        capability: 'src-tauri/capabilities/guide.json',
        commandPrefix: 'guide_',
        windows: ['guide-ball'],
      },
      { id: 'licenses', label: '许可', frontend: 'src/features/licenses', windows: [] },
    ],
    featureBoundaries: {
      maxBackendLines: 2000,
      sharedFrontendImport: '^src/(?:i18n(?:$|\\/)|components\\/|settings\\/useDialogFocusTrap(?:$|\\.))',
      legacyBackendLineBaseline: { 'src-tauri/src/core/library.rs': 4932 },
    },
  }
  write(dir, '.agents/kit.json', JSON.stringify(kit, null, 2))
  write(dir, 'src-tauri/src/lib.rs', 'fn main() { generate_handler![guide::guide_ping]; }\n')
  write(dir, 'src-tauri/src/guide/mod.rs', '#[tauri::command]\npub fn guide_ping() {}\n')
  write(dir, 'src-tauri/capabilities/guide.json', JSON.stringify({ identifier: 'guide', windows: ['guide-ball'] }))
  write(dir, 'src-tauri/capabilities/default.json', JSON.stringify({ identifier: 'default', windows: ['library'] }))
  write(dir, 'src/features/guide/Ping.ts', 'import { invoke } from "@tauri-apps/api/core"\nimport "./Ping.css"\n')
  write(
    dir,
    'src/features/licenses/License.tsx',
    'import { t } from "../../i18n"\nimport { KiriIcon } from "../../components/KiriIcons"\nimport { useDialogFocusTrap } from "../../settings/useDialogFocusTrap"\n',
  )

  let r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 0, r.stdout + r.stderr)
  assert.match(r.stdout, /功能模块边界门禁全部通过/)

  write(dir, 'src-tauri/capabilities/default.json', JSON.stringify({ identifier: 'default', windows: ['library', 'guide-ball'] }))
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F3\].*guide-ball/)
  write(dir, 'src-tauri/capabilities/default.json', JSON.stringify({ identifier: 'default', windows: ['library'] }))

  write(dir, 'src-tauri/src/guide/mod.rs', '#[tauri::command]\npub fn other_ping() {}\n')
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F2\].*other_ping/)
  write(dir, 'src-tauri/src/guide/mod.rs', '#[tauri::command]\npub fn guide_ping() {}\n')

  const pingPath = path.join(dir, 'src/features/guide/Ping.ts')
  const originalPing = fs.readFileSync(pingPath, 'utf8')
  fs.appendFileSync(pingPath, 'import "../licenses/License"\n')
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F4\].*跨功能引用/)
  fs.writeFileSync(pingPath, `${originalPing}fetch("/api")\n`)
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F4\].*直接访问网络/)
  fs.writeFileSync(pingPath, originalPing)

  write(dir, 'src-tauri/src/oversized.rs', `${'// line\n'.repeat(2001)}`)
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F5\].*超过 2000 行硬上限/)
  fs.rmSync(path.join(dir, 'src-tauri/src/oversized.rs'))

  write(dir, 'src-tauri/src/core/library.rs', `${'// legacy\n'.repeat(4933)}`)
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F5\].*只减不增预算 4932 行/)
  write(dir, 'src-tauri/src/core/library.rs', '// legacy\n')

  write(dir, 'src/features/rogue/Rogue.ts', 'export {}\n')
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F1\].*src\/features\/rogue 未登记/)
  fs.rmSync(path.join(dir, 'src/features/rogue'), { recursive: true, force: true })

  const noCapabilityKit = JSON.parse(JSON.stringify(kit))
  delete noCapabilityKit.features[0].capability
  write(dir, '.agents/kit.json', JSON.stringify(noCapabilityKit, null, 2))
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F1\].*有窗口但缺少独立 capability/)
  write(dir, '.agents/kit.json', JSON.stringify(kit, null, 2))

  delete kit.featureBoundaries
  write(dir, '.agents/kit.json', JSON.stringify(kit, null, 2))
  write(dir, 'src-tauri/src/core/library.rs', '// legacy\n')
  r = run(checker, [], { cwd: dir })
  assert.equal(r.status, 1, r.stdout + r.stderr)
  assert.match(r.stderr, /\[F1\].*缺少 featureBoundaries 配置/)
})

test('CI 快速检查已接入 --fast 与门禁脚本单测', () => {
  const workflow = fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'build.yml'), 'utf8')
  assert.match(workflow, /- run: node scripts\/check\.mjs --fast/)
  assert.match(workflow, /- run: pnpm test:agent-gates/)

  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'))
  assert.equal(pkg.scripts.check, 'node scripts/check.mjs')
  assert.equal(pkg.scripts['check:fast'], 'node scripts/check.mjs --fast')
  assert.equal(pkg.scripts['test:agent-gates'], 'node --test scripts/agents/agent-gates.test.mjs')
})
