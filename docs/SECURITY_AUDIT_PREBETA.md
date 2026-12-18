# Pre-Beta Security Audit Gate — Hesabix v2

**Date**: 2026-12-18  
**Base commit**: `f55ac93` (working tree uncommitted)  
**Threat model**: [THREAT-MODEL.md](../THREAT-MODEL.md) (format v1)  
**Scope**: All 9 pure-Rust crates (`v0.1.0-beta.1`, Edition 2024, MSRV `1.89`), `Dockerfile`, `deny.toml`, and `.github/workflows/*.yml`. Legacy migration (`S7`) is retired per `ADR-015`.

## Supply-Chain Vulnerability Remediation (Zero Ignored Vulnerabilities)

| Advisory | Prior Crate | Remediation Applied | Verification |
|---|---|---|---|
| `RUSTSEC-2026-0459` (CVE-2026-119375, Medium 6.8) | `libsqlite3-sys 0.30.1` via `rusqlite 0.32.1` | Upgraded to `rusqlite 0.44.0` + `libsqlite3-sys 0.41.0` + `sqlcipher-src 421.0.0` (SQLite `3.54.1`) | Eliminated (`cargo audit` 0 vulnerabilities) |
| `RUSTSEC-2026-0620` (AVX-512 nightly bug) | `curve25519-dalek 4.1.3` via `ed25519-dalek 2.2.0` | Upgraded to `ed25519-dalek 3.0.0` + `curve25519-dalek 5.1.0` | Eliminated (`cargo audit` 0 vulnerabilities) |
| `RUSTSEC-2023-0071` (Marvin Attack, Medium 5.9) | `rsa 0.9.10` via optional `sqlx-mysql` | Replaced `sqlx` meta-crate with `sqlx-core 0.8.6` + `sqlx-postgres 0.8.6` and embedded advisory-locked `_hesabix_migrations` runner | `rsa`, `sqlx-sqlite`, and `sqlx-mysql` removed from `Cargo.lock` |

Non-vulnerability `deny.toml` policy: `wildcards = "deny"` (internal workspace path deps pinned to `version = "0.1.0-beta.1"`), unused licenses removed, `blessing` and `WTFPL` allowed for `sqlcipher-src`, and only non-vulnerability `RUSTSEC-2026-0543` (`chrono` unmaintained, required by `sqlx-core 0.8` and `utoipa 5`) ignored with documented rationale.

## Commands Executed & Observed Results

| Check | Command | Observed Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | Exit 0 |
| Workspace Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 (0 warnings) |
| Keystore Feature Clippy | `cargo clippy -p hesabix-local-db --all-targets --all-features -- -D warnings` | Exit 0 (0 warnings) |
| Desktop UI Clippy | `cargo clippy -p hesabix-app --features desktop-ui -- -D warnings` | Exit 0 (0 warnings) |
| Full Test Suite (Live PG16 `NOBYPASSRLS` + SQLCipher 4.21 + `PROPTEST_CASES=2000`) | `PROPTEST_CASES=2000 TEST_OWNER_DATABASE_URL=... cargo test --workspace` | **30 passed, 0 failed, 0 ignored** (all doc-tests 0 failed) |
| Keystore Feature Tests | `cargo test -p hesabix-local-db --all-features` | **3 passed, 0 failed** |
| Release Binary Build | `cargo build --release --locked -p hesabix-server` | Exit 0 (**7.5M** stripped thin-LTO binary) |
| OpenAPI 3.1 Schema (release binary) | `./target/release/hesabix-server --dump-openapi \| python3 -m json.tool > /dev/null` | Exit 0 |
| `cargo-deny 0.22.3` (SHA256-verified) | `cargo deny check` | **`advisories ok, bans ok, licenses ok, sources ok`** (exit 0) |
| `cargo-audit 0.23.0` | `cargo audit` | **0 vulnerabilities found** (exit 0; 9 allowed warnings: 7 unmaintained + 2 transitive unsound `glib 0.18.5` / `rand 0.7.3`) |
| Lockfile Sync | `cargo check --locked -p hesabix-server` | Exit 0 (`LOCKFILE_SYNCED`) |
| Float ban (`G1`) | `grep -rnE '\b(f32\|f64)\b' crates/{hesabix-core,hesabix-db-pg,hesabix-server,hesabix-local-db,hesabix-sync,hesabix-app}/src` | 0 matches |
| SQLite `REAL` ban (`G1`) | `grep -rnE '^[^-]*\bREAL\b' crates/hesabix-local-db/migrations` | 0 non-comment matches |
| Forbidden crates in `Cargo.lock` | `grep -qE '^name = "(rsa\|sqlx-sqlite\|sqlx-mysql)"$' Cargo.lock` | 0 matches |
| Raw HTML injection ban (`S5 I2`) | `grep -rn "dangerous_inner_html" crates/hesabix-app/src` | 0 matches |
| Blitz renderer ban (`ADR-002`) | `grep -rni "blitz" Cargo.toml crates/hesabix-app/Cargo.toml` (excluding comments) | 0 matches |
| `bcrypt` removal (`ADR-015`) | `grep -rni "bcrypt" Cargo.toml crates/` | 0 code references (comments only noting rejection) |
| `unsafe` / `unwrap` / `expect` ban (`G5`) | `grep -rnE '\bunsafe\s*\{' crates/*/src/` & `'\.(unwrap\|expect)\(' crates/*/src/` | 0 matches |
| `pull_request_target` ban (`S8 I1`) | `grep -rn "pull_request_target" .github/workflows/` | 0 matches |
| Workflow YAML & 40-char SHA pinning (`S8 I1`) | Python `yaml.safe_load` + `^[A-Za-z0-9._/-]+@[0-9a-f]{40}$` | All 3 workflows valid YAML; **every** `uses:` pinned to 40-char SHA |
| License untouched | `git diff LICENSE` | Empty |

