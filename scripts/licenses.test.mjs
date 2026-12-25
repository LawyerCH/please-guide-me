import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  GENERATED_JSON,
  GENERATED_MARKDOWN,
  ROOT,
  SOURCE_FILES,
  verifyLicenseFiles,
} from "./generate-license-notices.mjs";

const JSON_PATH = path.join(ROOT, GENERATED_JSON);
const data = JSON.parse(readFileSync(JSON_PATH, "utf8"));

function runGenerator(args = []) {
  return spawnSync(process.execPath, ["scripts/generate-license-notices.mjs", ...args], {
    cwd: ROOT,
    encoding: "utf8",
    timeout: 120000,
  });
}

function withFixture(callback) {
  const tempRoot = mkdtempSync(path.join(tmpdir(), "please-guide-me-licenses-"));
  try {
    for (const relativePath of [...SOURCE_FILES, GENERATED_JSON, GENERATED_MARKDOWN]) {
      const target = path.join(tempRoot, relativePath);
      cpSync(path.join(ROOT, relativePath), target, { recursive: true });
    }
    callback(tempRoot);
  } finally {
    rmSync(tempRoot, { recursive: true, force: true });
  }
}

test("generated license notices match the repository and pass offline verification", () => {
  const result = runGenerator(["--verify"]);
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  assert.match(result.stdout, /License notices are up to date/);
});

test("license data keeps project, upstream, npm and cargo layers distinct", () => {
  assert.equal(data.formatVersion, 1);
  assert.equal(data.project.name, "please-guide-me");
  assert.equal(data.project.license, "LicenseRef-PleaseGuideMe-Proprietary");
  assert.equal(data.project.file, "LICENSE");
  assert.equal(data.counts.upstream, data.upstream.length);
  assert.equal(data.counts.npm, data.packages.npm.length);
  assert.equal(data.counts.cargo, data.packages.cargo.length);
  assert.ok(data.counts.upstream >= 2);
  assert.ok(data.counts.npm > 0, "production npm dependencies should be listed");
  assert.ok(data.counts.cargo > 0, "Cargo dependencies should be listed");
  const kiri = data.upstream.find((item) => item.id === "upstream-kiri");
  const ocr = data.upstream.find((item) => item.id === "ocr-runtime");
  assert.equal(kiri?.license, "MIT");
  assert.equal(ocr?.license, "Apache-2.0");
  assert.match(data.texts["kiri-mit"], /Permission is hereby granted, free of charge/);
  assert.match(data.texts["apache-2.0"], /Apache License/);
  for (const group of ["npm", "cargo"]) {
    for (const pkg of data.packages[group]) {
      assert.ok(pkg.name, `${group} package missing name`);
      assert.ok(pkg.version, `${group} package ${pkg.name} missing version`);
      assert.ok(pkg.license, `${group} package ${pkg.name} missing license`);
    }
  }
});

test("generated artifacts never contain local absolute paths or frozen timestamps", () => {
  const jsonText = readFileSync(JSON_PATH, "utf8");
  const markdown = readFileSync(path.join(ROOT, GENERATED_MARKDOWN), "utf8");
  for (const text of [jsonText, markdown]) {
    assert.ok(!text.includes(ROOT), "generated license files must not embed the local repository path");
    assert.ok(!text.includes(tmpdir()), "generated license files must not embed a temp path");
    assert.ok(!/\b20\d\d-\d\d-\d\dT\d\d:\d\d/.test(text), "generated output should stay deterministic");
  }
  assert.ok(!JSON.stringify(data).includes('"path":'), "dependency paths must not be stored");
  assert.ok(!markdown.includes("node_modules/.pnpm"), "generated markdown must stay machine-independent");
});

