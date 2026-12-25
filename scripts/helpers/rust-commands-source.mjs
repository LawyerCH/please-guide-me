import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

/**
 * Read the whole Tauri command source surface.
 *
 * commands.rs keeps shared DTOs and re-exports; the commands live in
 * src-tauri/src/commands/*.rs. Source-scanning tests inspect the combined
 * production surface so splitting a command out of commands.rs never breaks
 * their invariants, while test modules (`tests.rs` and `tests/`) are excluded.
 */
export function readCommandsSource(rustRoot) {
  const root = join(rustRoot, "commands.rs");
  const parts = existsSync(root) ? [readFileSync(root, "utf8")] : [];
  const modules = join(rustRoot, "commands");
  if (existsSync(modules)) {
    for (const name of readdirSync(modules)
      .filter((name) => name.endsWith(".rs") && name !== "tests.rs")
      .sort()) {
      parts.push(readFileSync(join(modules, name), "utf8"));
    }
  }
  return parts.join("\n");
}
