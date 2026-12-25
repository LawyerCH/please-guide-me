#!/usr/bin/env node
/**
 * guide 领域边界门禁。
 *
 *   [G1] platforms.json 与 knowledge/*.json 结构有效，知识库已在 knowledge.rs 注册
 *   [G2] guide 窗口权限独立在 capabilities/guide.json，不进入默认或其它权限
 *   [G3] 生产代码不写死平台应用名/知识库，guide 前端入口固定在 features/guide
 *   [G4] guide 模块的 Tauri 命令统一 guide_ 前缀并在 lib.rs 注册
 *   [G5] guide 前端文件自包含，只依赖 React / Tauri API / 自身目录
 */
import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..', '..')
const GUIDE_RES = 'src-tauri/resources/guide'
const GUIDE_SRC = 'src-tauri/src/guide'
const GUIDE_UI = 'src/features/guide'
const fail = (message) => {
  throw new Error(message)
}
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

function readText(rel) {
  const file = path.join(ROOT, rel)
  if (!fs.existsSync(file)) fail(`缺少 ${rel}`)
  return fs.readFileSync(file, 'utf8')
}

function readJson(rel) {
  try {
    return JSON.parse(readText(rel))
  } catch (error) {
    fail(`${rel} 解析失败：${error.message}`)
  }
}

function walk(dir, predicate) {
  const abs = path.join(ROOT, dir)
  if (!fs.existsSync(abs)) return []
  const out = []
  for (const entry of fs.readdirSync(abs, { withFileTypes: true })) {
    const rel = path.join(dir, entry.name).split(path.sep).join('/')
    if (entry.isDirectory()) {
      if (entry.name === 'node_modules' || entry.name === 'target') continue
      out.push(...walk(rel, predicate))
    } else if (predicate(rel)) {
      out.push(rel)
    }
  }
  return out.sort()
}

const registry = readJson(`${GUIDE_RES}/platforms.json`)
const platformList = Array.isArray(registry.platforms) ? registry.platforms : []

check('G1', '平台适配器与知识库数据', () => {
  if (!platformList.length) fail('platforms.json 没有 platforms')
  const seenIds = new Set()
  const seenKnowledge = new Set()
  const knowledgeRs = readText(`${GUIDE_SRC}/knowledge.rs`)
  for (const adapter of platformList) {
    const id = String(adapter.id ?? '').trim()
    const name = String(adapter.name ?? '').trim()
    const knowledge = String(adapter.knowledge ?? '').trim()
    if (!id) fail('适配器缺少 id')
    if (!name) fail(`适配器 ${id} 缺少 name`)
    if (seenIds.has(id)) fail(`适配器 id 重复：${id}`)
    seenIds.add(id)
    if (!/^[a-z0-9][a-z0-9._-]*\.json$/.test(knowledge)) {
      fail(`适配器 ${id} 的 knowledge 文件名不合法：${knowledge}`)
    }
    if (seenKnowledge.has(knowledge)) fail(`知识库文件被多个适配器复用：${knowledge}`)
    seenKnowledge.add(knowledge)
    if (typeof adapter.capture_hint !== 'string' || !adapter.capture_hint.trim()) {
      fail(`适配器 ${id} 缺少非空 capture_hint`)
    }
    const identifiers = [
      ...(adapter.bundle_ids ?? []),
      ...(adapter.exe_names ?? []),
      ...(adapter.app_names ?? []),
      ...(adapter.window_title_contains ?? []),
    ]
    if (!identifiers.length) fail(`适配器 ${id} 没有任何识别标识`)
    for (const field of ['bundle_ids', 'exe_names', 'app_names', 'window_title_contains']) {
      if (adapter[field] !== undefined && !Array.isArray(adapter[field])) {
        fail(`适配器 ${id} 的 ${field} 必须是数组`)
      }
    }

    const knowledgeRel = `${GUIDE_RES}/knowledge/${knowledge}`
    const base = readJson(knowledgeRel)
    if (base.app !== name) fail(`${knowledgeRel} 的 app="${base.app}" 与适配器 name="${name}" 不一致`)
    if (typeof base.version !== 'string' || !base.version.trim()) fail(`${knowledgeRel} 缺少 version`)
    if (!Array.isArray(base.entries) || !base.entries.length) fail(`${knowledgeRel} 没有 entries`)
    const entryIds = new Set()
    for (const entry of base.entries) {
      for (const field of ['id', 'title', 'category', 'summary', 'example', 'tip']) {
        if (typeof entry[field] !== 'string' || !entry[field].trim()) {
          fail(`${knowledgeRel} 的条目缺少 ${field}`)
        }
      }
      for (const field of ['steps', 'keywords']) {
        if (!Array.isArray(entry[field]) || !entry[field].length ||
            entry[field].some((item) => typeof item !== 'string' || !item.trim())) {
          fail(`${knowledgeRel} 条目 ${entry.id} 的 ${field} 必须是非空字符串数组`)
        }
      }
      if (entryIds.has(entry.id)) fail(`${knowledgeRel} 条目 id 重复：${entry.id}`)
      entryIds.add(entry.id)
    }
    const escaped = knowledge.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    if (!new RegExp(`["']${escaped}["']`).test(knowledgeRs)) {
      fail(`适配器 ${id} 的知识库 ${knowledge} 未在 knowledge.rs 注册（include_str!/分发）`)
    }
  }
  return `${platformList.length} 个适配器 / ${seenKnowledge.size} 个知识库`
})

