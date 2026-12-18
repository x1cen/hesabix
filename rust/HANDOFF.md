# Session Handoff — Hesabix v2 Pure Rust Rewrite

**Updated**: 2026-12-18 (base commit `f55ac93`)
**Phase**: Pre-Beta (`v0.1.0-beta.1`) Wave 0–2 complete, CVE-clean (`cargo-audit` 0 vulnerabilities, `cargo-deny` all ok), release binary built (`7.5M`), ready to commit, push, and tag.

## Where Things Stand

- **9 Pure-Rust Crates** (Edition 2024, MSRV `1.89`, `unsafe_code = "deny"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`):
  - `hesabix-core`, `hesabix-proto`, `hesabix-db-pg` (`sqlx-core` + `sqlx-postgres`, embedded `_hesabix_migrations` runner — zero `sqlx-sqlite`/`sqlx-mysql`/`rsa`), `hesabix-auth` (`ed25519-dalek 3.0`, pure Argon2id), `hesabix-server` (full core REST + sync + `/invoices` + `/reports/account-ledger/{id}` + `/openapi.json` + `/plugins`, stripped `7.5M` release binary), `hesabix-local-db` (`rusqlite 0.44` / SQLCipher `4.21` / SQLite `3.54.1`, `PassphraseKeyProvider`, `OsKeyringProvider`, `FailClosedAndroidKeyProvider`), `hesabix-sync`, `hesabix-app` (interactive Dioxus 0.7 Wry/WebView UI wired to live `LocalVault`), `hesabix-plugin-sdk`.
- **Legacy Migration Retired (`ADR-015`)**: No `hesabix-migrate`, no `legacy_id_map`, no `bcrypt`.
- **Local Verification Results**:
  - `cargo fmt --all -- --check`: exit 0
  - `cargo clippy --workspace --all-targets -- -D warnings`, `hesabix-local-db --all-features`, `hesabix-app --features desktop-ui`: exit 0 (0 warnings)
  - `PROPTEST_CASES=2000 cargo test --workspace` (live PG16 `NOBYPASSRLS` + 2-device SQLCipher sync): **30 passed, 0 failed**
  - `cargo test -p hesabix-local-db --all-features`: **3 passed, 0 failed**
  - `cargo deny check` (`0.22.3`): **`advisories ok, bans ok, licenses ok, sources ok`**
  - `cargo audit` (`0.23.0`): **0 vulnerabilities found**
- **CI/Release & Audit**:
  - [.github/workflows/ci.yml](../.github/workflows/ci.yml), [.github/workflows/security-audit.yml](../.github/workflows/security-audit.yml), [.github/workflows/release-prebeta.yml](../.github/workflows/release-prebeta.yml) (`libdbus-1-dev` added, all actions 40-char SHA pinned)
  - [../Dockerfile](../Dockerfile), [../deny.toml](../deny.toml), [../docs/RELEASE_PREBETA.md](../docs/RELEASE_PREBETA.md), [../docs/SECURITY_AUDIT_PREBETA.md](../docs/SECURITY_AUDIT_PREBETA.md)

## Next Actions

1. Commit working tree, push `main`, and push tag `v0.1.0-beta.1` to trigger GitHub Actions CI, security audit, and cross-platform pre-beta release builds.
2. Configure the protected `release` environment (signing keys for Android/Windows if promoting beyond pre-beta) and verify live CI Windows MSVC, Android NDK r27 16 KB `readelf -l`, and merged APK manifest checks.
3. Proceed to Wave 3–6 plugin crates (`plans/wave3-6/`).

## Notes

- Changes are uncommitted in the working tree; `/root/hesabix/LICENSE` is untouched.
- Temporary Docker PostgreSQL container `hbx-pg-test` has been removed.
