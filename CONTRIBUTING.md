# Contributing to please-guide-me

Thanks for helping make please-guide-me better. Pull requests are welcome for bug fixes,
features, documentation, and translations, including your first contribution.

AI-assisted contributions are welcome. You may use AI tools to help with code,
tests, documentation, or translations. Please review and understand everything
you submit, verify it with checks appropriate to the change, and include a
summary of the change and your verification results in the PR.

The project's AI development rules and workflow live in [`AGENTS.md`](AGENTS.md)
and [`.agents/README.md`](.agents/README.md) (rules in `.agents/rules/`, project
skills in `.agents/skills/`). Run `node scripts/check.mjs` before handing work
off or opening a PR.

CI runs required checks on ordinary commits; request platform acceptance packages
or full verification explicitly. See `.github/workflows/build.yml` and `scripts/qa/ci-plan.py` for CI profiles.

## Development setup

Use Rust 1.88+, Node.js 20.19+ (or 22.12+), and pnpm. macOS development
requires macOS 14+; Windows-specific behavior is also built in CI.

Install Xcode Command Line Tools on macOS, MSVC C++ build tools on Windows,
or the [Ubuntu dependencies](docs/linux.md#build-from-source) on Linux.

```bash
git clone https://github.com/LawyerCH/please-guide-me.git
cd please-guide-me
pnpm install --frozen-lockfile
pnpm tauri dev
# Compile the application without packaging an installer:
pnpm tauri build --no-bundle
```

macOS development requires a stable signing identity (`PLEASE_GUIDE_ME_SIGNING_IDENTITY`; legacy `KIRI_SIGNING_IDENTITY` remains a fallback; see `scripts/codesign-identity.sh` and `docs/please-guide-me.md`).
Use the Tauri commands: a plain `cargo build` executable does not include
frontend assets.

Desktop builds fetch the pinned Newbee OCR CLI for their target and the shared
PP-OCRv6 small models. Build tooling verifies the files before packaging them.
Recognition works offline after installation.

Before submitting changes:

```bash
pnpm install --frozen-lockfile
pnpm check:fast
pnpm test:agent-gates
pnpm licenses:verify
node scripts/check.mjs
./scripts/check.sh
pnpm test:release-tools
pnpm build
cargo test --locked --manifest-path src-tauri/Cargo.toml --all-targets
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
git diff --check
```

If you change `package.json`, `pnpm-lock.yaml`, `src-tauri/Cargo.toml`,
`src-tauri/Cargo.lock`, `LICENSE`, `NOTICE`, `LICENSES/`, or
`src-tauri/ocr/{LICENSE,NOTICE.txt}`, regenerate and verify the notices:

```bash
pnpm licenses:generate
pnpm licenses:verify
```

Iterating on one layer? Use `pnpm check:fast` (skips the full
`scripts/check.sh` gate) or `./scripts/check.sh --quick frontend|rust|ci`; the
full `./scripts/check.sh` runs from `node scripts/check.mjs`. Gate timeouts can
be raised with `AGENTS_GATE_TIMEOUT_MS` / `AGENTS_PROJECT_TIMEOUT_MS`. Details are in
`.agents/rules/verification.md`.

`src-tauri` is the only Rust workspace. Do not add a parallel root Cargo
workspace or a second Tauri application. Capture tests must use injected data
or an isolated harness; normal development and production builds always capture
the real desktop and use the real local library.

For macOS capture, recording, focus, or permission work, package with a stable
signing identity through `./scripts/package-app.sh`. Do not reset privacy
permissions or use the user's capture library as test data.

## Pull requests

- Keep each change focused and explain the user-facing behavior.
- Add or update core tests when changing storage, metadata, or geometry.
- Keep feature claims aligned with current source and `AGENTS.md`.
- Preserve local-first behavior. Network features require an explicit user
  action and a documented privacy model.
- Remove unused dependencies and avoid adding new ones without a concrete
  platform or product need.

Use Issues for bugs and feature discussion. Do not include private captures,
credentials, or personal paths in reports.

## Licensing of contributions

please-guide-me's own code, branding, and documentation are currently
proprietary and all rights are reserved (see [`LICENSE`](LICENSE)). Upstream Kiri
material remains under MIT (`LICENSES/KIRI-MIT.txt`), and bundled or third-party
components keep their own licenses (see [`NOTICE`](NOTICE),
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md), and
[`docs/licenses.md`](docs/licenses.md)).

By opening a pull request, you confirm that you are authorized to submit the
contribution and that it can be distributed as part of this repository under
its current licensing policy. Do not copy in code, assets, or dependencies
whose license is incompatible with distribution here, and preserve all
upstream copyright and license notices. If you change dependencies or license
files, run `pnpm licenses:generate` and `pnpm licenses:verify` as described
above; do not hand-edit generated license notices.
