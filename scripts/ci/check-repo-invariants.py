#!/usr/bin/env python3
"""Executable repository invariants codified from Kiri's agent prose rules."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
from pathlib import Path

EXPECTED_LANGUAGES = [
    "en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
    "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk",
]
EXPECTED_USER_DOC_LOCALES = ["", ".zh-CN", ".zh-TW", ".ja", ".de", ".ko", ".fr", ".ru"]
EXPECTED_README_FILES = [
    "README.md",
    "docs/readme/en.md",
    "docs/readme/zh-TW.md",
    "docs/readme/ja.md",
    "docs/readme/de.md",
    "docs/readme/ko.md",
    "docs/readme/fr.md",
    "docs/readme/ru.md",
]

# Default budget; `.agents/kit.json` `agentsBudget` overrides when present.
MAX_AGENTS_MD_BYTES = 6144
MAX_AGENTS_MD_LINES = 80
FORBIDDEN_PROSE_PATHS = (
    "docs/plans",
    "docs/spec",
    "docs/adr",
    "docs/qa",
    "docs/architecture.md",
    "docs/roadmap.md",
    "docs/windows-capture-incident.md",
)

PROJECT_LICENSE_ID = "LicenseRef-PleaseGuideMe-Proprietary"
OPEN_SOURCE_GRANT_RE = re.compile(
    r"Permission is hereby granted|THE SOFTWARE IS PROVIDED \"AS IS\""
)
UPSTREAM_LICENSE_SHA256 = {
    "LICENSES/KIRI-MIT.txt": "97a22a00f584087924df7593e57fa164d02b180ca90b34dad69b23af77cd70d8",
    "LICENSES/Apache-2.0.txt": "6dcd8c31a103940f8e10611eb41820aaf9be19691abc7e1528b853d8dfe1aec4",
}
REQUIRED_LICENSE_ARTIFACTS = (
    "LICENSE",
    "NOTICE",
    "THIRD_PARTY_NOTICES.md",
    "LICENSES/README.md",
    "LICENSES/KIRI-MIT.txt",
    "LICENSES/Apache-2.0.txt",
    "docs/licenses.md",
    "src/features/licenses/licenses.generated.json",
    "src/features/licenses/LicenseDialog.tsx",
)

FRONTEND_NET_RE = re.compile(r"\bWebSocket\s*\(|XMLHttpRequest|navigator\.sendBeacon|\bEventSource\s*\(")
FRONTEND_FETCH_RE = re.compile(r"\bfetch\s*\(")
FRONTEND_LOCAL_FETCH_ALLOWLIST = {
    "src/windows/EditorWindow.tsx",
    "src/windows/OverlayWindow.tsx",
}
EXTERNAL_FETCH_LITERAL_RE = re.compile(r"""\bfetch\s*\(\s*["'`]https?://""", re.IGNORECASE)
FORBIDDEN_MEDIA_BIN_RE = re.compile(r"""["'](?:ffmpeg|ffprobe|yt-dlp)(?:\.exe)?["']""")
FORBIDDEN_TCC_RE = re.compile(r"\btccutil\s+reset\b")
SECRET_OR_PATH_RE = re.compile(
    r"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----"
    r"|/Users/[A-Za-z0-9._-]+/"
    r"|C:\\\\Users\\\\[A-Za-z0-9._-]+\\\\"
)
STATIC_LOCALE_IMPORT_RE = re.compile(r"""^\s*import\s+\w+\s+from\s+["']\.\/(?!en\.json["'])[^"']+\.json["']""", re.MULTILINE)


def strip_rust_cfg_test(source: str) -> str:
    idx = source.find("#[cfg(test)]")
    return source if idx < 0 else source[:idx]


def check_version_parity(root: Path, errors: list[str]) -> None:
    pkg = json.loads((root / "package.json").read_text(encoding="utf-8"))
    tauri_conf = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    cargo_toml = (root / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
    cargo_lock = (root / "src-tauri/Cargo.lock").read_text(encoding="utf-8")

    pkg_ver = pkg.get("version")
    tauri_ver = tauri_conf.get("version")
    m_toml = re.search(r'(?ms)^\[package\].*?^version\s*=\s*"([^"]+)"', cargo_toml)
    toml_ver = m_toml.group(1) if m_toml else None
    m_lock = re.search(r'(?ms)^\[\[package\]\]\s*\nname\s*=\s*"kiri"\s*\nversion\s*=\s*"([^"]+)"', cargo_lock)
    lock_ver = m_lock.group(1) if m_lock else None

    versions = {
        "package.json": pkg_ver,
        "src-tauri/tauri.conf.json": tauri_ver,
        "src-tauri/Cargo.toml": toml_ver,
        "src-tauri/Cargo.lock": lock_ver,
    }
    if len(set(versions.values())) != 1 or None in versions.values():
        errors.append(f"version mismatch across manifests: {versions}")


def check_i18n_invariants(root: Path, errors: list[str]) -> None:
    i18n_index = (root / "src/i18n/index.ts").read_text(encoding="utf-8")
    if STATIC_LOCALE_IMPORT_RE.search(i18n_index):
        errors.append(
            "src/i18n/index.ts must not statically import non-English locale JSON files "
            "(use lazy dynamic import() to keep window entry chunks compact)"
        )
    rust_locale = (root / "src-tauri/src/core/locale.rs").read_text(encoding="utf-8")
    m_rust = re.search(r"pub const LANGUAGES:\s*\[&str;\s*\d+\]\s*=\s*\[([\s\S]*?)\];", rust_locale)
    rust_langs = re.findall(r'"([^"]+)"', m_rust.group(1)) if m_rust else []
    if rust_langs != EXPECTED_LANGUAGES:
        errors.append(f"Rust LANGUAGES mismatch: {rust_langs}")

    compact_js = (root / "scripts/compact-translations.mjs").read_text(encoding="utf-8")
    compact_langs = re.findall(r'"([a-z]{2}(?:-[A-Za-z]+)?)"', compact_js)
    if compact_langs != EXPECTED_LANGUAGES:
        errors.append(f"scripts/compact-translations.mjs language list mismatch: {compact_langs}")

    json_langs = sorted(p.stem for p in (root / "src/i18n").glob("*.json"))
    if json_langs != sorted(EXPECTED_LANGUAGES):
        errors.append(f"src/i18n/*.json mismatch: {json_langs}")


def check_privacy_and_platform_boundaries(root: Path, errors: list[str]) -> None:
    # 0. Production CSP must never allow external network connections from WebViews.
    tauri_conf = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    csp = ((tauri_conf.get("app") or {}).get("security") or {}).get("csp") or ""
    m_connect = re.search(r"connect-src\s+([^;]+)", csp)
    if not m_connect:
        errors.append("src-tauri/tauri.conf.json: missing connect-src directive in production CSP")
    else:
        tokens = set(m_connect.group(1).split())
        allowed_tokens = {"'self'", "ipc:", "http://ipc.localhost", "kiri:", "http://kiri.localhost"}
        extra = sorted(tokens - allowed_tokens)
        if extra:
            errors.append(
                f"src-tauri/tauri.conf.json: production CSP connect-src allows external origins: {extra}"
            )

    # 1. Frontend must never make external network calls; only explicit local kiri:// loaders may call fetch().
    for path in sorted((root / "src").rglob("*")):
        if not path.is_file() or path.suffix not in (".ts", ".tsx", ".js", ".mjs"):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        rel = path.relative_to(root).as_posix()
        if FRONTEND_NET_RE.search(text) or EXTERNAL_FETCH_LITERAL_RE.search(text):
            errors.append(f"{rel}: direct frontend network API call violates Rust-only network boundary")
        elif FRONTEND_FETCH_RE.search(text) and rel not in FRONTEND_LOCAL_FETCH_ALLOWLIST:
            errors.append(f"{rel}: unexpected fetch() outside local kiri:// allowlist")
        if SECRET_OR_PATH_RE.search(text):
            errors.append(f"{rel}: contains personal absolute path or private key material")

    # 2. Rust production sources must not spawn third-party media binaries, reset TCC, or leak local paths.
    for path in sorted((root / "src-tauri/src").rglob("*")):
        if not path.is_file() or path.suffix not in (".rs", ".m", ".h"):
            continue
        if path.name.endswith("_tests.rs") or path.name == "tests.rs":
            continue
        raw = path.read_text(encoding="utf-8", errors="replace")
        prod = strip_rust_cfg_test(raw) if path.suffix == ".rs" else raw
        rel = path.relative_to(root).as_posix()
        if FORBIDDEN_MEDIA_BIN_RE.search(prod):
            errors.append(f"{rel}: references forbidden third-party media binary (must use native media APIs)")
        if FORBIDDEN_TCC_RE.search(prod):
            errors.append(f"{rel}: must never invoke `tccutil reset`")
        if SECRET_OR_PATH_RE.search(prod):
            errors.append(f"{rel}: contains personal absolute path or private key material")

    # 3. Repository scripts must never run `tccutil reset`.
    for path in sorted((root / "scripts").rglob("*")):
        if not path.is_file() or path.suffix not in (".sh", ".py", ".mjs", ".js", ".ps1"):
            continue
        if path.name == "check-repo-invariants.py" or path.name == "check-repo-invariants-test.py":
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        rel = path.relative_to(root).as_posix()
        if FORBIDDEN_TCC_RE.search(text):
            errors.append(f"{rel}: must never invoke `tccutil reset`")


def check_user_docs_and_links(root: Path, errors: list[str]) -> None:
    for rel in EXPECTED_README_FILES:
        if not (root / rel).is_file():
            errors.append(f"missing required user overview doc: {rel}")
    for stem in ("usage", "video-editing"):
        for suffix in EXPECTED_USER_DOC_LOCALES:
            rel = f"docs/{stem}{suffix}.md"
            if not (root / rel).is_file():
                errors.append(f"missing required user guide: {rel}")

    md_files = [
        p for p in root.glob("*.md") if p.is_file()
    ] + [
        p for p in (root / "docs").rglob("*.md") if p.is_file()
    ]
    link_re = re.compile(r"\[[^\]]*\]\(([^)]+)\)|\b(?:href|src)=[\"']([^\"']+)[\"']")
    for md in sorted(md_files):
        text = md.read_text(encoding="utf-8", errors="replace")
        for m in link_re.finditer(text):
            target = (m.group(1) or m.group(2) or "").strip()
            if not target:
                continue
            cleaned = target.lstrip("<").rstrip(">").split("?", 1)[0].split("#", 1)[0]
            if not cleaned or re.match(r"^(?:[a-z]+:|/)", cleaned, re.IGNORECASE):
                continue
            from urllib.parse import unquote
            resolved = (md.parent / unquote(cleaned)).resolve()
            if not resolved.exists():
                errors.append(f"broken relative link: {md.relative_to(root).as_posix()} -> {target}")


def load_agents_budget(root: Path) -> tuple[int, int]:
    max_bytes = MAX_AGENTS_MD_BYTES
    max_lines = MAX_AGENTS_MD_LINES
    kit_path = root / ".agents" / "kit.json"
    if not kit_path.is_file():
        return max_bytes, max_lines
    try:
        kit = json.loads(kit_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return max_bytes, max_lines
    budget = kit.get("agentsBudget") if isinstance(kit, dict) else None
    if not isinstance(budget, dict):
        return max_bytes, max_lines
    value = budget.get("maxBytes")
    if isinstance(value, int) and not isinstance(value, bool) and value > 0:
        max_bytes = value
    value = budget.get("maxLines")
    if isinstance(value, int) and not isinstance(value, bool) and value > 0:
        max_lines = value
    return max_bytes, max_lines


def check_agent_doc_budget(root: Path, errors: list[str], enforce_budget: bool) -> None:
    for forbidden in FORBIDDEN_PROSE_PATHS:
        if (root / forbidden).exists():
            errors.append(f"forbidden competing prose path exists: {forbidden}")
    if not enforce_budget:
        return
    agents_md = root / "AGENTS.md"
    if not agents_md.is_file():
        errors.append("AGENTS.md is missing")
        return
    max_bytes, max_lines = load_agents_budget(root)
    size = agents_md.stat().st_size
    lines = len(agents_md.read_text(encoding="utf-8", errors="replace").split("\n"))
    if size > max_bytes:
        errors.append(
            f"AGENTS.md is {size} bytes, exceeding the {max_bytes}-byte budget "
            "(turn enforceable constraints into code/lints/tests instead of prose)"
        )
    if lines > max_lines:
        errors.append(
            f"AGENTS.md is {lines} lines, exceeding the {max_lines}-line budget "
            "(turn enforceable constraints into code/lints/tests instead of prose)"
        )


def check_license_notices(root: Path, errors: list[str]) -> None:
    for rel in REQUIRED_LICENSE_ARTIFACTS:
        target = root / rel
        if not target.is_file():
            errors.append(f"missing required license/compliance artifact: {rel}")
    license_path = root / "LICENSE"
    if license_path.is_file():
        license_text = license_path.read_text(encoding="utf-8", errors="replace")
        if PROJECT_LICENSE_ID not in license_text:
            errors.append(f"LICENSE must declare the product license {PROJECT_LICENSE_ID}")
        if OPEN_SOURCE_GRANT_RE.search(license_text):
            errors.append("LICENSE grants open-source permissions that contradict the product's reserved-rights license")
    package_json = root / "package.json"
    if package_json.is_file():
        try:
            pkg_license = json.loads(package_json.read_text(encoding="utf-8")).get("license")
        except (OSError, ValueError):
            pkg_license = None
        if pkg_license != "UNLICENSED":
            errors.append("package.json: license must stay UNLICENSED so npm never assumes an open-source license")
    for rel, expected_sha in UPSTREAM_LICENSE_SHA256.items():
        target = root / rel
        if target.is_file():
            actual_sha = hashlib.sha256(target.read_bytes()).hexdigest()
            if actual_sha != expected_sha:
                errors.append(f"upstream license text changed without updating compliance records: {rel}")
    product_name_re = re.compile(r"please[- ]guide[- ]me", re.IGNORECASE)
    notice_path = root / "NOTICE"
    if notice_path.is_file() and not product_name_re.search(notice_path.read_text(encoding="utf-8", errors="replace")):
        errors.append("NOTICE must identify please-guide-me and its upstream components")
    notices_path = root / "THIRD_PARTY_NOTICES.md"
    if notices_path.is_file():
        notices_text = notices_path.read_text(encoding="utf-8", errors="replace")
        if not product_name_re.search(notices_text) or "Kiri" not in notices_text:
            errors.append("THIRD_PARTY_NOTICES.md must cover both please-guide-me and upstream Kiri attribution")
    licenses_doc = root / "docs/licenses.md"
    if licenses_doc.is_file() and PROJECT_LICENSE_ID not in licenses_doc.read_text(encoding="utf-8", errors="replace"):
        errors.append("docs/licenses.md must document the product license identifier and layering")
    generated_path = root / "src/features/licenses/licenses.generated.json"
    if generated_path.is_file():
        try:
            data = json.loads(generated_path.read_text(encoding="utf-8"))
        except ValueError:
            errors.append("src/features/licenses/licenses.generated.json is not valid JSON")
            data = {}
        if data.get("formatVersion") != 1 or data.get("project", {}).get("license") != PROJECT_LICENSE_ID:
            errors.append("licenses.generated.json must keep formatVersion 1 and the product license declaration")
        upstream = {item.get("id"): item for item in data.get("upstream", []) if isinstance(item, dict)}
        if upstream.get("upstream-kiri", {}).get("license") != "MIT" or upstream.get("ocr-runtime", {}).get("license") != "Apache-2.0":
            errors.append("licenses.generated.json must keep upstream Kiri MIT and OCR runtime Apache-2.0 attribution separate")
    dialog_path = root / "src/features/licenses/LicenseDialog.tsx"
    if dialog_path.is_file() and "licenses.generated.json" not in dialog_path.read_text(encoding="utf-8", errors="replace"):
        errors.append("LicenseDialog must render the generated license data instead of hand-written notices")


def check_repo(root: Path, enforce_budget: bool = True) -> list[str]:
    errors: list[str] = []
    check_version_parity(root, errors)
    check_i18n_invariants(root, errors)
    check_privacy_and_platform_boundaries(root, errors)
    check_license_notices(root, errors)
    check_user_docs_and_links(root, errors)
    check_agent_doc_budget(root, errors, enforce_budget=enforce_budget)
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument(
        "--skip-doc-budget",
        action="store_true",
        default=False,
    )
    args = parser.parse_args()
    errors = check_repo(args.root.resolve(), enforce_budget=not args.skip_doc_budget)
    if errors:
        for err in errors:
            print(f"INVARIANT VIOLATION: {err}", file=sys.stderr)
        return 1
    print("Repository invariants passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
