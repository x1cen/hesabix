# Threat model: Hesabix v2 (Pure Rust Rewrite of Arc)
<!-- threat-model-format: 1 -->

## System
Hesabix v2 is a greenfield multi-tenant accounting platform rewritten in 100% pure Rust from `hesabix/arc`. It ships as (1) a self-hosted or SaaS Axum 0.8 + PostgreSQL 16 API and sync server (`hesabix-server`), and (2) an offline-first Dioxus 0.7 (Wry/WebView) client for Android, Windows, and Linux backed by an encrypted SQLCipher local database (`hesabix-app`, `hesabix-local-db`, `hesabix-sync`). Legacy migration (`hesabix-migrate`) and `bcrypt` compatibility are retired per `ADR-015`. Operators run `hesabix-server` behind TLS termination with a non-superuser PostgreSQL role (`hesabix_app`, `NOBYPASSRLS`). Tests, benchmarks, and `plans/` do not ship in release artifacts.

## Principals
- P1 Unauthenticated internet caller: Anyone able to reach `/api/v2/*` over HTTPS before login. Controls: HTTP method, path, headers, query parameters, JSON bodies, client IP (potentially spoofed via proxy headers). Trusted for: nothing; may call only public health, auth, and rate-limited registration/login endpoints.
- P2 Authenticated tenant user (Business A): A logged-in user holding a valid Ed25519 JWT, refresh token, or personal/MCP API key, potentially with restricted `BusinessPermission` flags or an expired `membership_expires_at`. Controls: request payloads, `X-Business-ID`, pagination cursors, idempotency keys, sync operations, file uploads. Trusted for: authorized operations strictly inside businesses where they have active membership (`join == true`) and the required permission flag.
- P3 Compromised or offline-manipulated client device: An attacker with a stolen laptop/phone (offline ciphertext access) or a malicious authenticated user tampering with local clock, local SQLite rows, or queued outbox JSON before pushing to `/api/v2/sync/push`. Controls: device wall clock, HLC fields, provisional codes, outbox operation payloads, replay timing, SQLCipher file contents at rest. Trusted for: nothing beyond valid server-verified credentials.
- P4 Local OS peer or co-installed Android app: Another unprivileged OS user on Linux/Windows or another installed Android app sharing the device. Controls: deep links/intents, URL schemes, local filesystem paths outside app-private dirs, IPC channels, clipboard/drag-and-drop content, untrusted files opened by the app. Trusted for: nothing.
- P5 External integration endpoint: Remote webhook targets, tax providers (Moadian/Motamed ASA/Fanava), FX providers, FTP/SFTP backup hosts, payment gateways, or AI/MCP endpoints configured by tenants or admins. Controls: DNS records (including DNS rebinding), HTTP redirects, response status/size/content, TLS certificates. Trusted for: nothing inside the server's internal network or credentials.
- P6 External contributor / dependency supply chain: Pull request authors, upstream crates on `crates.io`, C dependencies (`sqlcipher-src`, `openssl-src`), and third-party GitHub Actions. Controls: PR source changes, Cargo dependency updates, build scripts, workflow inputs (branch names, commit messages, PR titles). Trusted for: nothing until reviewed, pinned, and built in isolated non-privileged CI.
- P7 System administrator / operator: Trusted operator managing PostgreSQL, TLS, signing environments, firewall rules, and Wave 6 admin endpoints. Controls: environment variables, config files, admin APIs, legacy migration execution. Trusted for: system availability and key custody; actions must remain audit-logged.

