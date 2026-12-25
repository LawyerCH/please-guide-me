import fs from 'node:fs'
import path from 'node:path'

export const REPOSITORY_ROOT = path.resolve(import.meta.dirname, '..', '..')

/**
 * Shared runner for repository gate scripts.
 *
 * Gate scripts keep their own numbered checks and exit handling; this module
 * owns only the repeated plumbing (file walking, JSON reads, check/failure
 * reporting) so the checks themselves stay easy to read.
 */
export function createGateRunner(root = REPOSITORY_ROOT) {
  const failures = []

  const fail = (message) => {
    throw new Error(message)
  }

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
    const file = path.join(root, rel)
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

  function walk(dir, predicate = () => true) {
    const abs = path.join(root, dir)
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

  return { root, failures, fail, check, readText, readJson, walk }
}

/** Extract Tauri command names from Rust source, including pub(crate)/async forms. */
export function findTauriCommands(text) {
  const pattern = /#\[tauri::command(?:\([^)]*\))?\]\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)/g
  return [...text.matchAll(pattern)].map((match) => match[1])
}