### Notable Verified Test Cases (30/30 workspace)
- `hesabix-core` (12): 7 unit + `jalali_parity` (2, 1300–1500 SH round-trip & leap years) + `inventory_costing` (1, FIFO/LIFO/WA + negative block) + `invoice_posting` (1, all 7 invoice kinds) + `ledger_props` (1, 2000 proptest multi-currency invoices).
- `hesabix-proto` (1): `locale_and_sync_dto_roundtrip`.
- `hesabix-db-pg` (1): `rls_and_storage` (live PG16 `NOBYPASSRLS` RLS isolation, `relforcerowsecurity`, deferred `COMMIT` balance trigger, concurrent gap-free codes, idempotency, embedded `_hesabix_migrations` runner).
- `hesabix-auth` (5): 4 unit (pure Argon2id + rejects `$2b$`, EdDSA 3.0 + `alg:none`/unknown `kid`, DNS-pinning SSRF blocklist, trusted proxy XFF + token bucket) + `auth_integration` (refresh reuse revokes family, MCP key tenant-pin rejection, expired membership 403, soft-deleted business denial).
- `hesabix-server` (2): `server_e2e` (auth, cross-tenant 403, `SAVEPOINT op_apply` collision quarantine, duplicate idempotency, provisional-code remap, trial balance = 0, `/api/v2/plugins`) + `live_offline_sync` (all new v2 endpoints `/auth/me`, `/businesses`, `/fiscal-years`, `/warehouses`, `/documents?code=OFF-LIVE1-000001`, `/invoices`, `/reports/account-ledger/{id}`, `/openapi.json`, `/auth/logout`, plus **two-device encrypted sync**: Device A → PG16 → fresh Device B SQLCipher vault).
- `hesabix-local-db` (3): `sqlcipher_tests` (AES-256 encryption at rest in `.db`/`.db-wal`, wrong-key rejection, secure wipe, ZWNJ-folded Persian FTS5 search, `PassphraseKeyProvider` salt-only storage + wrong-passphrase rejection + `FailClosedAndroidKeyProvider`).
- `hesabix-sync` (2): `backoff_is_bounded_at_five_minutes` + `offline_sync_e2e`.
- `hesabix-app` (2): `url_filename_and_csv_hardening` + `core_flows` (offline POS, Persian digits, logout unsynced guard, Argon2id PIN lock, offline product creation, manual journal balance validation, CSV formula neutralization, source `AndroidManifest.xml` checks).
- `hesabix-plugin-sdk` (2): classification gate + sandbox policy unit tests.

## Surface Verdicts (`S1`–`S8`)

