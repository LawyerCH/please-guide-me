#!/usr/bin/env node
/**
 * 会话交接（handoff）工具 —— 让下一个 AI / 下一个人不用猜（agents-kit 通用版）
 *
 * 用法：
 *   node scripts/handoff.mjs start                读当前交接包 + 体检
 *   node scripts/handoff.mjs new --title "标题"    新建交接包（旧的自动归档）
 *   node scripts/handoff.mjs check [文件]          校验交接包（CI / 收工前）
 *   node scripts/handoff.mjs done                 归档并关闭当前交接包
 *   node scripts/handoff.mjs log "一句话"          追加一条交接日志
 *
 * 文件结构：.agents/handoff/
 *   CURRENT.md   当前交接包（快照，七段骨架）
 *   TEMPLATE.md  模板（随 kit 自带；机器上有全局骨架 ~/.config/opencode/handoff/ 时优先用全局）
 *   LOG.md       交接日志（追加式）
 *   archive/     历史归档
 *
 * 兼容：设置了 HANDOFF_HOME 且其下有 handoff.sh 时，结构判定交给全局脚本；
 * 否则自包含运行（只跑本项目检查，跳过全局七段结构门禁）。
 */

import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { execSync, spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const DIR = path.join(ROOT, '.agents', 'handoff')
const CURRENT = path.join(DIR, 'CURRENT.md')
const ARCHIVE_DIR = path.join(DIR, 'archive')
const LOG = path.join(DIR, 'LOG.md')
const LOCAL_TEMPLATE = path.join(DIR, 'TEMPLATE.md')

const HANDOFF_HOME = process.env.HANDOFF_HOME || path.join(os.homedir(), '.config', 'opencode', 'handoff')
const HANDOFF_SH = path.join(HANDOFF_HOME, 'handoff.sh')
const GLOBAL_TEMPLATE = path.join(HANDOFF_HOME, 'TEMPLATE.md')

const VALID_STATES = ['进行中', '已阻塞', '待验收']
const STALE_WARN_DAYS = 7
const STALE_ERROR_DAYS = 30
const PATH_PREFIXES = ['.agents/', 'scripts/', 'docs/', 'src/', 'src-tauri/', '.github/', 'pages/', 'components/', 'test/']

// ---------- 工具函数 ----------

const exists = (p) => fs.existsSync(p)

function today() {
  const d = new Date()
  const pad = (n) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}

function daysBetween(a, b) {
  const ms = new Date(b + 'T00:00:00') - new Date(a + 'T00:00:00')
  return Math.round(ms / 86400000)
}

function currentBranch() {
  try {
    return execSync('git branch --show-current', { cwd: ROOT, stdio: ['ignore', 'pipe', 'ignore'] }).toString().trim() || 'unknown'
  } catch {
    return 'unknown'
  }
}

function gitOutput(args) {
  try {
    return execSync(`git ${args}`, { cwd: ROOT, stdio: ['ignore', 'pipe', 'ignore'] }).toString().trim()
  } catch {
    return ''
  }
}

// 只按日期比较：owner 日期是 YYYY-MM-DD，同一天的提交不算滞后
function commitsAfter(date) {
  const raw = gitOutput("log -200 --format='%cd|%h|%s' --date=short")
  if (!raw) return []
  return raw
    .split('\n')
    .map((line) => {
      const [commitDate, hash, ...subject] = line.split('|')
      return { date: commitDate, hash, subject: subject.join('|') }
    })
    .filter((commit) => commit.date && commit.date > date)
}

const worktreeDirty = () => Boolean(gitOutput('status --porcelain'))

function slugify(s) {
  return (
    String(s)
      .toLowerCase()
      .replace(/[^\w\u4e00-\u9fa5-]+/g, '-')
      .replace(/-+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 60) || 'handoff'
  )
}

function readCurrent() {
  if (!exists(CURRENT)) return null
  return fs.readFileSync(CURRENT, 'utf8')
}

function parse(raw) {
  const result = { headers: {}, title: '', body: '', sections: {} }
  if (!raw) return result
  result.body = raw
  const lines = raw.split('\n')
  const titleLine = lines.find((line) => /^#\s+/.test(line))
  if (titleLine) result.title = titleLine.replace(/^#\s+/, '').replace(/^交接：/, '').trim()
  for (const line of lines) {
    const m = line.match(/^([A-Za-z_][\w-]*)\s*:\s*(.+)$/)
    if (m) result.headers[m[1]] = m[2].trim()
  }
  const re = /^##\s+(.+)$/gm
  const heads = []
  let m
  while ((m = re.exec(raw)) !== null) heads.push({ title: m[1].trim(), index: m.index, end: m.index + m[0].length })
  heads.forEach((h, i) => {
    const until = i + 1 < heads.length ? heads[i + 1].index : raw.length
    result.sections[h.title] = raw.slice(h.end, until).trim()
  })
  return result
}

// 全局骨架把日期放在 owner 行（`owner: <谁> · YYYY-MM-DD`）；兼容显式 updated:
function updatedDate(parsed) {
  const explicit = parsed.headers.updated
  if (explicit && /^\d{4}-\d{2}-\d{2}$/.test(explicit)) return explicit
  const m = String(parsed.headers.owner || '').match(/(\d{4}-\d{2}-\d{2})/)
  return m ? m[1] : ''
}

// ---------- 结构判定：有全局 handoff.sh 用全局，没有就跳过（自包含模式） ----------

function structureCheck(file) {
  if (!exists(HANDOFF_SH)) {
    return {
      ok: true,
      hints: ['自包含模式：未检测到全局 handoff.sh，跳过七段结构判定（只跑项目检查）'],
      lines: [],
    }
  }
  const r = spawnSync('bash', [HANDOFF_SH, 'check', file], { cwd: ROOT, encoding: 'utf8' })
  const lines = `${r.stdout || ''}${r.stderr || ''}`
    .split('\n')
    .map((line) => line.trimEnd())
    .filter((line) => line.trim())
  if (r.status === 0) {
    const hints = lines
      .filter((line) => line.trimStart().startsWith('·'))
      .map((line) => line.trimStart().replace(/^·\s*/, ''))
    return { ok: true, hints, lines }
  }
  return { ok: false, hints: [], lines }
}

// ---------- 项目特有检查 ----------

function projectChecks(parsed) {
  const errors = []
  const warnings = []
  const info = []

  const state = parsed.headers.state || ''
  if (state && !VALID_STATES.includes(state)) {
    errors.push(`state 非法：${state}（只能是 ${VALID_STATES.join(' / ')}）`)
  }

  const updated = updatedDate(parsed)
  if (!updated) {
    errors.push('读不到更新日期：头部要写 `owner: <谁> · YYYY-MM-DD`（骨架的写法）')
  } else {
    const age = daysBetween(updated, today())
    if (age < 0) warnings.push(`交接日期 ${updated} 在未来，检查是否写错`)
    else if (age > STALE_ERROR_DAYS) errors.push(`交接包已 ${age} 天未更新，视为失效（>${STALE_ERROR_DAYS} 天）`)
    else if (age > STALE_WARN_DAYS) warnings.push(`交接包已 ${age} 天未更新，确认是否还准确`)
    else info.push(`更新于 ${age === 0 ? '今天' : age + ' 天前'}`)

    // 只按天数判断会漏掉「代码已提交、交接没回写」：日期还新，内容已经过期
    const lateCommits = commitsAfter(updated)
    if (lateCommits.length) {
      const latest = lateCommits[0]
      errors.push(
        `交接日期 ${updated}，但当前分支其后已有 ${lateCommits.length} 个提交` +
          `（最新 ${latest.date} ${latest.hash} ${latest.subject}）；请回写交接包并把 owner 日期改为今天`
      )
    }
    if (worktreeDirty() && updated !== today()) {
      warnings.push(`工作区有未提交改动，但交接日期是 ${updated} 不是今天；请确认「现在在哪」已记录这些改动`)
    }
  }

  // 相对路径存在性：只提示
  const refs = [...parsed.body.matchAll(/`([^`]+)`/g)].map((m) => m[1].trim())
  const checked = new Set()
  for (const ref of refs) {
    const clean = ref.split(/\s+/)[0].replace(/[（(].*$/, '')
    if (!PATH_PREFIXES.some((p) => clean.startsWith(p))) continue
    if (/[*?<>{}]/.test(clean) || clean.includes(' ')) continue
    if (checked.has(clean)) continue
    checked.add(clean)
    if (!exists(path.join(ROOT, clean))) warnings.push(`引用的路径不存在：${clean}`)
  }

  const todoLeft = (parsed.body.match(/^- \[ \]/gm) || []).length
  if (todoLeft > 0) info.push(`未勾选待办 ${todoLeft} 条`)

  return { errors, warnings, info }
}

function printReport({ errors, warnings, info }, complete = false) {
  for (const i of info) console.log(`  · ${i}`)
  for (const w of warnings) console.log(`  ! ${w}`)
  for (const e of errors) console.log(`  ✗ ${e}`)
  if (complete && !errors.length && !warnings.length) console.log('  ✓ 交接包完整')
}

// ---------- 命令 ----------

function cmdStart() {
  const raw = readCurrent()
  if (!raw) {
    console.log('没有找到 .agents/handoff/CURRENT.md')
    console.log('新建：node scripts/handoff.mjs new --title "任务标题"')
    process.exit(1)
  }
  const parsed = parse(raw)
  console.log('\n=== 交接包 ===')
  if (parsed.title) console.log(`${'task'.padEnd(8)} ${parsed.title}`)
  for (const key of ['scope', 'state', 'receiver', 'owner']) {
    if (parsed.headers[key]) console.log(`${key.padEnd(8)} ${parsed.headers[key]}`)
  }
  console.log('\n=== 体检 ===')
  const struct = structureCheck(CURRENT)
  if (struct.ok) {
    console.log('  ✓ 结构检查通过')
    for (const hint of struct.hints) console.log(`  · ${hint}`)
  } else {
    console.log('  ✗ 结构：七段门禁未通过')
    for (const line of struct.lines) console.log(`    ${line}`)
  }
  const report = projectChecks(parsed)
  printReport(report, struct.ok)
  console.log('\n=== 下一步 ===')
  console.log(parsed.sections['下一步'] || '（空）')
  console.log('\n=== 不要做 ===')
  console.log(parsed.sections['不要做'] || '（空）')
  console.log('\n=== 最近交接日志 ===')
  if (exists(LOG)) {
    const lines = fs
      .readFileSync(LOG, 'utf8')
      .split('\n')
      .filter((l) => l.startsWith('- '))
      .slice(-5)
    console.log(lines.length ? lines.join('\n') : '（暂无）')
  } else {
    console.log('（暂无）')
  }
  console.log('')
  if (!struct.ok || report.errors.length) process.exit(1)
}

function templatePath() {
  if (exists(GLOBAL_TEMPLATE)) return GLOBAL_TEMPLATE
  if (exists(LOCAL_TEMPLATE)) return LOCAL_TEMPLATE
  return null
}

function cmdNew(args) {
  const titleIdx = args.indexOf('--title')
  const title = titleIdx >= 0 ? args[titleIdx + 1] : null
  if (!title) {
    console.error('用法：node scripts/handoff.mjs new --title "任务标题"')
    process.exit(1)
  }
  const tpl = templatePath()
  if (!tpl) {
    console.error(`✗ 找不到交接模板：${LOCAL_TEMPLATE}（kit 自带，勿删；或设置 HANDOFF_HOME 指向全局骨架）`)
    process.exit(1)
  }
  fs.mkdirSync(ARCHIVE_DIR, { recursive: true })
  if (exists(CURRENT)) {
    const parsed = parse(readCurrent())
    const name = `${updatedDate(parsed) || today()}-${slugify(parsed.title || 'handoff')}.md`
    fs.renameSync(CURRENT, path.join(ARCHIVE_DIR, name))
    console.log(`旧交接包已归档：.agents/handoff/archive/${name}`)
  }
  const scope = `project:${path.basename(ROOT)}`
  const body = fs
    .readFileSync(tpl, 'utf8')
    .replace(/<主题>/g, () => title)
    .replace(/<YYYY-MM-DD>/g, () => today())
    .replace(/<config \| project:项目名>/g, () => scope)
  fs.writeFileSync(CURRENT, body, 'utf8')
  console.log(`已创建：.agents/handoff/CURRENT.md（${scope}，分支 ${currentBranch()}）`)
  console.log('下一步：填七段（段名别改），再跑 node scripts/handoff.mjs check')
}

function cmdCheck(args) {
  const file = args[0] ? path.resolve(ROOT, args[0]) : CURRENT
  if (!exists(file)) {
    console.log('  · 暂无交接包（.agents/handoff/CURRENT.md 不存在）——需要时跑 node scripts/handoff.mjs new --title "标题"')
    process.exit(0)
  }
  const raw = fs.readFileSync(file, 'utf8')
  const struct = structureCheck(file)
  const report = projectChecks(parse(raw))
  const shown = file.startsWith(ROOT + path.sep) ? path.relative(ROOT, file) : file

  console.log(`交接包体检：${shown}`)
  if (struct.ok) {
    console.log('  ✓ 结构检查通过')
    for (const hint of struct.hints) console.log(`  · ${hint}`)
  } else {
    console.log('  ✗ 结构：七段门禁未通过')
    for (const line of struct.lines) console.log(`    ${line}`)
  }
  printReport(report, struct.ok)
  process.exit(!struct.ok || report.errors.length ? 1 : 0)
}

function cmdDone() {
  const raw = readCurrent()
  if (!raw) {
    console.error('没有可关闭的交接包')
    process.exit(1)
  }
  const parsed = parse(raw)
  fs.mkdirSync(ARCHIVE_DIR, { recursive: true })
  const name = `${updatedDate(parsed) || today()}-${slugify(parsed.title || 'handoff')}.md`
  const nextPath = path.join(ARCHIVE_DIR, name)
  fs.writeFileSync(nextPath, raw.replace(/^state:.*$/m, 'state: 已完成'), 'utf8')
  fs.rmSync(CURRENT)
  appendLog(`[done] ${parsed.title || '未命名'} → archive/${name}`)
  console.log(`已归档并关闭：.agents/handoff/archive/${name}`)
}

function appendLog(msg) {
  fs.mkdirSync(DIR, { recursive: true })
  if (!exists(LOG)) fs.writeFileSync(LOG, '# 交接日志\n\n> 追加式记录，不改历史。每行一次交接。\n\n', 'utf8')
  fs.appendFileSync(LOG, `- ${today()} | ${currentBranch()} | ${msg}\n`, 'utf8')
  console.log(`已记录：${msg}`)
}

function cmdLog(args) {
  const msg = args.join(' ').trim()
  if (!msg) {
    console.error('用法：node scripts/handoff.mjs log "一句话说明这次交接"')
    process.exit(1)
  }
  appendLog(msg)
}

// ---------- 入口 ----------

const [command, ...rest] = process.argv.slice(2)
const commands = { start: cmdStart, new: cmdNew, check: cmdCheck, done: cmdDone, log: cmdLog }

if (!command || !commands[command]) {
  console.log(`会话交接工具

用法：
  node scripts/handoff.mjs start               读交接包 + 体检
  node scripts/handoff.mjs new --title "标题"   新建（旧包自动归档）
  node scripts/handoff.mjs check [文件]         校验（默认 .agents/handoff/CURRENT.md）
  node scripts/handoff.mjs done                归档并关闭
  node scripts/handoff.mjs log "一句话"         追加交接日志

文件：.agents/handoff/CURRENT.md（快照） / TEMPLATE.md（模板） / LOG.md（增量） / archive/（历史）`)
  process.exit(command ? 1 : 0)
}

commands[command](rest)