test("notices reject stale source hashes, stale markdown and accidental open-source root license", () => {
  withFixture((tempRoot) => {
    assert.deepEqual(verifyLicenseFiles(tempRoot), []);
    writeFileSync(path.join(tempRoot, "package.json"), `${readFileSync(path.join(tempRoot, "package.json"), "utf8")}\n`);
    assert.ok(verifyLicenseFiles(tempRoot).some((message) => message.includes("source changed since license generation: package.json")));
  });
  withFixture((tempRoot) => {
    writeFileSync(path.join(tempRoot, GENERATED_MARKDOWN), `${readFileSync(path.join(tempRoot, GENERATED_MARKDOWN), "utf8")}\nmanual edit\n`);
    assert.ok(verifyLicenseFiles(tempRoot).some((message) => message.includes(`${GENERATED_MARKDOWN} is out of date`)));
  });
  withFixture((tempRoot) => {
    writeFileSync(path.join(tempRoot, "LICENSE"), "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\n");
    assert.ok(verifyLicenseFiles(tempRoot).some((message) => message.includes("root LICENSE appears to grant an open-source license")));
  });
  withFixture((tempRoot) => {
    unlinkSync(path.join(tempRoot, "LICENSES/KIRI-MIT.txt"));
    const errors = verifyLicenseFiles(tempRoot);
    assert.ok(errors.some((message) => message.includes("LICENSES/KIRI-MIT.txt")));
  });
  withFixture((tempRoot) => {
    const corrupted = JSON.parse(readFileSync(path.join(tempRoot, GENERATED_JSON), "utf8"));
    corrupted.counts.npm += 1;
    writeFileSync(path.join(tempRoot, GENERATED_JSON), `${JSON.stringify(corrupted, null, 2)}\n`);
    assert.ok(verifyLicenseFiles(tempRoot).some((message) => message.includes("counts in licenses.generated.json are inconsistent")));
  });
});

test("package metadata, bundled resources and in-app license viewer stay wired", () => {
  const pkg = JSON.parse(readFileSync(path.join(ROOT, "package.json"), "utf8"));
  assert.equal(pkg.license, "UNLICENSED");
  assert.equal(pkg.scripts["licenses:generate"], "node scripts/generate-license-notices.mjs");
  assert.equal(pkg.scripts["licenses:verify"], "node scripts/generate-license-notices.mjs --verify");
  assert.match(pkg.scripts["test:release-tools"], /scripts\/licenses\.test\.mjs/);
  const tauri = JSON.parse(readFileSync(path.join(ROOT, "src-tauri/tauri.conf.json"), "utf8"));
  const resources = tauri.bundle.resources;
  for (const [source, target] of [
    ["../LICENSE", "licenses/LICENSE"],
    ["../NOTICE", "licenses/NOTICE"],
    ["../THIRD_PARTY_NOTICES.md", "licenses/THIRD_PARTY_NOTICES.md"],
    ["../LICENSES/KIRI-MIT.txt", "licenses/LICENSES/KIRI-MIT.txt"],
    ["../LICENSES/Apache-2.0.txt", "licenses/LICENSES/Apache-2.0.txt"],
  ]) {
    assert.equal(resources[source], target);
    assert.ok(readFileSync(path.join(ROOT, "src-tauri", source)), `bundle resource missing: ${source}`);
  }
  const settings = readFileSync(path.join(ROOT, "src/settings/SettingsView.tsx"), "utf8");
  assert.match(settings, /import \{ LicenseDialog \} from "\.\.\/features\/licenses\/LicenseDialog"/);
  assert.match(settings, /setLicenseOpen\(true\)/);
  assert.match(settings, /licenseOpen && <LicenseDialog onClose=\{\(\) => setLicenseOpen\(false\)\}/);
  const dialog = readFileSync(path.join(ROOT, "src/features/licenses/LicenseDialog.tsx"), "utf8");
  for (const marker of ["Open Source Licenses", "Project license", "Upstream and bundled components", "Third-party dependencies", "All rights reserved"]) {
    assert.ok(dialog.includes(marker), `license dialog missing copy: ${marker}`);
  }
  const zh = JSON.parse(readFileSync(path.join(ROOT, "src/i18n/zh-Hans.json"), "utf8"));
  assert.equal(zh["Open Source Licenses"], "开源许可");
  assert.equal(zh["All rights reserved"], "保留所有权利");
  const en = JSON.parse(readFileSync(path.join(ROOT, "src/i18n/en.json"), "utf8"));
  assert.equal(en["View license text"], "View license text");
  assert.ok(readFileSync(path.join(ROOT, "docs/licenses.md"), "utf8").includes("LicenseRef-PleaseGuideMe-Proprietary"));
  assert.ok(readFileSync(path.join(ROOT, "LICENSES/README.md"), "utf8").includes("KIRI-MIT.txt"));
});
