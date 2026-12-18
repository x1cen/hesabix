# Plan 010: Build GitHub Actions Cross-Platform Release & Pre-Beta Packaging Pipeline

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- .github/workflows/ Dockerfile packaging/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: M
- **Risk**: HIGH
- **Depends on**: plans/001-workspace-scaffold-and-ci-foundation.md, plans/005-axum-v2-core-accounting-api.md, plans/008-core-accounting-ui-screens.md, plans/009-legacy-postgres-migration-tool.md
- **Category**: dx
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

The user explicitly requested GitHub Actions for final builds and pre-beta releases across **Android, Windows, Linux Desktop, and Server**. Because CI configuration is authorization code (`THREAT-MODEL.md` surface `S8`, `G8`), every workflow must be SHA-pinned, least-privilege, injection-safe, and produce attested, reproducible pre-beta artifacts (`v0.1.0-beta.N`) including Android 16KB page-alignment verification.

## Current state

- Plans `001`, `005`, `008`, `009` deliver the workspace, baseline `.github/workflows/ci.yml`, `hesabix-server`, `hesabix-migrate`, and `hesabix-app` (Dioxus 0.7 Wry/WebView).
- Target matrix from `ADR-012`, `ADR-013`, and `rust/research/ci-release-and-supply-chain.md`:
  - **Server & Migrator**: `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, multi-arch GHCR OCI image (`hesabix-server`).
  - **Linux Desktop**: `.AppImage`, `.deb`, `.tar.gz` built strictly on **`ubuntu-22.04`** (glibc 2.35 compat!).
  - **Windows Desktop**: `.msi`, `-setup.exe` built on `windows-latest` with MSVC + Strawberry Perl/NASM (for vendored OpenSSL).
  - **Android**: `.apk` + `.aab` built on `ubuntu-latest` with JDK 17 (Temurin), Android SDK, **NDK r27+**, `cargo-ndk`, targets `aarch64-linux-android` + `armv7-linux-androideabi`, verified for **16KB ELF page alignment** (`0x4000`).
- Supply-chain rules (`R-21`):
  - Pin every third-party GitHub Action to a **verified 40-char commit SHA** (`gh api` / `git ls-remote`).
  - Zero `pull_request_target` on untrusted code.
  - Pass dynamic values via `env:`, never `${{ github.event.* }}` directly inside `run:`.
  - Release signing secrets live exclusively in GitHub Environment `release` (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`, `WINDOWS_CERT_PFX_BASE64`, `WINDOWS_CERT_PASSWORD`).
  - Publish `SHA256SUMS.txt`, CycloneDX SBOM, and GitHub Artifact Attestations (`actions/attest-build-provenance`).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Validate workflow syntax | `actionlint .github/workflows/*.yml` | exit 0 |
| Audit workflow security | `zizmor .github/workflows/` | 0 high/critical findings |
| Verify SHA pinning | `grep -rnE '^\s*uses:' .github/workflows/ \| grep -vE '@[0-9a-f]{40}'` | no matches |
| Android 16KB check | `zipalign -c -P 16 4 app.apk && llvm-readelf -l lib*.so \| grep LOAD` | align `0x4000` |

## Scope

**In scope**:
- `.github/workflows/ci.yml` (expand with PostgreSQL 16 service container for RLS/auth/server/migrate tests + `SQLX_OFFLINE=true`)
- `.github/workflows/security-audit.yml` (`cargo-audit`, `cargo-deny`, `actionlint`, `zizmor` on PR + weekly cron)
- `.github/workflows/release-prebeta.yml` (matrix build, packaging, SBOM, checksums, provenance attestation, pre-release GitHub Release)
- `Dockerfile` (multi-stage minimal non-root distroless/debian-slim server image)
- `packaging/linux/hesabix.desktop` & `packaging/windows/` (optional WiX/NSIS overrides if needed by `dx`)
- `docs/RELEASE_PREBETA.md` (short operator runbook for tag rulesets, `release` environment secrets, and verifying attestations with `gh attestation verify`)
- `plans/README.md` (status row for 010 only)

**Out of scope**:
- Committing any real or throwaway `.jks`/`.keystore`/`.pfx` signing keys to git (STRICTLY forbidden!)
- Production app-store publishing automation (Google Play / Microsoft Store post-beta)

## Git workflow

- Branch: `feat/010-github-actions-release`
- Conventional commits; do NOT push or trigger a release tag unless explicitly instructed.

## Steps

### Step 1: Expand `.github/workflows/ci.yml` and add `.github/workflows/security-audit.yml`

- `ci.yml`: add PostgreSQL 16 service container job running `sqlx migrate run`, RLS tests as `NOBYPASSRLS` role `hesabix_app`, `hesabix-auth`, `hesabix-server`, and `hesabix-migrate` tests; add `SQLX_OFFLINE=true cargo check --workspace`.
- `security-audit.yml`: scheduled weekly + PR trigger running `cargo-audit`, `cargo-deny check`, `actionlint`, and `zizmor` — pinned SHAs, `permissions: contents: read`.

