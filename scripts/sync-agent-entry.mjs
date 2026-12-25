#!/usr/bin/env node
/**
 * 客户端入口 / 技能 stub 同步与校验（agents-kit 通用版）
 *
 * 单一真源：`.agents/skills/<name>/SKILL.md`。
 * 各客户端只放 stub（frontmatter + 指针），由本脚本生成，不手改：
 *   - Claude Code：`.claude/skills/<name>/SKILL.md`
 *   - Trae：      `.trae/skills/<name>/SKILL.md`
 *   （客户端列表读 `.agents/kit.json` 的 clients）
 *
 * 同时校验：
 *   1. 技能白名单（kit.json 的 skills 存在时生效；缺省 = 所有技能目录放行）；
 *   2. 常驻入口文件指向正确（kit.json 的 entryPointers）；
 *   3. 技能里写的 `[机检 Xn]` 在登记的脚本里真实存在（machineCheckScripts）。
 *
 * 用法：
 *   node scripts/sync-agent-entry.mjs --write   # 生成 / 覆盖 stub
 *   node scripts/sync-agent-entry.mjs --check   # 只校验（默认）
 *
 * 退出码：0 = 一致；1 = 漂移。
 */
import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const AGENTS = path.join(ROOT, '.agents')
const SKILLS = path.join(AGENTS, 'skills')
const KIT_FILE = path.join(AGENTS, 'kit.json')

const DEFAULT_KIT = {
  clients: [
    { dir: '.claude/skills', label: 'Claude Code' },
    { dir: '.trae/skills', label: 'Trae' },
  ],
  entryPointers: [{ file: 'AGENTS.md' }],
  machineCheckScripts: [],
}

function loadKit() {
  if (!fs.existsSync(KIT_FILE)) return DEFAULT_KIT
  try {
    return { ...DEFAULT_KIT, ...JSON.parse(fs.readFileSync(KIT_FILE, 'utf8')) }
  } catch (e) {
    console.error(`✗ .agents/kit.json 解析失败：${e.message}`)
    process.exit(1)
  }
}

const kit = loadKit()
const ALLOWED = Array.isArray(kit.skills) && kit.skills.length ? new Set(kit.skills) : null

const write = process.argv.includes('--write')
const errors = []
const changes = []

const exists = (p) => fs.existsSync(p)
const read = (p) => fs.readFileSync(p, 'utf8')

