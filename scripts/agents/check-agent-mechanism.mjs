#!/usr/bin/env node
/**
 * 规则机制自检（agents-kit 落地后的项目专属门禁）。
 *
 * 检查「AGENTS.md + .agents 唯一权威源 + 客户端 stub + 门禁登记」是否还成立：
 *   [A1] AGENTS.md 行数/字节预算与关键指针
 *   [A2] .agents/rules 与 .agents/skills 实体、技能 frontmatter
 *   [A3] .agents/handoff/TEMPLATE.md 七段结构与交接脚本
 *   [A4] .agents/kit.json 的门禁/机检脚本登记完整且存在
 *   [A5] AGENTS.md 文档地图引用真实存在、docs/README 指向产品说明
 *   [A6] 规则/技能里写的 [机检 Xn] 在登记脚本里真实存在
 */
import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..', '..')
const AGENTS = path.join(ROOT, 'AGENTS.md')
const DOT_AGENTS = path.join(ROOT, '.agents')
const KIT_FILE = path.join(DOT_AGENTS, 'kit.json')
const MAX_AGENTS_BYTES = 4096
const MAX_AGENTS_LINES = 80

const failures = []

function check(id, label, fn) {
  try {
    const details = fn()
    console.log(`✓ [${id}] ${label}${details ? `（${details}）` : ''}`)
  } catch (error) {
    failures.push(`[${id}] ${label}：${error.message}`)
    console.error(`✗ [${id}] ${label}：${error.message}`)
  }
}

function fail(message) {
  throw new Error(message)
}

function readText(rel) {
  const file = path.join(ROOT, rel)
  if (!fs.existsSync(file)) fail(`缺少 ${rel}`)
  return fs.readFileSync(file, 'utf8')
}

function listFiles(dir, predicate = () => true) {
  const abs = path.join(ROOT, dir)
  if (!fs.existsSync(abs)) return []
  const out = []
  for (const entry of fs.readdirSync(abs, { withFileTypes: true })) {
    const rel = path.join(dir, entry.name).split(path.sep).join('/')
    if (entry.isDirectory()) out.push(...listFiles(rel, predicate))
    else if (predicate(rel)) out.push(rel)
  }
  return out.sort()
}

const kit = (() => {
  try {
    return JSON.parse(readText('.agents/kit.json'))
  } catch (error) {
    failures.push(`[kit] .agents/kit.json 无法解析：${error.message}`)
    return {}
  }
})()

check('A1', 'AGENTS.md 预算与关键指针', () => {
  const text = readText('AGENTS.md')
  const bytes = Buffer.byteLength(text, 'utf8')
  const lines = text.split('\n').length
  if (bytes > MAX_AGENTS_BYTES) fail(`${bytes} B 超过 ${MAX_AGENTS_BYTES} B 预算`)
  if (lines > MAX_AGENTS_LINES) fail(`${lines} 行超过 ${MAX_AGENTS_LINES} 行预算`)
  for (const needle of ['.agents/', 'scripts/check.mjs', 'scripts/handoff.mjs']) {
    if (!text.includes(needle)) fail(`缺少关键指针 ${needle}`)
  }
  return `${lines} 行 / ${bytes} B`
})