**Verify**: `actionlint .github/workflows/ci.yml .github/workflows/security-audit.yml` → exit 0.

### Step 2: Add minimal non-root `Dockerfile` and `packaging/linux/hesabix.desktop`

- `Dockerfile`: multi-stage build producing minimal runtime image running as non-root UID `65532`, healthcheck against `/api/v2/health`, zero build tools/secrets in final layer, `.dockerignore` excluding `target/`, `plans/`, `.env`, `*.db`.

**Verify**: `docker build -t hesabix-server:ci .` (if Docker daemon available) or `hadolint Dockerfile` → exits 0.

### Step 3: Write `.github/workflows/release-prebeta.yml`

- Trigger strictly on `push: tags: ['v*-beta.*', 'v*-rc.*']` and `workflow_dispatch`.
- Top-level `permissions: contents: read`.
- Pin `dioxus-cli` version to match `Cargo.lock`'s `dioxus` minor/patch version.
- Jobs:
  1. `build-server` (`x86_64-unknown-linux-gnu` on `ubuntu-22.04`, `aarch64-unknown-linux-gnu` on `ubuntu-22.04-arm` or cross) -> tarballs + multi-arch GHCR image.
  2. `build-linux-desktop` (`ubuntu-22.04` with `libwebkit2gtk-4.1-dev` + `libgtk-3-dev`) -> `.AppImage`, `.deb`, `.tar.gz`.
  3. `build-windows-desktop` (`windows-latest` with Strawberry Perl + NASM for vendored OpenSSL) -> `.msi`, `-setup.exe` (sign conditionally if `WINDOWS_CERT_PFX_BASE64` secret is configured; otherwise label artifact filename `-unsigned`).
  4. `build-android` (`ubuntu-latest`, Temurin JDK 17, Android SDK + **NDK r27+**, `cargo-ndk`) -> `.apk` + `.aab` (verify **16KB alignment** via `zipalign -c -P 16 4` and `llvm-readelf -l` + inspect merged `AndroidManifest.xml` for `android:allowBackup="false"`!). Fail job if alignment or `allowBackup` check fails!
  5. `publish-release` (only job with `environment: release`, `permissions: { contents: write, id-token: write, attestations: write }`) -> downloads artifacts, generates CycloneDX SBOM (`cargo-cyclonedx`) + `SHA256SUMS.txt`, calls `actions/attest-build-provenance`, creates GitHub **Pre-release** (`prerelease: true`) via SHA-pinned `softprops/action-gh-release`.

**Verify**: `actionlint .github/workflows/*.yml && ! (grep -rnE '^\s*uses:' .github/workflows/ | grep -vE '@[0-9a-f]{40}')` → exits 0.

### Step 4: Write `docs/RELEASE_PREBETA.md`

Document exact repository settings operators must apply in GitHub UI (since UI settings aren't in git): tag protection ruleset on `v*`, `release` Environment required reviewers, secret names, Android Play App Signing upload instructions, and user verification command (`gh attestation verify <file> --owner x1cen`).

**Verify**: `test -f docs/RELEASE_PREBETA.md && zizmor .github/workflows/` → exits 0 (0 high/critical).

## Test plan

- Validate all workflow files with `actionlint` and `zizmor`.
- Verify zero raw `${{ github.event.* }}` interpolation inside `run:` blocks.
- Verify first live dry-run via `workflow_dispatch` on a branch/test tag (only once authorized by user to push).

## Done criteria

- [ ] `actionlint .github/workflows/*.yml` exits 0.
- [ ] Every `uses:` across all workflow files is pinned to a verified 40-char commit SHA.
- [ ] Zero `pull_request_target` triggers and zero hardcoded signing keys/secrets.
- [ ] Android job enforces both 16KB ELF alignment AND merged `allowBackup="false"` checks.
- [ ] `plans/README.md` row `010` updated to `DONE`.

## STOP conditions

- Unable to resolve real 40-char SHAs for any action (never fabricate commit hashes!).
- Android `bundled-sqlcipher-vendored-openssl` fails CI compilation after two targeted NDK env fixes -> escalate to SQLite3MC contingency ADR (`ADR-006`).
- `ubuntu-22.04-arm` runner unavailable on repository plan -> switch to `cross` / `cargo-zigbuild` or QEMU build step and document.

## Maintenance notes

- Dependabot (`ecosystem: github-actions` + `cargo`) can be enabled post-beta to keep SHA-pinned actions and `libsqlite3-sys` advisories current.
- Re-check Linux AppImage `ubuntu-22.04` runner deprecation dates before rolling forward.