## Assets
- A1 Multi-tenant financial ledgers and double-entry integrity (journal documents, invoices, balances, fiscal years, audit logs).
- A2 User credentials, password hashes (pure Argon2id), Ed25519 signing keys, rotating refresh tokens, and personal/MCP API keys.
- A3 Local offline SQLCipher database files, WAL/SHM journals, cached PII, and OS keystore-wrapped DEKs on Android, Windows, and Linux.
- A4 Business PII, customer/supplier contact details, national/economic IDs, bank account/Sheba/card numbers, and Sayad check IDs.
- A5 Classified Office Automation documents and attachments (Wave 4+, strict visibility isolation across exports, search, emails, and AI/MCP).
- A6 Inventory balances, COGS valuation (FIFO/LIFO/WeightedAverage), and gap-free sequential document counters.
- A7 Server internal network, cloud metadata endpoints (`169.254.169.254`), and database credentials reachable via SSRF.
- A8 Release signing keys (Android keystore, Windows Authenticode, Linux GPG), container registry tokens, and published pre-beta release binaries.

## Wanted
- W1 Cross-tenant read, write, list, count, export, or sync delta access across businesses — including via missing RLS binding, expired `membership_expires_at`, soft-deleted `businesses.deleted_at`, stale pooled DB session config, or MCP API keys accepting a caller-supplied `X-Business-ID`. Where: S1, S2, S3, S7. Why: breaks Hesabix's core SaaS confidentiality boundary.
- W2 Ledger corruption, unbalanced journal postings, duplicate invoice posting on retry, closed-fiscal-year posting, negative-inventory bypass, or tampered HLC/provisional code collision via `/api/v2/sync/push` or REST endpoints. Where: S2, S3. Why: destroys legal financial correctness and audit integrity.
- W3 Local SQLCipher key disclosure, accidental plaintext SQLite/WAL/temp-file fallback, Android Auto Backup leakage, or stale user/business data surviving logout or forced membership revocation. Where: S4, S5. Why: exposes offline accounting databases and PII on lost or shared devices.
- W4 Authentication bypass, weak password hashing, refresh-token reuse without family revocation, forged JWT, or privilege escalation inside `BusinessPermission` normalization. Where: S1, S2. Why: grants unauthorized access to tenant accounting records.
- W5 WebView origin-to-bridge escalation, XSS via unsanitized accounting notes/HTML/Markdown, exported Android component/deep-link state mutation, or path traversal in PDF/export/attachment handling on Android, Windows, and Linux. Where: S5. Why: turns untrusted documents or external links into local data theft or account takeover.
- W6 SSRF or DNS-rebinding bypass in outbound webhooks, FX rate sync, FTP/SFTP backups, payment callbacks, or tax integrations reaching private/loopback/CGNAT/link-local/metadata IPs. Where: S6. Why: compromises server host credentials and internal services.
- W7 Classified document, filename, or attachment disclosure through lists, search indexes, exports, emails, sync deltas, or AI/MCP endpoints (Wave 4+). Where: S2, S3, S6. Why: violates explicit confidentiality guarantees carried over from `hesabix/arc`.
- W8 CI/CD secret exfiltration, workflow expression injection, unpinned GitHub Action hijack, or unsigned/unverified pre-beta release artifact tampering. Where: S8. Why: compromises every user installing pre-beta server or client binaries.

## Not wanted
- N1 An attacker who already holds root/SYSTEM/unlocked-OS control over the active user session reading decrypted data from live RAM.
  Reason: local OS compromise defeats any client-side app encryption. Source: `ADR-006`.
- N2 Denial of service requiring an authenticated system administrator (`P7`) or intentional misconfiguration of firewall/rate-limit rules by the operator.
  Reason: trusted operator boundary. Source: `ADR-009`.
- N3 Test fixtures, synthetic benchmark harnesses, migration dry-run sample files, or documentation under `plans/` and `rust/`.
  Reason: do not ship in production binaries or container images. Source: `ADR-001`.
- N4 Micro-timing differences on non-secret public endpoints (e.g., `/api/v2/health`, static version info).
  Reason: no confidential predicate is disclosed. Source: `cloudflare/security-audit-skill` validation rules.
- N5 Legacy PHP/WordPress/WooCommerce/VB.NET add-ons in upstream `hesabix/arc/extraScripts/`.
  Reason: explicitly out of scope for Hesabix v2. Source: `rust/MAP.md`.