/** 取 SKILL.md frontmatter 的 description（单行） */
function descriptionOf(text) {
  const m = text.match(/^description:\s*(.+)$/m)
  if (!m) return ''
  const raw = m[1].trim()
  if (raw.startsWith('"')) {
    try {
      return JSON.parse(raw)
    } catch {
      return raw.replace(/^"|"$/g, '')
    }
  }
  return raw.replace(/^['"]|['"]$/g, '')
}

function stubFor(name, desc, client) {
  const rel = `../../../.agents/skills/${name}/SKILL.md`
  return `---
name: ${name}
description: ${JSON.stringify(`${desc}（分发 stub；正文见 .agents/skills/${name}/SKILL.md）`)}
---

# ${name} — Stub（${client} 入口）

> ⚠️ **本文件是分发 stub，不是 skill 源**。所有修改请到 \`.agents/skills/${name}/SKILL.md\`。
>
> **唯一权威源**：[\`.agents/skills/${name}/SKILL.md\`](${rel})

项目级约束先读 \`AGENTS.md\`；本 stub 只负责让 ${client} 发现这个技能。
`
}

if (!exists(SKILLS)) {
  console.error(`✗ 缺少 .agents/skills/（skills 目录是本机制的必须项）`)
  process.exit(1)
}

/* ---------- 1. 技能白名单（可选） ---------- */
const skillDirs = fs
  .readdirSync(SKILLS, { withFileTypes: true })
  .filter((e) => e.isDirectory())
  .map((e) => e.name)
  .sort()

if (ALLOWED) {
  for (const name of skillDirs) {
    if (!ALLOWED.has(name)) {
      errors.push(
        `.agents/skills/${name}/ 不在白名单里（.agents/kit.json 的 skills）。` +
          `删掉目录，或把 ${name} 加进白名单`
      )
    }
  }
  for (const name of ALLOWED) {
    if (!skillDirs.includes(name)) errors.push(`白名单里的技能不存在：.agents/skills/${name}/SKILL.md`)
  }
}

/* ---------- 2. stub 生成 / 校验 ---------- */
const active = ALLOWED ? skillDirs.filter((n) => ALLOWED.has(n)) : skillDirs
for (const name of active) {
  const source = path.join(SKILLS, name, 'SKILL.md')
  if (!exists(source)) {
    errors.push(`缺少 ${path.relative(ROOT, source)}`)
    continue
  }
  const desc = descriptionOf(read(source))
  if (!desc) errors.push(`${path.relative(ROOT, source)} 的 frontmatter 缺 description（客户端无法发现技能）`)

  for (const client of kit.clients) {
    const target = path.join(ROOT, client.dir, name, 'SKILL.md')
    const expected = stubFor(name, desc, client.label)
    if (write) {
      fs.mkdirSync(path.dirname(target), { recursive: true })
      if (!exists(target) || read(target) !== expected) {
        fs.writeFileSync(target, expected, 'utf8')
        changes.push(`${client.dir}/${name}/SKILL.md`)
      }
      continue
    }
    if (!exists(target)) {
      errors.push(`缺少 ${client.dir}/${name}/SKILL.md（跑 node scripts/sync-agent-entry.mjs --write）`)
      continue
    }
    if (read(target) !== expected) {
      errors.push(`${client.dir}/${name}/SKILL.md 与源不一致（跑 node scripts/sync-agent-entry.mjs --write）`)
    }
  }
}

/* ---------- 2b. 多余的客户端 stub（旧规则/旧技能遗留） ---------- */
for (const client of kit.clients) {
  const dirPath = path.join(ROOT, client.dir)
  if (!exists(dirPath)) continue
  for (const entry of fs.readdirSync(dirPath, { withFileTypes: true })) {
    if (entry.isDirectory() && !active.includes(entry.name)) {
      errors.push(`多余的客户端技能 stub：${client.dir}/${entry.name}（源技能不存在或不在白名单；请清理）`)
    }
  }
}

/* ---------- 2c. rules 入口 stub 生成 / 校验 ---------- */
const RULES = path.join(AGENTS, 'rules')
if (exists(RULES)) {
  const ruleFiles = fs.readdirSync(RULES).filter((f) => f.endsWith('.md') && f !== 'README.md').sort()
  const allowedStubNames = new Set(ruleFiles)
  for (const client of kit.clients) {
    const clientRulesDir = client.dir.replace(/\/skills$/, '/rules')
    const dirPath = path.join(ROOT, clientRulesDir)
    if (!exists(dirPath)) continue
    // .trae/rules/agents.md 是手写入口，不是生成 stub。
    const allowed = new Set(allowedStubNames)
    if (clientRulesDir === '.trae/rules') allowed.add('agents.md')
    for (const name of fs.readdirSync(dirPath).filter((f) => f.endsWith('.md'))) {
      if (!allowed.has(name)) {
        errors.push(`多余的客户端规则 stub：${clientRulesDir}/${name}（源规则不存在；请清理）`)
      }
    }
  }
  for (const f of ruleFiles) {
    for (const client of kit.clients) {
      const clientRulesDir = client.dir.replace(/\/skills$/, '/rules')
      const target = path.join(ROOT, clientRulesDir, f)
      const expected = `# ${f.replace(/\.md$/, '')} 规则 — Stub（${client.label} 入口）

> ⚠️ **本文件是分发 stub，不是规则源**。所有修改请到 \`.agents/rules/${f}\`。

**先读**：根目录 \`AGENTS.md\`（铁律）。
`
      if (write) {
        fs.mkdirSync(path.dirname(target), { recursive: true })
        if (!exists(target) || read(target) !== expected) {
          fs.writeFileSync(target, expected, 'utf8')
          changes.push(`${clientRulesDir}/${f}`)
        }
        continue
      }
      if (!exists(target)) {
        errors.push(`缺少 ${clientRulesDir}/${f}（跑 node scripts/sync-agent-entry.mjs --write）`)
      } else if (read(target) !== expected) {
        errors.push(`${clientRulesDir}/${f} 与源不一致（跑 node scripts/sync-agent-entry.mjs --write）`)
      }
    }
  }
}

/* ---------- 3. 常驻入口指针 ---------- */
for (const entry of kit.entryPointers) {
  const p = path.join(ROOT, entry.file)
  if (!exists(p)) errors.push(`缺少入口文件 ${entry.file}${entry.note ? `（${entry.note}）` : ''}`)
  else if (entry.needle && !read(p).includes(entry.needle))
    errors.push(`${entry.file} 没指向 ${entry.needle}（客户端会读不到权威源）`)
}

/* ---------- 4. [机检] 标签必须真实存在 ---------- */
if (kit.machineCheckScripts.length) {
  const known = new Set()
  for (const script of kit.machineCheckScripts) {
    const p = path.join(ROOT, script)
    if (!exists(p)) {
      errors.push(`machineCheckScripts 登记的脚本不存在：${script}`)
      continue
    }
    for (const m of read(p).matchAll(/\b([A-Z]\d+)\b/g)) known.add(m[1])
  }
  for (const name of skillDirs) {
    const p = path.join(SKILLS, name, 'SKILL.md')
    if (!exists(p)) continue
    for (const m of read(p).matchAll(/\[机检\s+([^\]]+)\]/g)) {
      for (const token of m[1].split(/[\s,，、–—/]+/).filter(Boolean)) {
        if (!/^[A-Z]\d+$/.test(token)) continue
        if (!known.has(token)) {
          errors.push(`.agents/skills/${name}/SKILL.md 标了 [机检 ${token}]，但登记的脚本里没有这个检查项`)
        }
      }
    }
  }
}

/* ---------- 输出 ---------- */
if (write) {
  for (const c of changes) console.log(`  ✏️ ${c}`)
  console.log(changes.length ? `已更新 ${changes.length} 个 stub` : 'stub 已是最新')
  for (const e of errors) console.log(`  ✗ ${e}`)
  if (errors.length) console.log(`  ✗ 仍有 ${errors.length} 处入口问题需要处理`)
} else if (errors.length) {
  for (const e of errors) console.log(`  ✗ ${e}`)
  console.log(`  ✗ ${errors.length} 处入口漂移`)
} else {
  console.log(`  ✓ ${active.length} 个技能 + rules 入口 stub 在 ${kit.clients.length} 端就绪；入口指针一致`)
}

process.exit(errors.length ? 1 : 0)
