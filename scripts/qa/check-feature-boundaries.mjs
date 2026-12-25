#!/usr/bin/env node
/**
 * 功能模块契约与后端文件预算门禁。
 *
 *   [F1] .agents/kit.json 的 features 登记有效，目录存在且现有功能已登记
 *   [F2] 功能后端命令统一 <feature>_ 前缀并在 lib.rs 注册
 *   [F3] 功能窗口权限独立在自己的 capability，不进入默认或其它权限
 *   [F4] 功能前端不跨功能引用，只依赖允许的共享层且不直接访问网络
 *   [F5] Rust 后端单文件不超过 kit 配置的行数上限；legacy 基线文件只减不增
 *
 * 前端共享白名单与 legacy 行数基线都在 .agents/kit.json 的 featureBoundaries 中维护。
 */
import fs from 'node:fs'
import path from 'node:path'
import { createGateRunner, findTauriCommands } from '../helpers/gate-runner.mjs'

const { root: ROOT, failures, fail, check, readText, readJson, walk } = createGateRunner()
const REQUIRED_FEATURES = ['guide', 'licenses']

const kit = readJson('.agents/kit.json')
const featureList = Array.isArray(kit.features) ? kit.features : []

function featureRules() {
  const rules = kit.featureBoundaries
  if (!rules || typeof rules !== 'object' || Array.isArray(rules)) {
    fail('.agents/kit.json 缺少 featureBoundaries 配置')
  }
  if (!Number.isInteger(rules.maxBackendLines) || rules.maxBackendLines < 1) {
    fail('featureBoundaries.maxBackendLines 必须是正整数')
  }
  if (typeof rules.sharedFrontendImport !== 'string' || !rules.sharedFrontendImport) {
    fail('featureBoundaries.sharedFrontendImport 必须是非空正则字符串')
  }
  let sharedFrontendImport
  try {
    sharedFrontendImport = new RegExp(rules.sharedFrontendImport)
  } catch (error) {
    fail(`featureBoundaries.sharedFrontendImport 不是合法正则：${error.message}`)
  }
  const legacyBackendLineBaseline = rules.legacyBackendLineBaseline
  if (
    !legacyBackendLineBaseline ||
    typeof legacyBackendLineBaseline !== 'object' ||
    Array.isArray(legacyBackendLineBaseline)
  ) {
    fail('featureBoundaries.legacyBackendLineBaseline 必须是文件到行数基线的对象')
  }
  for (const [rel, budget] of Object.entries(legacyBackendLineBaseline)) {
    if (!rel.startsWith('src-tauri/src/') || !rel.endsWith('.rs')) {
      fail(`legacy 基线键必须是 src-tauri/src/ 下的 .rs 文件：${rel}`)
    }
    if (!Number.isInteger(budget) || budget < 1) {
      fail(`legacy 基线 ${rel} 必须是正整数行数`)
    }
  }
  return {
    maxBackendLines: rules.maxBackendLines,
    sharedFrontendImport,
    legacyBackendLineBaseline,
  }
}