## Validation
- V1 Every finding must trace a concrete principal (`P1`–`P7`), entry point, violated invariant (`I*` or `G*`), and realistic impact on an asset (`A1`–`A8`).
- V2 Confirm multi-tenant and accounting invariants with automated Rust tests: `cargo test --workspace` (including two-tenant PostgreSQL RLS isolation tests in `hesabix-db-pg`, double-entry/FX/Jalali parity tests in `hesabix-core`, and idempotency/conflict/clock-skew replay tests in `hesabix-sync`).
- V3 Confirm static hygiene and dependency safety: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check`, and `cargo audit`.
- V4 Confirm packaging/device controls not observable in source alone (merged `AndroidManifest.xml`, `allowBackup="false"`, 16KB ELF alignment via `llvm-readelf -l`, GitHub branch/tag protection rules, `release` environment approvals) remain marked `needs_validation` until verified on CI artifacts in Plans `010` and `011`.

## Surfaces
### S1 Authentication, Sessions & API/MCP Keys
- paths: `crates/hesabix-auth/**`, `crates/hesabix-server/src/routes/auth*`, `crates/hesabix-server/src/routes/users*`
- reached by: P1, P2, P3
- input: credentials (email/mobile + password), OTP codes, Ed25519 bearer JWTs, refresh tokens, `ak_live_`/`ak_mcp_` API keys, `X-Business-ID` header.
- invariants:
  - I1 Passwords are hashed and verified strictly with Argon2id (rejecting legacy `$2a$`/`$2b$`/`$2y$` bcrypt hashes per `ADR-015`). Enforced: `crates/hesabix-auth/src/password.rs`.
  - I2 Access tokens verified strictly with pinned Ed25519 public key (`kid` lookup, `alg = EdDSA` only, reject `none`/HS256); refresh tokens stored SHA-256 hashed, rotated per use, bound to `device_id`, and reuse revokes the full token family. Enforced: `crates/hesabix-auth/src/jwt.rs`, `crates/hesabix-auth/src/session.rs`.
  - I3 API/MCP keys stored hashed only and compared in constant time (`subtle`); keys with `key_type == "mcp"` stay strictly pinned to `api_keys.business_id` and reject any mismatched `X-Business-ID`. Enforced: `crates/hesabix-auth/src/api_key.rs`, `crates/hesabix-auth/src/tenant.rs` `TenantContext`.
  - I4 `TenantContext` rejects soft-deleted businesses (`deleted_at IS NOT NULL`), missing `join == true`, and expired `membership_expires_at <= now_utc()`. Enforced: `crates/hesabix-auth/src/tenant.rs` `resolve_tenant_context`.
- sinks: session/token issuance, password verification/reset, database auth tables, RBAC context extraction.

### S2 Multi-Tenant REST API v2 & Firewall
- paths: `crates/hesabix-server/**`, `crates/hesabix-db-pg/**`
- reached by: P1, P2
- input: HTTP headers (`Authorization`, `X-Business-ID`, `Idempotency-Key`, `Accept-Language`), JSON bodies, pagination/filter query parameters.
- invariants:
  - I1 Every tenant-owned PostgreSQL table has `ENABLE ROW LEVEL SECURITY` + `FORCE ROW LEVEL SECURITY` scoped to `current_setting('app.current_business_id', true)::uuid`, accessed strictly via `NOBYPASSRLS` role `hesabix_app`. Enforced: `crates/hesabix-db-pg/migrations/**`.
  - I2 Every tenant query runs inside a transaction that sets `set_config('app.current_business_id', $1, true)` (transaction-local, never session-scoped) before querying. Enforced: `crates/hesabix-db-pg/src/tenant_tx.rs` `TenantTx::begin`.
  - I3 Dynamic filters/sort fields use explicit static allowlists mapped to parameterized SQLx queries; zero string-interpolated SQL. Enforced: `crates/hesabix-db-pg/src/query_builder.rs`.
  - I4 Trusted client IP resolution reads `X-Forwarded-For` only from configured reverse-proxy CIDRs before applying firewall deny rules and rate-limit buckets. Enforced: `crates/hesabix-server/src/middleware/firewall.rs`.
  - I5 Every posted accounting document satisfies `SUM(debit) == SUM(credit)` in document and base currency inside the DB transaction. Enforced: `crates/hesabix-core/src/ledger.rs` `validate_balanced_document` + PostgreSQL trigger/constraint.
- sinks: PostgreSQL reads/writes, document numbering counters, audit logs, report/CSV/PDF exports.

### S3 Offline Sync Protocol & Conflict Engine
- paths: `crates/hesabix-sync/**`, `crates/hesabix-server/src/routes/sync*`, `crates/hesabix-proto/src/sync*`
- reached by: P2, P3
- input: batched `OutboxOp` arrays (`op_id`, `idempotency_key`, `hlc`, `base_version`, `depends_on_op_id`, `payload_json`), `provisional_code`, pull cursor `after_seq`.
- invariants:
  - I1 `sync_idempotency (business_id, idempotency_key)` checked and inserted inside the same PostgreSQL transaction as entity writes so retries never duplicate postings. Enforced: `crates/hesabix-server/src/routes/sync.rs` `handle_push`.
  - I2 Tier 2 financial/inventory documents are never overwritten via LWW; posted documents are immutable and validated server-side against current RBAC, open fiscal year, double-entry balance, and inventory policy. Enforced: `crates/hesabix-sync/src/server_apply.rs`.
  - I3 Client HLC physical timestamp is clamped to `server_utc + 5 minutes`; pull ordering uses strictly monotonic server-assigned `server_seq` inside `sync_changelog`. Enforced: `crates/hesabix-core/src/hlc.rs`, `crates/hesabix-db-pg/src/sync_changelog.rs`.
  - I4 Failed/rejected ops are never silently dropped; they are preserved in `sync_conflicts` with structured `ConflictReason` and remain exportable/reviewable. Enforced: `crates/hesabix-sync/src/conflicts.rs`.
  - I5 Provisional offline codes (`OFF-<device_short>-<seq>`) never overwrite server canonical `code` sequences; canonical codes are assigned exclusively by row-locked `document_number_counters` and recorded in `document_code_mappings`. Enforced: `crates/hesabix-db-pg/src/numbering.rs`.
- sinks: server ledger/inventory tables, `sync_changelog`, `document_number_counters`, client SQLCipher mirror and `sync_conflicts`.

### S4 Local Encrypted Storage & OS Keystore
- paths: `crates/hesabix-local-db/**`
- reached by: P3, P4
- input: local DB path, OS keystore responses, headless Linux passphrase input, SQL query parameters, local migration scripts.
- invariants:
  - I1 `PRAGMA key = "x'<hex>'";` is statement #1 on every opened SQLCipher connection (before `journal_mode = WAL`), followed immediately by `SELECT count(*) FROM sqlite_master;`, `secure_delete = ON`, and `temp_store = MEMORY`. Enforced: `crates/hesabix-local-db/src/pool.rs` `init_cipher_conn`.
  - I2 Zero plaintext fallback: if OS keystore access or passphrase unlock fails, opening fails closed with a typed error — never creates an unencrypted SQLite DB or stores raw DEKs beside the DB file. Enforced: `crates/hesabix-local-db/src/key_store.rs`.
  - I3 Isolated DB file per `(user_id, business_id)` with restrictive filesystem permissions (`0700` directory / `0600` files on Unix; app-private `noBackupFilesDir` on Android; `%LOCALAPPDATA%` on Windows). Enforced: `crates/hesabix-local-db/src/paths.rs`.
  - I4 Logout, password reset, or server membership revocation removes session tokens, deletes the DEK from the OS keystore, and securely removes `.db`, `.db-wal`, and `.db-shm` files. Enforced: `crates/hesabix-local-db/src/wipe.rs` `wipe_business_vault`.
- sinks: encrypted SQLite files, WAL/SHM journals, OS Keystore / DPAPI / Secret Service.

### S5 Desktop & Mobile Client UI / WebView / Deep Links
- paths: `crates/hesabix-app/**`
- reached by: P3, P4, P5 (via rendered server data/notes/exports)
- input: user form input, Persian/Arabic numerals, server-synced text fields (notes, descriptions, names), deep links/intents, opened/imported files, print/PDF output.
- invariants:
  - I1 WebView renderer uses bundled packaged origin only; remote/external URLs open in the OS browser via validated `https://` allowlist and never gain access to app state or Rust callbacks. Enforced: `crates/hesabix-app/src/platform/webview.rs`.
  - I2 Untrusted text (customer notes, invoice descriptions, synced errors) renders strictly as escaped RSX text nodes; zero raw `dangerous_inner_html` without an allowlist HTML sanitizer. Enforced: `crates/hesabix-app/src/components/**`.
  - I3 Android manifest sets `android:allowBackup="false"`, excludes vault paths from data extraction rules, and marks internal activities/providers/receivers `android:exported="false"` unless strictly required (with validated intent filters). Enforced: `crates/hesabix-app/android/` (Plan 007/010; `needs_validation` on merged APK manifest).
  - I4 All local file export/import/PDF save paths canonicalize user-selected destinations and sanitize filenames against path traversal (`..`, path separators, Windows reserved names) and CSV formula injection (`=`, `+`, `-`, `@` prefix handling on spreadsheet exports). Enforced: `crates/hesabix-app/src/export.rs`.
  - I5 Optional local PIN/biometric screen lock gates foreground access to cached accounting data after inactivity timeout. Enforced: `crates/hesabix-app/src/lock.rs`.
- sinks: system WebView DOM, OS filesystem exports, printer/PDF viewer, Android intents/deep links.

### S6 Outbound Egress, Integrations & Webhooks
- paths: `crates/hesabix-auth/src/egress*`, `crates/hesabix-plugin-sdk/**`, `crates/hesabix-plugins/**`
- reached by: P2, P5, P7
- input: tenant- or admin-configured webhook URLs, FX feed URLs, FTP/SFTP hosts, external HTTP responses, uploaded/downloaded files.
- invariants:
  - I1 All outbound HTTP connections to configurable hosts use the custom DNS-pinning `reqwest::dns::Resolve` validating every resolved IP against loopback, RFC1918, link-local, unique-local IPv6 (`fc00::/7`), IPv4-mapped IPv6 (`::ffff:0:0/96`), multicast, reserved, CGNAT (`100.64.0.0/10`), `0.0.0.0`, `::`, and `169.254.169.254` at **connect time** (preventing DNS rebinding TOCTOU). Enforced: `crates/hesabix-auth/src/egress.rs` `PinnedPublicResolver`.
  - I2 HTTP redirects are disabled by default (or capped and re-validated through `PinnedPublicResolver`); response bodies are bounded in bytes and timeout. Enforced: `crates/hesabix-auth/src/egress.rs` `build_safe_client`.
  - I3 Dynamic tenant scripts (Wave 5 HScript replacement) run solely inside a fuel- and memory-capped Wasmtime sandbox with zero host FS/network capabilities. Enforced: `crates/hesabix-plugin-sdk/src/sandbox.rs`.
  - I4 Classified records (`classification_level != public`) are stripped before outbound email, webhook, export, or AI/MCP tool calls (Wave 4+). Enforced: `crates/hesabix-plugin-sdk/src/classification.rs`.
- sinks: outbound TCP/TLS sockets, webhook dispatchers, backup uploads, AI/MCP provider calls.

### S7 Legacy Database Migration CLI (RETIRED per ADR-015)
- paths: `retired/no-legacy-migrate/**`
- reached by: none
- input: none (greenfield v2 implementation does not ship `hesabix-migrate`, `legacy_id_map`, or legacy `bcrypt` compatibility).
- invariants:
  - I1 Surface retired; revisit only if a future ADR introduces a legacy import CLI. Enforced: `rust/DECISIONS.md` `ADR-015`.
- sinks: none.

### S8 Build, Dependencies & GitHub Actions Release Pipeline
- paths: `.github/workflows/**`, `Cargo.toml`, `Cargo.lock`, `deny.toml`, `rust-toolchain.toml`
- reached by: P6, P7
- input: PR diffs, dependency updates, tag refs, matrix outputs, release secrets.
- invariants:
  - I1 All third-party GitHub Actions pinned to full 40-char commit SHAs; zero `pull_request_target` running untrusted fork code; untrusted workflow inputs passed via `env:`, never raw `${{ ... }}` interpolation in `run:`. Enforced: `.github/workflows/*.yml`, `zizmor`/`actionlint` check.
  - I2 Per-job minimal `permissions:` (`contents: read` default); release signing secrets restricted to protected `release` environment triggered only by protected `v*-beta.*` / `v*-rc.*` tags or manual maintainer dispatch. Enforced: `.github/workflows/release-prebeta.yml`.
  - I3 Dependency sources restricted to `crates.io` via `deny.toml`; `cargo-audit` + `cargo-deny check` block known critical/high advisories (including `libsqlite3-sys`/`sqlcipher-src` and `openssl-src`). Enforced: `deny.toml`, `.github/workflows/security-audit.yml`.
  - I4 Every pre-beta release publishes `SHA256SUMS.txt`, CycloneDX SBOM, and GitHub Artifact Attestations (`actions/attest-build-provenance`) anchored outside the release tarball. Enforced: `.github/workflows/release-prebeta.yml`.
- sinks: GHCR container images, GitHub Release downloads, signing keys, Android APK/AAB, Windows MSI/EXE, Linux AppImage/DEB.

## Global invariants
- G1 No floating-point (`f32`/`f64`/SQLite `REAL`) anywhere in financial, inventory, tax, or FX math; exact `rust_decimal::Decimal` + `NUMERIC` / normalized decimal `TEXT` everywhere. Enforced: `crates/hesabix-core/src/money.rs`, code review & CI tests.
- G2 Zero cross-tenant data access without verified `TenantContext` + PostgreSQL RLS (`NOBYPASSRLS`) transaction-local `app.current_business_id`. Enforced: `hesabix-auth`, `hesabix-db-pg`.
- G3 Zero plaintext persistence of accounting data on client devices (`PRAGMA key` statement #1 on every SQLCipher connection; zero silent fallback). Enforced: `hesabix-local-db`.
- G4 Every financial/inventory posting is double-entry balanced, idempotent, fiscal-year-checked, and never overwritten by LWW. Enforced: `hesabix-core`, `hesabix-sync`, `hesabix-db-pg`.
- G5 No `unwrap()`/`expect()`/`panic!` on fallible library paths (`unwrap_used = "deny"`) and no `unsafe` without `// SAFETY:` proof (`unsafe_code = "deny"`). Enforced: workspace `Cargo.toml` lints.
- G6 Zero secrets, tokens, DEKs, raw card/Sheba numbers, national IDs, or classified bodies in logs, error payloads, or crash dumps. Enforced: `secrecy` / redacted `Debug` impls / tracing audit.
- G7 Connect-time DNS-pinning egress enforcement on all configurable outbound HTTP clients. Enforced: `crates/hesabix-auth/src/egress.rs`.
- G8 Reproducible, SHA-pinned, attested CI/CD release pipeline with `cargo-audit` and `cargo-deny` gates. Enforced: `.github/workflows/*.yml`, `deny.toml`.
