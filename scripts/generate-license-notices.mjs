#!/usr/bin/env node
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const GENERATED_JSON = "src/features/licenses/licenses.generated.json";
export const GENERATED_MARKDOWN = "THIRD_PARTY_NOTICES.md";

/** Files whose contents define the generated data; any edit requires regenerating. */
export const SOURCE_FILES = [
  "LICENSE",
  "NOTICE",
  "LICENSES/KIRI-MIT.txt",
  "LICENSES/Apache-2.0.txt",
  "src-tauri/ocr/LICENSE",
  "src-tauri/ocr/NOTICE.txt",
  "package.json",
  "pnpm-lock.yaml",
  "src-tauri/Cargo.toml",
  "src-tauri/Cargo.lock",
];

const UPSTREAM_COMPONENTS = [
  {
    id: "upstream-kiri",
    name: "Kiri (upstream base)",
    version: "",
    license: "MIT",
    url: "https://github.com/yuxino/kiri",
    notice: "LICENSES/KIRI-MIT.txt",
    textKey: "kiri-mit",
  },
  {
    id: "ocr-runtime",
    name: "nbocr / PaddleOCR / MNN",
    version: "nbocr 0.2.3 · rust-paddle-ocr v2.3.1",
    license: "Apache-2.0",
    url: "https://github.com/zibo-chen/newbee-ocr-cli",
    notice: "src-tauri/ocr/NOTICE.txt",
    textKey: "apache-2.0",
  },
];

function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

function readText(root, relativePath) {
  return readFileSync(path.join(root, relativePath), "utf8").replace(/\r\n/g, "\n");
}

export function collectSourceHashes(root = ROOT) {
  const hashes = {};
  for (const relativePath of SOURCE_FILES) {
    const file = path.join(root, relativePath);
    if (!existsSync(file)) throw new Error(`missing license source file: ${relativePath}`);
    hashes[relativePath] = sha256(readText(root, relativePath));
  }
  return hashes;
}

function hostTarget() {
  const output = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
  const line = output.split(/\r?\n/).find((item) => item.startsWith("host: "));
  if (!line) throw new Error("could not determine Rust host target from rustc -vV");
  return line.slice("host: ".length).trim();
}

function cargoLicense(pkg) {
  if (typeof pkg.license === "string" && pkg.license.trim()) return pkg.license.trim();
  if (typeof pkg.license_file === "string" && pkg.license_file.trim()) {
    return `LicenseRef-file:${pkg.license_file.trim()}`;
  }
  throw new Error(`Cargo package ${pkg.name} ${pkg.version} has no license metadata`);
}

function normalizeRepository(repository) {
  if (typeof repository === "string") return repository;
  if (repository && typeof repository.url === "string") return repository.url;
  return "";
}

