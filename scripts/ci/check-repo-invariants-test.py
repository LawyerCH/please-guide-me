#!/usr/bin/env python3
"""Mutation tests proving every check in check-repo-invariants.py rejects violations."""
from __future__ import annotations

import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path

SCRIPT_PATH = Path(__file__).resolve().with_name("check-repo-invariants.py")
REPO_ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("check_repo_invariants", SCRIPT_PATH)
MOD = importlib.util.module_from_spec(SPEC)
assert SPEC and SPEC.loader
SPEC.loader.exec_module(MOD)


def build_valid_repo(root: Path) -> None:
    (root / "package.json").write_text(
        json.dumps({"name": "kiri", "version": "1.7.1", "license": "UNLICENSED"}),
        encoding="utf-8",
    )
    (root / "src-tauri").mkdir(parents=True)
    (root / "src-tauri/tauri.conf.json").write_text(
        json.dumps({
            "version": "1.7.1",
            "app": {"security": {"csp": "default-src 'self'; connect-src ipc: http://ipc.localhost kiri: http://kiri.localhost"}},
        }),
        encoding="utf-8",
    )
    (root / "src-tauri/Cargo.toml").write_text('[package]\nname = "kiri"\nversion = "1.7.1"\n', encoding="utf-8")
    (root / "src-tauri/Cargo.lock").write_text('[[package]]\nname = "kiri"\nversion = "1.7.1"\n', encoding="utf-8")

    (root / "src/i18n").mkdir(parents=True)
    (root / "src/i18n/index.ts").write_text('import en from "./en.json";\nexport const x = () => import("./fr.json");\n', encoding="utf-8")
    for lang in MOD.EXPECTED_LANGUAGES:
        (root / f"src/i18n/{lang}.json").write_text("{}", encoding="utf-8")

    (root / "src-tauri/src/core").mkdir(parents=True)
    langs_rs = ", ".join(f'"{l}"' for l in MOD.EXPECTED_LANGUAGES)
    (root / "src-tauri/src/core/locale.rs").write_text(
        f"pub const LANGUAGES: [&str; {len(MOD.EXPECTED_LANGUAGES)}] = [{langs_rs}];\n",
        encoding="utf-8",
    )
    (root / "scripts").mkdir(parents=True)
    (root / "scripts/compact-translations.mjs").write_text(f"const langs = [{langs_rs}];\n", encoding="utf-8")

    (root / "docs/readme").mkdir(parents=True)
    for rel in MOD.EXPECTED_README_FILES:
        (root / rel).write_text("# Kiri\n", encoding="utf-8")
    for stem in ("usage", "video-editing"):
        for suffix in MOD.EXPECTED_USER_DOC_LOCALES:
            (root / f"docs/{stem}{suffix}.md").write_text("# Guide\n", encoding="utf-8")

    (root / "LICENSES").mkdir(parents=True)
    for name in ("KIRI-MIT.txt", "Apache-2.0.txt"):
        shutil.copy2(REPO_ROOT / "LICENSES" / name, root / "LICENSES" / name)
    (root / "LICENSES/README.md").write_text("# License texts\n", encoding="utf-8")
    (root / "LICENSE").write_text(
        f"Please Guide Me is source-available under {MOD.PROJECT_LICENSE_ID}.\n"
        "Upstream Kiri and third-party components keep their own licenses.\n",
        encoding="utf-8",
    )
    (root / "NOTICE").write_text("Please Guide Me notices\nKiri (MIT) and OCR runtime (Apache-2.0).\n", encoding="utf-8")
    (root / "THIRD_PARTY_NOTICES.md").write_text(
        "# Third-Party Notices for Please Guide Me\n\n## Kiri\n\nMIT\n", encoding="utf-8"
    )
    (root / "docs/licenses.md").write_text(
        f"# Licenses\n\nProduct license: `{MOD.PROJECT_LICENSE_ID}`.\n", encoding="utf-8"
    )
    licenses_src = root / "src/features/licenses"
    licenses_src.mkdir(parents=True)
    (licenses_src / "LicenseDialog.tsx").write_text(
        'import data from "./licenses.generated.json";\nexport const x = data;\n', encoding="utf-8"
    )
    (licenses_src / "licenses.generated.json").write_text(
        json.dumps({
            "formatVersion": 1,
            "project": {"name": "please-guide-me", "license": MOD.PROJECT_LICENSE_ID},
            "upstream": [
                {"id": "upstream-kiri", "name": "Kiri", "license": "MIT"},
                {"id": "ocr-runtime", "name": "OCR runtime", "license": "Apache-2.0"},
            ],
        }),
        encoding="utf-8",
    )
    (root / "AGENTS.md").write_text("# AGENTS.md\nMinimal.\n", encoding="utf-8")


class RepoInvariantsMutationTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="kiri-inv-test-"))
        build_valid_repo(self.tmp)

    def tearDown(self) -> None:
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_valid_fixture_passes(self) -> None:
        self.assertEqual(MOD.check_repo(self.tmp, enforce_budget=True), [])

    def test_rejects_version_drift(self) -> None:
        conf = json.loads((self.tmp / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        conf["version"] = "1.7.2"
        (self.tmp / "src-tauri/tauri.conf.json").write_text(json.dumps(conf), encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("version mismatch" in e for e in errors), errors)

    def test_rejects_permissive_csp_connect_src(self) -> None:
        conf = json.loads((self.tmp / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        conf["app"]["security"]["csp"] = "default-src 'self'; connect-src https://evil.example"
        (self.tmp / "src-tauri/tauri.conf.json").write_text(json.dumps(conf), encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("connect-src allows external origins" in e for e in errors), errors)

    def test_rejects_static_non_english_locale_import(self) -> None:
        (self.tmp / "src/i18n/index.ts").write_text(
            'import en from "./en.json";\nimport fr from "./fr.json";\n', encoding="utf-8"
        )
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("statically import non-English" in e for e in errors), errors)

    def test_rejects_frontend_direct_network_call(self) -> None:
        (self.tmp / "src/leak.ts").write_text('export const x = () => fetch("https://example.com");\n', encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("network API call" in e for e in errors), errors)

    def test_rejects_third_party_media_binary_in_rust(self) -> None:
        (self.tmp / "src-tauri/src/bad.rs").write_text('fn run() { let _ = "ffmpeg"; }\n', encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("third-party media binary" in e for e in errors), errors)

    def test_rejects_tccutil_reset_and_personal_paths(self) -> None:
        (self.tmp / "scripts/bad.sh").write_text("tccutil reset ScreenCapture\n", encoding="utf-8")
        (self.tmp / "src/path.ts").write_text('export const p = "/Users/alice/secret";\n', encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("tccutil reset" in e for e in errors), errors)
        self.assertTrue(any("personal absolute path" in e for e in errors), errors)

    def test_rejects_broken_doc_links(self) -> None:
        (self.tmp / "README.md").write_text("[broken](docs/does-not-exist.md)\n", encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("broken relative link" in e for e in errors), errors)

    def test_rejects_oversized_agents_md_when_budget_enabled(self) -> None:
        (self.tmp / "AGENTS.md").write_text("x" * (MOD.MAX_AGENTS_MD_BYTES + 1), encoding="utf-8")
        self.assertEqual(MOD.check_repo(self.tmp, enforce_budget=False), [])
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("exceeding the" in e for e in errors), errors)

    def test_rejects_overlong_agents_md_and_respects_kit_budget(self) -> None:
        (self.tmp / "AGENTS.md").write_text("\n" * (MOD.MAX_AGENTS_MD_LINES + 1), encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("line budget" in e for e in errors), errors)
        (self.tmp / "AGENTS.md").write_text("ok\n", encoding="utf-8")
        (self.tmp / ".agents").mkdir(exist_ok=True)
        (self.tmp / ".agents" / "kit.json").write_text(
            json.dumps({"agentsBudget": {"maxBytes": 2, "maxLines": 80}}), encoding="utf-8"
        )
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("2-byte budget" in e for e in errors), errors)

    def test_rejects_missing_license_artifact(self) -> None:
        (self.tmp / "LICENSES/README.md").unlink()
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("missing required license/compliance artifact: LICENSES/README.md" in e for e in errors), errors)

    def test_rejects_permissive_root_license_or_package_license(self) -> None:
        (self.tmp / "LICENSE").write_text(
            "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\n",
            encoding="utf-8",
        )
        pkg = json.loads((self.tmp / "package.json").read_text(encoding="utf-8"))
        pkg["license"] = "MIT"
        (self.tmp / "package.json").write_text(json.dumps(pkg), encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("contradict the product's reserved-rights license" in e for e in errors), errors)
        self.assertTrue(any("license must stay UNLICENSED" in e for e in errors), errors)
        self.assertTrue(any("must declare the product license" in e for e in errors), errors)

    def test_rejects_edited_upstream_license_text(self) -> None:
        target = self.tmp / "LICENSES/KIRI-MIT.txt"
        target.write_text(target.read_text(encoding="utf-8") + "extra clause\n", encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("upstream license text changed without updating compliance records: LICENSES/KIRI-MIT.txt" in e for e in errors), errors)

    def test_rejects_merged_upstream_attribution_or_unwired_viewer(self) -> None:
        data = json.loads(
            (self.tmp / "src/features/licenses/licenses.generated.json").read_text(encoding="utf-8")
        )
        data["project"]["license"] = "MIT"
        data["upstream"] = [{"id": "upstream-kiri", "license": "MIT"}]
        (self.tmp / "src/features/licenses/licenses.generated.json").write_text(json.dumps(data), encoding="utf-8")
        (self.tmp / "src/features/licenses/LicenseDialog.tsx").write_text(
            "export const LicenseDialog = () => null;\n", encoding="utf-8"
        )
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("formatVersion 1 and the product license declaration" in e for e in errors), errors)
        self.assertTrue(any("keep upstream Kiri MIT and OCR runtime Apache-2.0 attribution separate" in e for e in errors), errors)
        self.assertTrue(any("LicenseDialog must render the generated license data" in e for e in errors), errors)

    def test_rejects_missing_license_layering_doc(self) -> None:
        (self.tmp / "docs/licenses.md").write_text("# Licenses\n\nAll MIT.\n", encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("docs/licenses.md must document the product license identifier and layering" in e for e in errors), errors)

    def test_rejects_pruned_agent_prose_reintroduction(self) -> None:
        for rel in ("docs/adr/0001-test.md", "docs/qa/note.md", "docs/architecture.md", "docs/roadmap.md"):
            target = self.tmp / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("# stale prose\n", encoding="utf-8")
            errors = MOD.check_repo(self.tmp)
            self.assertTrue(any("forbidden competing prose path" in e for e in errors), (rel, errors))
            if target.parent != self.tmp / "docs":
                shutil.rmtree(target.parent)
            else:
                target.unlink()


if __name__ == "__main__":
    unittest.main()