check('G2', 'guide 窗口权限独立', () => {
  const guide = readJson('src-tauri/capabilities/guide.json')
  if (guide.identifier !== 'guide') fail('guide.json 的 identifier 必须是 guide')
  const windows = Array.isArray(guide.windows) ? [...guide.windows].sort() : []
  const expected = ['guide-ball', 'guide-card']
  if (JSON.stringify(windows) !== JSON.stringify(expected)) {
    fail(`guide.json 的 windows 必须恰好是 guide-ball、guide-card（当前 ${windows.join(', ') || '空'}）`)
  }
  const permissions = Array.isArray(guide.permissions) ? guide.permissions : []
  for (const required of [
    'core:default',
    'core:event:default',
    'core:window:allow-start-dragging',
    'core:window:allow-set-position',
    'core:window:allow-set-size',
    'core:window:allow-hide',
    'core:window:allow-close',
    'core:window:allow-set-ignore-cursor-events',
  ]) {
    if (!permissions.includes(required)) fail(`guide.json 缺少权限 ${required}`)
  }
  const defaultCap = readJson('src-tauri/capabilities/default.json')
  for (const label of defaultCap.windows ?? []) {
    if (/^guide-/.test(label)) fail(`默认权限不得包含 guide 窗口：${label}`)
  }
  const capDir = path.join(ROOT, 'src-tauri/capabilities')
  for (const file of fs.readdirSync(capDir).filter((name) => name.endsWith('.json'))) {
    if (file === 'guide.json') continue
    const cap = JSON.parse(fs.readFileSync(path.join(capDir, file), 'utf8'))
    for (const label of cap.windows ?? []) {
      if (label === 'guide-ball' || label === 'guide-card') {
        fail(`${file} 不得授权 guide 窗口 ${label}`)
      }
    }
  }
  return 'guide.json 独立且权限齐全'
})