export function collectCargoPackages(root = ROOT) {
  const target = hostTarget();
  const output = execFileSync(
    "cargo",
    ["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", target],
    {
      cwd: path.join(root, "src-tauri"),
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  const metadata = JSON.parse(output);
  const workspace = new Set(metadata.workspace_members || []);
  const packages = (metadata.packages || [])
    .filter((pkg) => !workspace.has(pkg.id))
    .map((pkg) => ({
      name: pkg.name,
      version: pkg.version,
      license: cargoLicense(pkg),
      repository: normalizeRepository(pkg.repository),
    }))
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
  return { target, packages };
}

function npmLicense(pkg) {
  if (typeof pkg.license === "string" && pkg.license.trim()) return pkg.license.trim();
  if (pkg.license && typeof pkg.license.type === "string" && pkg.license.type.trim()) {
    return pkg.license.type.trim();
  }
  if (Array.isArray(pkg.licenses) && pkg.licenses.length) {
    return pkg.licenses
      .map((item) => (typeof item === "string" ? item : item?.type))
      .filter(Boolean)
      .join(" OR ");
  }
  return "";
}

export function collectNpmPackages(root = ROOT) {
  const output = execFileSync("pnpm", ["list", "--prod", "--depth", "Infinity", "--json"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
  });
  const listed = JSON.parse(output);
  const roots = Array.isArray(listed) ? listed : [listed];
  const seen = new Set();
  const packages = [];

  function visit(dependency, isRoot) {
    if (!dependency) return;
    const name = dependency.name || dependency.from;
    if (!name || !dependency.version) return;
    const key = dependency.path || `${name}@${dependency.version}`;
    if (seen.has(key)) return;
    seen.add(key);
    if (!isRoot) {
      if (!dependency.path) throw new Error(`pnpm list did not provide a path for ${key}`);
      const manifestPath = path.join(dependency.path, "package.json");
      if (!existsSync(manifestPath)) throw new Error(`missing package.json for ${key}`);
      const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
      const license = npmLicense(manifest);
      if (!license) throw new Error(`npm package ${key} has no license metadata`);
      packages.push({ name, version: dependency.version, license });
    }
    for (const field of ["dependencies", "optionalDependencies"]) {
      for (const child of Object.values(dependency[field] || {})) visit(child, false);
    }
  }

  for (const rootDependency of roots) visit(rootDependency, true);
  packages.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

  // Collapse duplicate (name, version, license) entries produced by multiple peer sets.
  const unique = [];
  const seenPackages = new Set();
  for (const pkg of packages) {
    const key = `${pkg.name}@${pkg.version}\u0000${pkg.license}`;
    if (seenPackages.has(key)) continue;
    seenPackages.add(key);
    unique.push(pkg);
  }
  return unique;
}

export function buildLicenseData(root = ROOT) {
  const cargo = collectCargoPackages(root);
  const npm = collectNpmPackages(root);
  return {
    formatVersion: 1,
    generatedBy: "scripts/generate-license-notices.mjs",
    project: {
      name: "please-guide-me",
      license: "LicenseRef-PleaseGuideMe-Proprietary",
      nameLabel: "please-guide-me Proprietary License (All Rights Reserved)",
      file: "LICENSE",
    },
    counts: { upstream: UPSTREAM_COMPONENTS.length, npm: npm.length, cargo: cargo.packages.length },
    rustTarget: cargo.target,
    upstream: UPSTREAM_COMPONENTS,
    sourceHashes: collectSourceHashes(root),
    texts: {
      "kiri-mit": readText(root, "LICENSES/KIRI-MIT.txt").trimEnd(),
      "apache-2.0": readText(root, "LICENSES/Apache-2.0.txt").trimEnd(),
    },
    packages: { npm, cargo: cargo.packages },
  };
}

function cell(value) {
  return String(value || "—")
    .replace(/\|/g, "\\|")
    .replace(/\r?\n/g, " ");
}

function fenceFor(text) {
  const runs = text.match(/`+/g) || [];
  const longest = runs.reduce((max, run) => Math.max(max, run.length), 2);
  return "`".repeat(longest + 1);
}

export function renderMarkdown(data) {
  const lines = [
    "# Third-Party Notices",
    "",
    "<!-- Generated by scripts/generate-license-notices.mjs. Do not edit by hand. -->",
    "",
    "This file covers third-party and upstream components that are not original",
    "please-guide-me work. Their licenses continue to apply to those components.",
    "",
    `The project's own code, branding, and documentation are currently proprietary`,
    `(${data.project.nameLabel}, SPDX \`${data.project.license}\`); see \`${data.project.file}\`.`,
    "",
    "## Upstream and bundled components",
    "",
    "| Component | Version | License | Notice |",
    "| --- | --- | --- | --- |",
  ];
  for (const component of data.upstream) {
    lines.push(
      `| ${cell(component.name)} | ${cell(component.version)} | ${cell(component.license)} | \`${component.notice}\` |`,
    );
  }
  lines.push("", "## Upstream and bundled license texts", "");
  for (const component of data.upstream) {
    lines.push(`### ${component.name} — ${component.license}`, "");
    if (component.url) lines.push(`Source: ${component.url}`, "");
    if (component.notice) lines.push(`Notice: \`${component.notice}\``, "");
    const text = data.texts[component.textKey] || "";
    const fence = fenceFor(text);
    lines.push(`${fence}text`, text, fence, "");
  }

  const npm = data.packages?.npm || [];
  lines.push(`## JavaScript dependencies (${npm.length})`, "");
  if (!npm.length) {
    lines.push("None listed.");
  } else {
    lines.push("| Package | Version | License |", "| --- | --- | --- |");
    for (const pkg of npm) lines.push(`| ${cell(pkg.name)} | ${cell(pkg.version)} | ${cell(pkg.license)} |`);
  }
  lines.push("");

  const cargo = data.packages?.cargo || [];
  lines.push(`## Rust dependencies (${cargo.length})`, "");
  if (!cargo.length) {
    lines.push("None listed.");
  } else {
    lines.push("| Crate | Version | License | Repository |", "| --- | --- | --- | --- |");
    for (const pkg of cargo) {
      lines.push(
        `| ${cell(pkg.name)} | ${cell(pkg.version)} | ${cell(pkg.license)} | ${cell(pkg.repository)} |`,
      );
    }
  }
  lines.push("", `Generated for Rust target \`${data.rustTarget}\`.`, "");
  return lines.join("\n");
}

export function verifyLicenseFiles(root = ROOT) {
  const errors = [];
  const jsonPath = path.join(root, GENERATED_JSON);
  const markdownPath = path.join(root, GENERATED_MARKDOWN);
  if (!existsSync(jsonPath)) return [`missing generated file: ${GENERATED_JSON}`];
  if (!existsSync(markdownPath)) return [`missing generated file: ${GENERATED_MARKDOWN}`];

  let data;
  try {
    data = JSON.parse(readFileSync(jsonPath, "utf8"));
  } catch (error) {
    return [`invalid JSON in ${GENERATED_JSON}: ${error.message}`];
  }
  if (data.formatVersion !== 1 || data.generatedBy !== "scripts/generate-license-notices.mjs") {
    errors.push(`${GENERATED_JSON} has an unexpected formatVersion or generatedBy`);
  }
  if (data.project?.license !== "LicenseRef-PleaseGuideMe-Proprietary" || data.project?.file !== "LICENSE") {
    errors.push(`${GENERATED_JSON} does not declare the expected project license`);
  }
  const expectedCounts = {
    upstream: (data.upstream || []).length,
    npm: (data.packages?.npm || []).length,
    cargo: (data.packages?.cargo || []).length,
  };
  if (JSON.stringify(data.counts) !== JSON.stringify(expectedCounts)) {
    errors.push("package counts in licenses.generated.json are inconsistent");
  }
  for (const component of data.upstream || []) {
    if (!component.name || !component.license || !component.textKey || !data.texts?.[component.textKey]) {
      errors.push(`upstream component metadata is incomplete: ${component.id || component.name || "(unknown)"}`);
    }
  }
  for (const group of ["npm", "cargo"]) {
    for (const pkg of data.packages?.[group] || []) {
      if (!pkg.name || !pkg.version || !pkg.license) {
        errors.push(`${group} package has incomplete license metadata: ${pkg.name || "(unknown)"}`);
      }
    }
  }
  if (!data.sourceHashes || typeof data.sourceHashes !== "object") {
    errors.push("sourceHashes is missing");
  } else {
    try {
      const actualHashes = collectSourceHashes(root);
      const recordedKeys = Object.keys(data.sourceHashes).sort();
      const actualKeys = Object.keys(actualHashes).sort();
      if (JSON.stringify(recordedKeys) !== JSON.stringify(actualKeys)) {
        errors.push("sourceHashes file list is out of date");
      }
      for (const key of actualKeys) {
        if (recordedKeys.includes(key) && data.sourceHashes[key] !== actualHashes[key]) {
          errors.push(`source changed since license generation: ${key}`);
        }
      }
    } catch (error) {
      errors.push(error.message);
    }
  }
  for (const [textKey, relativePath] of [
    ["kiri-mit", "LICENSES/KIRI-MIT.txt"],
    ["apache-2.0", "LICENSES/Apache-2.0.txt"],
  ]) {
    if (!existsSync(path.join(root, relativePath))) {
      errors.push(`missing license source file: ${relativePath}`);
    } else if (data.texts?.[textKey] !== readText(root, relativePath).trimEnd()) {
      errors.push(`embedded ${textKey} text differs from ${relativePath}`);
    }
  }
  if (
    data.project?.license === "LicenseRef-PleaseGuideMe-Proprietary" &&
    existsSync(path.join(root, "LICENSE")) &&
    /Permission is hereby granted|THE SOFTWARE IS PROVIDED "AS IS"/.test(readText(root, "LICENSE"))
  ) {
    errors.push("root LICENSE appears to grant an open-source license while notices say proprietary");
  }
  const expectedMarkdown = renderMarkdown(data);
  if (readFileSync(markdownPath, "utf8") !== expectedMarkdown) {
    errors.push(`${GENERATED_MARKDOWN} is out of date with ${GENERATED_JSON}`);
  }
  return errors;
}

function main(argv) {
  const args = argv.slice(2);
  if (args.length > 1 || (args.length === 1 && args[0] !== "--verify")) {
    console.error("Usage: node scripts/generate-license-notices.mjs [--verify]");
    return 2;
  }
  if (args[0] === "--verify") {
    const errors = verifyLicenseFiles(ROOT);
    if (errors.length) {
      console.error("License notices verification failed:");
      for (const error of errors) console.error(`  - ${error}`);
      console.error("Run `pnpm licenses:generate` and commit the updated files.");
      return 1;
    }
    console.log("License notices are up to date.");
    return 0;
  }
  const data = buildLicenseData(ROOT);
  writeFileSync(path.join(ROOT, GENERATED_JSON), `${JSON.stringify(data, null, 2)}\n`);
  writeFileSync(path.join(ROOT, GENERATED_MARKDOWN), renderMarkdown(data));
  console.log(
    `Wrote ${GENERATED_JSON} and ${GENERATED_MARKDOWN} ` +
      `(${data.counts.upstream} upstream, ${data.counts.npm} npm, ${data.counts.cargo} cargo, target ${data.rustTarget}).`,
  );
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv);
}