| Surface | Verdict | Rationale & Residual Notes |
|---|---|---|
| `S1` Authentication, Sessions & API/MCP Keys | **PASS** | Pure Argon2id, EdDSA (`ed25519-dalek 3.0`), refresh-token family revocation + `/auth/logout`, MCP key tenant pinning verified on live PG16. |
| `S2` Multi-Tenant REST API v2 & Firewall | **PASS** | `TenantTx` transaction-local `app.current_business_id`, `FORCE ROW LEVEL SECURITY`, `NOBYPASSRLS` role, deferred balance trigger, trusted-proxy XFF rate limiter, OpenAPI 3.1 live & dumped. |
| `S3` Offline Sync Protocol & Conflict Engine | **PASS** | `SAVEPOINT op_apply` collision quarantine, atomic idempotency, HLC skew clamp, Tier 2 append-only docs, provisional-to-canonical remap, and **two-device** live TCP sync verified. |
| `S4` Local Encrypted Storage & OS Keystore | **PASS** (SQLCipher + `PassphraseKeyProvider` + `OsKeyringProvider` compile) / **needs_validation** (live desktop/mobile keystore daemons) | `PRAGMA key` statement #1, zero plaintext leak, salt-only passphrase derivation, `OsKeyringProvider` (`keyring 3.6`, Secret Service / Windows Credential Manager) implemented fail-closed. Live daemon/Android Keystore JNI binding requires target device validation. |
| `S5` Client UI / WebView / Deep Links | **PASS** (source/clippy) / **needs_validation** (merged APK/GUI) | Interactive Dioxus 0.7 Wry/WebView UI wired to live `LocalVault`, PIN lock, FTS5 forms, POS, Journal validator, safe CSV export, live `trigger_sync`, and Conflict Drawer. Zero raw HTML injection, zero Blitz. Runtime WebView IME/BiDi rendering & merged APK manifest require target devices/CI. |
| `S6` Outbound Egress, Integrations & Webhooks | **PASS** | Connect-time `PinnedPublicResolver`, redirect policy, classification gate, and sandbox policy unit-tested. Live Wave 3–6 plugin adapters are post-pre-beta. |
| `S7` Legacy Database Migration CLI | **RETIRED** | Retired per `ADR-015` (greenfield implementation; zero `hesabix-migrate` or `bcrypt`). |
| `S8` Build, Dependencies & GitHub Actions | **PASS** (local `deny`/`audit`/YAML) / **needs_validation** (GitHub Actions runtime) | `cargo deny check` and `cargo audit` (0 vulnerabilities) both exit 0 locally; all workflows YAML-valid & 40-char SHA pinned with `libdbus-1-dev` added. Live CI execution on Linux/Windows/Android NDK r27 (16 KB `readelf -l`, merged APK manifest, signing, `release` environment approvals) pending push/tag. |

## Global Invariant Verdicts (`G1`–`G8`)

| Invariant | Verdict | Evidence |
|---|---|---|
| `G1` Exact base-10 math (no floats / `REAL`) | **PASS** | Zero `f32`/`f64` in financial/app crates, zero SQLite `REAL` columns, 2000 proptest multi-currency invoices passed. |
| `G2` Zero cross-tenant access (`TenantContext` + RLS) | **PASS** | Verified on live PG16 `NOBYPASSRLS` (`rls_and_storage`, `auth_integration`, `server_e2e`, `live_offline_sync`). |
| `G3` Zero plaintext local accounting storage | **PASS** | Bundled SQLCipher 4.21 (SQLite `3.54.1`) byte scans across `.db`/`.db-wal`, salt-only `PassphraseKeyProvider`, fail-closed `OsKeyringProvider` & `FailClosedAndroidKeyProvider`. |
| `G4` Balanced, idempotent, non-LWW postings | **PASS** | Deferred PG balance trigger + `validate_balanced_document` + `sync_idempotency` + append-only sync + `/api/v2/invoices` posting engine verified. |
| `G5` No `unwrap`/`expect`/`panic` or `unsafe` | **PASS** | Workspace lints enforced, all 3 Clippy checks `-D warnings` passed, 0 `unsafe` blocks and 0 `unwrap()`/`expect()` in `crates/*/src/`. |
| `G6` Zero secrets/PII in logs or errors | **PASS** | `VaultDek` redacts `Debug`, `secrecy` wraps secrets, `PassphraseKeyProvider` zeroizes cache on `lock_all` and `Drop`, error envelopes omit internals. |
| `G7` Connect-time DNS-pinning egress guard | **PASS** | `PinnedPublicResolver` unit tests cover loopback, RFC1918, CGNAT, metadata, IPv4-mapped IPv6, and mixed DNS. |
| `G8` Reproducible, SHA-pinned, attested CI/CD | **PASS** (local gates) / **needs_validation** (CI run) | `cargo deny check` + `cargo audit` (0 vulns) + release build (`7.5M`) + YAML/SHA pinning verified locally; first live GitHub Actions release tag run pending push. |