check('A2', '.agents/rules 与 .agents/skills 实体', () => {
  const rulesDir = path.join(DOT_AGENTS, 'rules')
  if (!fs.existsSync(rulesDir)) fail('缺少 .agents/rules/')
  const rules = fs
    .readdirSync(rulesDir)
    .filter((name) => name.endsWith('.md') && name.toLowerCase() !== 'readme.md')
  if (!rules.length) fail('.agents/rules/ 没有主题规则')
  for (const name of rules) {
    const text = readText(`.agents/rules/${name}`)
    if (!/^#\s+\S/m.test(text)) fail(`.agents/rules/${name} 缺少一级标题`)
    if (text.trim().length < 80) fail(`.agents/rules/${name} 内容过短`)
  }
  const skillsDir = path.join(DOT_AGENTS, 'skills')
  if (!fs.existsSync(skillsDir)) fail('缺少 .agents/skills/')
  const skillDirs = fs
    .readdirSync(skillsDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
  if (!skillDirs.length) fail('.agents/skills/ 没有技能目录')
  const declared = Array.isArray(kit.skills) && kit.skills.length ? kit.skills : skillDirs
  for (const name of declared) {
    if (!skillDirs.includes(name)) fail(`白名单技能不存在：${name}`)
    const text = readText(`.agents/skills/${name}/SKILL.md`)
    const front = text.match(/^---\n([\s\S]*?)\n---/)
    if (!front) fail(`.agents/skills/${name}/SKILL.md 缺少 frontmatter`)
    if (!/^name:\s*\S+/m.test(front[1])) fail(`技能 ${name} 缺少 name`)
    if (!/^description:\s*\S+/m.test(front[1])) fail(`技能 ${name} 缺少 description`)
  }
  return `${rules.length} 条规则 / ${skillDirs.length} 个技能`
})

check('A3', '交接模板与脚本', () => {
  for (const rel of ['scripts/handoff.mjs', '.agents/handoff/TEMPLATE.md']) {
    if (!fs.existsSync(path.join(ROOT, rel))) fail(`缺少 ${rel}`)
  }
  const template = readText('.agents/handoff/TEMPLATE.md')
  for (const heading of ['## 目标', '## 现在在哪', '## 已验证', '## 下一步', '## 不要做', '## 落点', '## 背景']) {
    if (!template.includes(heading)) fail(`TEMPLATE.md 缺少段落 ${heading}`)
  }
  return '七段完整'
})

check('A4', 'kit.json 门禁登记与文件存在', () => {
  const gates = Array.isArray(kit.gateScripts) ? kit.gateScripts : []
  if (!gates.length) fail('kit.json 没有 gateScripts')
  const hasGate = (script, arg) =>
    gates.some(
      (gate) =>
        gate.script === script &&
        (!arg || (Array.isArray(gate.args) && gate.args.includes(arg))),
    )
  const required = [
    ['scripts/sync-agent-entry.mjs', '--check'],
    ['scripts/handoff.mjs', 'check'],
    ['scripts/agents/check-repo-invariants.mjs'],
    ['scripts/agents/check-agent-mechanism.mjs'],
    ['scripts/qa/check-guide-boundaries.mjs'],
    ['scripts/agents/check-project.mjs'],
  ]
  for (const [script, arg] of required) {
    if (!hasGate(script, arg)) fail(`gateScripts 缺少 ${script}${arg ? ` ${arg}` : ''}`)
  }
  for (const gate of gates) {
    if (!gate.script || !fs.existsSync(path.join(ROOT, gate.script))) {
      fail(`gateScripts 指向不存在的脚本：${gate.script}`)
    }
  }
  const projectGate = gates.find((gate) => gate.script === 'scripts/agents/check-project.mjs')
  if (!projectGate || projectGate.fullOnly !== true) {
    fail('gateScripts 里的 scripts/agents/check-project.mjs 必须标记 fullOnly: true（供 --fast 跳过）')
  }
  const machine = Array.isArray(kit.machineCheckScripts) ? kit.machineCheckScripts : []
  if (!machine.length) fail('machineCheckScripts 为空')
  for (const rel of machine) {
    if (!fs.existsSync(path.join(ROOT, rel))) fail(`machineCheckScripts 指向不存在的脚本：${rel}`)
  }
  if (!readText('scripts/agents/check-project.mjs').includes('scripts/check.sh')) {
    fail('check-project.mjs 没有调用 scripts/check.sh')
  }
  if (!readText('scripts/agents/check-repo-invariants.mjs').includes('scripts/ci/check-repo-invariants.py')) {
    fail('check-repo-invariants.mjs 没有调用 scripts/ci/check-repo-invariants.py')
  }
  return `${gates.length} 项门禁 / ${machine.length} 个机检脚本`
})

check('A5', 'AGENTS.md 文档地图引用存在', () => {
  const text = readText('AGENTS.md')
  const ruleFiles = fs
    .readdirSync(path.join(DOT_AGENTS, 'rules'))
    .filter((name) => name.endsWith('.md') && name.toLowerCase() !== 'readme.md')
  for (const name of ruleFiles) {
    if (!text.includes(`.agents/rules/${name}`)) fail(`AGENTS.md 文档地图未引用 .agents/rules/${name}`)
  }
  const paths = new Set(
    [...text.matchAll(/`([^`\s]+\/[^`\s]*)`/g)]
      .map((match) => match[1])
      .filter((candidate) => !candidate.includes('://')),
  )
  for (const rel of paths) {
    if (!fs.existsSync(path.join(ROOT, rel))) fail(`AGENTS.md 引用的路径不存在：${rel}`)
  }
  if (!fs.existsSync(path.join(DOT_AGENTS, 'README.md'))) fail('缺少 .agents/README.md')
  if (!readText('docs/README.md').includes('please-guide-me.md')) {
    fail('docs/README.md 未指向 please-guide-me.md')
  }
  return `${paths.size} 个路径有效`
})

check('A6', '规则/技能的 [机检 Xn] 已登记', () => {
  const machine = Array.isArray(kit.machineCheckScripts) ? kit.machineCheckScripts : []
  if (!machine.length) fail('machineCheckScripts 为空')
  const corpus = machine.map((rel) => readText(rel)).join('\n')
  const docs = [
    ...listFiles('.agents/rules', (rel) => rel.endsWith('.md')),
    ...listFiles('.agents/skills', (rel) => rel.endsWith('SKILL.md')),
  ]
  let count = 0
  for (const rel of docs) {
    const text = readText(rel)
    for (const match of text.matchAll(/\[机检\s+([A-Z]\d+)\]/g)) {
      count++
      const id = match[1]
      if (!new RegExp(`\\b${id}\\b`).test(corpus)) {
        fail(`${rel} 写了 [机检 ${id}]，但登记脚本里找不到该编号`)
      }
    }
  }
  if (!count) fail('规则/技能里没有任何 [机检 Xn] 标注')
  return `${count} 处机检标注`
})

if (failures.length) {
  console.error(`\n规则机制自检失败 ${failures.length} 项`)
  process.exit(1)
}
console.log('\n✓ 规则机制自检全部通过')