check('F1', '功能模块登记与目录', () => {
  if (!featureList.length) fail('.agents/kit.json 没有 features')
  const seen = new Set()
  for (const feature of featureList) {
    const id = String(feature.id ?? '')
    if (!/^[a-z][a-z0-9-]*(?:[a-z0-9])$/.test(id)) fail(`功能 id 不合法：${id || '(空)'}`)
    if (seen.has(id)) fail(`功能 id 重复：${id}`)
    seen.add(id)
    for (const field of ['backend', 'data', 'frontend', 'capability']) {
      if (feature[field] === undefined) continue
      const rel = String(feature[field])
      if (!rel || !fs.existsSync(path.join(ROOT, rel))) fail(`功能 ${id} 的 ${field} 不存在：${rel}`)
    }
    if (feature.backend) {
      const prefix = String(feature.commandPrefix ?? '')
      const expected = `${id.replace(/-/g, '_')}_`
      if (!prefix) fail(`功能 ${id} 有后端但缺少 commandPrefix`)
      if (prefix !== expected) fail(`功能 ${id} 的 commandPrefix 应为 ${expected}，实际 ${prefix}`)
    }
    if (feature.windows !== undefined && !Array.isArray(feature.windows)) {
      fail(`功能 ${id} 的 windows 必须是数组`)
    }
    if (Array.isArray(feature.windows) && feature.windows.length && !feature.capability) {
      fail(`功能 ${id} 有窗口但缺少独立 capability 登记`)
    }
  }
  for (const id of REQUIRED_FEATURES) {
    if (!seen.has(id)) fail(`现有功能 ${id} 未登记到 features`)
  }
  const featuresDir = path.join(ROOT, 'src', 'features')
  if (fs.existsSync(featuresDir)) {
    const registeredFrontends = new Set(featureList.map((feature) => String(feature.frontend ?? '')))
    for (const entry of fs.readdirSync(featuresDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue
      const rel = `src/features/${entry.name}`
      if (!registeredFrontends.has(rel)) {
        fail(`前端功能目录 ${rel} 未登记到 features`)
      }
    }
  }
  const rules = featureRules()
  return `${featureList.length} 个功能：${[...seen].join('、')}；后端上限 ${rules.maxBackendLines} 行，legacy 基线 ${Object.keys(rules.legacyBackendLineBaseline).length} 个`
})

check('F2', '功能后端命令前缀与注册', () => {
  const lib = readText('src-tauri/src/lib.rs')
  let commandCount = 0
  for (const feature of featureList) {
    if (!feature.backend) continue
    const prefix = String(feature.commandPrefix)
    const files = walk(feature.backend, (rel) => rel.endsWith('.rs'))
    if (!files.length) fail(`功能 ${feature.id} 的后端目录没有 .rs 文件`)
    for (const rel of files) {
      const text = readText(rel)
      for (const name of findTauriCommands(text)) {
        commandCount += 1
        if (!name.startsWith(prefix)) {
          fail(`功能 ${feature.id} 的命令 ${name} 未使用 ${prefix} 前缀（${rel}）`)
        }
        if (!new RegExp(`::\\s*${name}\\b`).test(lib)) {
          fail(`功能 ${feature.id} 的命令 ${name} 未在 src-tauri/src/lib.rs 注册`)
        }
      }
    }
  }
  return `${commandCount} 条功能命令`
})

check('F3', '功能窗口权限隔离', () => {
  const referenced = new Map()
  let scoped = 0
  for (const feature of featureList) {
    if (!feature.capability) continue
    const capability = readJson(feature.capability)
    if (capability.identifier !== feature.id) {
      fail(`${feature.capability} 的 identifier 应为 ${feature.id}，实际 ${capability.identifier}`)
    }
    const windows = Array.isArray(capability.windows) ? capability.windows : []
    if (!windows.length) fail(`${feature.capability} 的 windows 为空`)
    for (const windowLabel of windows) {
      if (!String(windowLabel).startsWith(`${feature.id}-`)) {
        fail(`${feature.capability} 的窗口 ${windowLabel} 未使用 ${feature.id}- 前缀`)
      }
      if (referenced.has(windowLabel)) {
        fail(`窗口 ${windowLabel} 同时出现在 ${referenced.get(windowLabel)} 与 ${feature.capability}`)
      }
      referenced.set(windowLabel, feature.capability)
    }
    if (Array.isArray(feature.windows)) {
      const expected = [...feature.windows].sort().join(',')
      const actual = [...windows].sort().join(',')
      if (expected !== actual) fail(`功能 ${feature.id} 的 windows 与 ${feature.capability} 不一致`)
    }
    scoped += 1
  }
  const capabilitiesDir = path.join(ROOT, 'src-tauri', 'capabilities')
  if (fs.existsSync(capabilitiesDir)) {
    for (const name of fs.readdirSync(capabilitiesDir).filter((file) => file.endsWith('.json')).sort()) {
      const rel = `src-tauri/capabilities/${name}`
      if (featureList.some((feature) => feature.capability === rel)) continue
      const windows = Array.isArray(readJson(rel).windows) ? readJson(rel).windows : []
      for (const [windowLabel, owner] of referenced) {
        const conflicts = windows.some((pattern) =>
          pattern === windowLabel ||
          (String(pattern).endsWith('*') && windowLabel.startsWith(String(pattern).slice(0, -1))),
        )
        if (conflicts) fail(`窗口 ${windowLabel} 属于 ${owner}，却同时出现在 ${rel}`)
      }
    }
  }
  return `${scoped} 个独立 capability`
})

check('F4', '功能前端边界与网络边界', () => {
  const { sharedFrontendImport } = featureRules()
  const featureIds = featureList.map((feature) => feature.id)
  const files = []
  for (const feature of featureList) {
    if (!feature.frontend) continue
    const own = walk(feature.frontend, (rel) => /\.(?:ts|tsx|js|jsx)$/.test(rel))
    if (!own.length) fail(`功能 ${feature.id} 的前端目录没有脚本文件`)
    for (const rel of own) {
      const text = readText(rel)
      const specifierPattern =
        /(?:from\s+|import\s*\(\s*|import\s+)["']([^"']+)["']/g
      for (const match of text.matchAll(specifierPattern)) {
        const specifier = match[1]
        if (!specifier.startsWith('.')) {
          const allowed =
            specifier === 'react' ||
            specifier.startsWith('react/') ||
            specifier.startsWith('@tauri-apps/')
          if (!allowed) fail(`功能 ${feature.id} 的 ${rel} 引用了未允许的外部模块：${specifier}`)
          continue
        }
        const resolved = path.posix.normalize(path.posix.join(path.posix.dirname(rel), specifier))
        const insideOwn = resolved === feature.frontend || resolved.startsWith(`${feature.frontend}/`)
        if (insideOwn) continue
        const otherFeature = featureIds.find(
          (id) => id !== feature.id && (resolved === `src/features/${id}` || resolved.startsWith(`src/features/${id}/`)),
        )
        if (otherFeature) {
          fail(`功能 ${feature.id} 的 ${rel} 跨功能引用了 ${otherFeature}：${specifier}`)
        }
        if (!sharedFrontendImport.test(resolved)) {
          fail(`功能 ${feature.id} 的 ${rel} 引用了未允许的共享路径：${specifier} -> ${resolved}`)
        }
      }
      if (/\b(?:fetch|XMLHttpRequest|WebSocket|EventSource)\s*\(|navigator\.sendBeacon/.test(text)) {
        fail(`功能 ${feature.id} 的 ${rel} 直接访问网络；网络请求必须走 Rust 且由用户明确触发`)
      }
    }
    files.push(...own)
  }
  return `${files.length} 个前端文件`
})

check('F5', 'Rust 后端文件预算', () => {
  const { maxBackendLines, legacyBackendLineBaseline } = featureRules()
  const files = walk('src-tauri/src', (rel) => rel.endsWith('.rs'))
  if (!files.length) fail('src-tauri/src 没有 .rs 文件')
  let largest = { rel: '', lines: 0 }
  let legacy = 0
  for (const rel of files) {
    const text = readText(rel)
    const lines = (text.endsWith('\n') ? text.slice(0, -1) : text).split('\n').length
    if (lines > largest.lines) largest = { rel, lines }
    if (lines > maxBackendLines) {
      const budget = legacyBackendLineBaseline[rel]
      if (budget === undefined) {
        fail(`${rel} 有 ${lines} 行，超过 ${maxBackendLines} 行硬上限；按职责拆分，不要堆成单个大文件`)
      }
      if (lines > budget) {
        fail(`${rel} 有 ${lines} 行，超过 legacy 只减不增预算 ${budget} 行；继续加逻辑前先拆分`)
      }
      legacy += 1
    }
  }
  return `${files.length} 个文件，最大 ${largest.lines} 行（${largest.rel}），legacy 基线 ${legacy} 个`
})

if (failures.length) {
  console.error(`功能模块边界门禁失败：${failures.length} 项`)
  process.exit(1)
}
console.log('功能模块边界门禁全部通过')