check('G3', '生产代码不写死平台名称，guide 前端在 features/guide', () => {
  const forbidden = new Set()
  for (const adapter of platformList) {
    if (typeof adapter.name === 'string' && adapter.name.trim()) forbidden.add(adapter.name.trim())
    for (const name of adapter.app_names ?? []) {
      if (typeof name === 'string' && name.trim()) forbidden.add(name.trim())
    }
  }
  const hits = []
  const frontendFiles = walk('src', (rel) =>
    /\.(ts|tsx|js|jsx|css|html)$/.test(rel) && !/\.(test|spec)\./.test(rel) && !rel.includes('/__tests__/'),
  )
  for (const rel of frontendFiles) {
    const text = readText(rel)
    for (const name of forbidden) {
      if (text.includes(name)) hits.push(`${rel}: 含 "${name}"`)
    }
  }
  const rustFiles = walk(GUIDE_SRC, (rel) => rel.endsWith('.rs'))
  for (const rel of rustFiles) {
    const production = readText(rel).split('#[cfg(test)]')[0]
    for (const name of forbidden) {
      if (production.includes(name)) hits.push(`${rel}: 生产代码含 "${name}"`)
    }
  }
  if (hits.length) fail(`发现硬编码应用名（应放进 resources/guide 数据）：${hits.slice(0, 5).join('；')}`)

  for (const rel of ['GuideBall.tsx', 'GuideCard.tsx', 'types.ts', 'guide-ball.css', 'guide-card.css']) {
    if (!fs.existsSync(path.join(ROOT, GUIDE_UI, rel))) fail(`缺少 ${GUIDE_UI}/${rel}`)
  }
  for (const bad of ['src/windows/GuideBall.tsx', 'src/windows/GuideCard.tsx', 'src/windows/guide']) {
    if (fs.existsSync(path.join(ROOT, bad))) fail(`guide 前端不应放回 src/windows：${bad}`)
  }
  const main = readText('src/main.tsx')
  if (!main.includes('features/guide/GuideBall')) fail('src/main.tsx 未懒加载 features/guide/GuideBall')
  if (!main.includes('features/guide/GuideCard')) fail('src/main.tsx 未懒加载 features/guide/GuideCard')
  return `${forbidden.size} 个平台名未泄漏 / 入口正确`
})

check('G4', 'guide 命令统一 guide_ 前缀并注册', () => {
  const files = walk(GUIDE_SRC, (rel) => rel.endsWith('.rs'))
  const commands = []
  for (const rel of files) {
    const text = readText(rel)
    for (const match of text.matchAll(/#\[tauri::command\]\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)/g)) {
      commands.push({ rel, name: match[1] })
    }
  }
  if (!commands.length) fail('guide 模块没有注册任何 Tauri 命令')
  const lib = readText('src-tauri/src/lib.rs')
  for (const { rel, name } of commands) {
    if (!name.startsWith('guide_')) fail(`${rel} 的命令 ${name} 未使用 guide_ 前缀`)
    if (!new RegExp(`guide::${name}\\b`).test(lib)) fail(`命令 ${name} 未在 src-tauri/src/lib.rs 的 invoke_handler 注册`)
  }
  return `${commands.length} 个命令`
})

check('G5', 'guide 前端自包含且无直连网络', () => {
  const files = walk(GUIDE_UI, (rel) => /\.(ts|tsx)$/.test(rel))
  if (!files.length) fail(`${GUIDE_UI} 没有源码文件`)
  const network = /\bfetch\s*\(|XMLHttpRequest|WebSocket|EventSource|sendBeacon/
  for (const rel of files) {
    const text = readText(rel)
    if (network.test(text)) fail(`${rel} 出现直连网络 API`)
    for (const match of text.matchAll(/\bfrom\s+["']([^"']+)["']|^\s*import\s+["']([^"']+)["']/gm)) {
      const spec = match[1] || match[2]
      const allowed =
        spec === 'react' ||
        spec.startsWith('react/') ||
        spec.startsWith('@tauri-apps/') ||
        (spec.startsWith('./') && !spec.includes('..'))
      if (!allowed) fail(`${rel} 引入域外依赖：${spec}`)
    }
  }
  return `${files.length} 个文件自包含`
})

if (failures.length) {
  console.error(`\nguide 领域边界门禁失败 ${failures.length} 项`)
  process.exit(1)
}
console.log('\n✓ guide 领域边界门禁全部通过')
