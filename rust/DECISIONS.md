# Architecture Decision Records — Hesabix v2 (Pure Rust Rewrite of Arc)

This file is the single source of truth for architectural decisions governing the pure-Rust rewrite of [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc) in `/root/hesabix`. Following the `rust-anything` whole-app methodology, ADRs are numbered sequentially, never renumbered, and amended only by adding a new ADR that supersedes the old one.

- Decisions confirmed directly by the user are marked `accepted (2026-12-18)`.
- Technical sub-choices requiring owner sign-off before Plan 001 begins are marked `proposed (2026-12-18)`.

---

## ADR-001: Greenfield Pure Rust Workspace & Rewrite Scope
Status: accepted (2026-12-18)
Context: Upstream `hesabix/arc` (~513 MB) comprises `hesabixAPI` (~23.1 MB Python, FastAPI, SQLAlchemy 2, Alembic, PostgreSQL, Redis/RQ, 173 `include_router` mounts in `hesabixAPI/app/main.py`, 159 model files in `hesabixAPI/adapters/db/models`, 115 API modules in `hesabixAPI/adapters/api/v1`, and 248 Alembic migrations), `hesabixUI/hesabix_ui` (~34.6 MB Dart/Flutter 3.47.2, 182 services, 66 models, online-only with `dio` and `connectivity_plus` and no local SQLite database), `ion/` (a smaller separate Flutter chat/workspace app), and `extraScripts/` (PHP/JS/VB.NET WordPress/chat/telephony add-ons). Attempting a big-bang port of all 173 routers and 159 models in one pass delays delivery and obscures accounting invariants.
Decision: Build a 100% pure-Rust Cargo workspace under `crates/` with a strict phased wave plan:
- **Pre-Beta (Waves 0–2)**: Foundation crates (`hesabix-core`, `hesabix-proto`, `hesabix-auth`, `hesabix-db-pg`), Core Accounting Axum server (`hesabix-server`), Encrypted Offline Storage & Sync (`hesabix-local-db`, `hesabix-sync`), Pure-Rust Core Accounting UI for Android/Windows/Linux (`hesabix-app`), Legacy PostgreSQL Migrator (`hesabix-migrate`), and cross-platform GitHub Actions pre-beta releases (`v0.1.0-beta.N`).
- **Post-Pre-Beta (Waves 3–6)**: Modular plugin crates via `hesabix-plugin-sdk` covering Tax/Moadian, CRM, Distribution, Payroll, Fixed Assets, Advanced Production/BOM, Office Automation, Workflows, AI/MCP/Voice, Support, and Admin operations.
- **This phase**: Deliver architecture, research memos, `THREAT-MODEL.md`, and self-contained `plans/` BEFORE writing Rust code.
Consequences: Rules in a clean, maintainable Cargo workspace and rapid pre-beta validation of core accounting + offline sync; rules out maintaining FastAPI strangler-fig proxy fallbacks or legacy Flutter UI bridges during pre-beta.

## ADR-002: Cross-Platform 100% Pure Rust UI Framework — Dioxus 0.7 (Wry/WebView)
Status: accepted (2026-12-18)
Context: The user requires a 100% pure-Rust UI built from scratch targeting **Android, Windows, and Linux** with full Persian (Farsi) RTL, Arabic/Persian glyph shaping, mixed BiDi text (Persian labels with English codes/numbers), and direct access to an in-process encrypted SQLite/SQLCipher database. Three primary Rust options were evaluated (see [research/ui-framework.md](research/ui-framework.md)):

| Criterion | Dioxus 0.7 (Wry/WebView) | Tauri v2 + Leptos/WASM | Slint |
|---|---|---|---|
| Language | 100% Rust RSX (`dx`) | Rust backend + WASM/JS frontend | Rust + `.slint` DSL |
| Windows | WebView2 (Chromium) | WebView2 (Chromium) | Native Win32/Skia/FemtoVG |
| Linux | WebKitGTK 4.1 | WebKitGTK 4.1 | Native Wayland/X11 |
| Android | System WebView (Chromium) | System WebView (Chromium) | Native Android backend |
| Persian RTL / BiDi | Production-ready (`dir="rtl"`, CSS logical props, full Chromium/WebKit HarfBuzz shaping) | Production-ready (HTML/CSS) | Partial auto-mirroring; requires manual `is-rtl` bindings and extra Android IME testing |
| Local DB Access | Direct in-process Rust calls to `hesabix-local-db` (no IPC JSON bridge) | IPC boundary (`tauri::command`) required between UI and backend | Direct in-process Rust calls |
| Bundler / CI | Unified `dx bundle` (`ubuntu-22.04`, `windows-latest`, Android) | `tauri-action` + `tauri android build` | Custom Gradle/packaging |

Decision: Adopt **Dioxus 0.7** configured strictly with the **Wry/System WebView renderer** (WebView2 on Windows, WebKitGTK 4.1 on Linux, Android System WebView on Android). Do **not** enable the experimental WGPU/Blitz renderer for pre-beta because complex Arabic/Persian glyph shaping and BiDi layout are not yet mature enough for accounting forms. Use CSS logical properties (`margin-inline-start`, `border-inline-end`), `dir="rtl"` for `fa` and `dir="ltr"` for `en`, and bundled `Vazirmatn` and `YekanBakhFaNum` TTF fonts.
Consequences: Single-language Rust UI + domain + sync engine in one process with mature RTL rendering; requires WebKitGTK 4.1 on Linux and WebView2 on Windows, and requires keeping WebView origins/navigation locked down (`THREAT-MODEL.md` surface `S5`). Swap trigger: if `dx bundle --platform android` fails to stabilize with `rusqlite` SQLCipher in Plan 007/010, fall back to Tauri v2 with Leptos/Dioxus-Web WASM frontend in a superseding ADR without changing `hesabix-core`, `hesabix-local-db`, or `hesabix-sync`.

## ADR-003: Greenfield `/api/v2/*` REST & Sync API Design
Status: accepted (2026-12-18)
Context: Upstream `hesabixAPI` exposes 173 FastAPI routers under `/api/v1` with integer IDs, mixed legacy JSON shapes (e.g., `business_permissions` stored as dicts, lists of pairs, or lists of dicts), and no delta-sync protocol. Preserving v1 wire compatibility would force the Rust rewrite to carry legacy bugs and block clean offline-first contracts.
Decision: Design a greenfield `/api/v2/*` REST + Sync HTTP/JSON API (with SSE/WebSocket invalidation hints for real-time refresh) using:
- Uniform response envelopes (`ApiSuccess<T>` / `ApiError { error_code, message_key, message, details, request_id }`).
- Typed `Idempotency-Key` header support on all state-mutating financial endpoints and batched `/api/v2/sync/push` + cursor-paginated `/api/v2/sync/pull`.
- Canonical camelCase or snake_case decision: **snake_case** JSON fields matching Rust structs and SQL columns uniformly (no translation mismatch across server, sync outbox, and migrator).
- Explicit `decimal` string encoding (e.g. `"1250000.50"`, never JSON floats) for all monetary amounts, quantities, and exchange rates to eliminate IEEE-754 rounding in WebView/JSON parsers.
- Generated OpenAPI 3.1 schema exported from `hesabix-server` (`utoipa`) for contract testing and documentation.
Consequences: Clean, unambiguous, loss-free offline/online wire protocol; legacy `hesabixUI` Flutter clients cannot talk directly to `/api/v2/*` (intentional; `hesabix-app` replaces them).

## ADR-004: Primary Keys (`UUIDv7`) & Distributed Ordering (`HLC`)
Status: accepted (2026-12-18)
Context: Auto-incrementing integer primary keys (`id: Integer`) prevent safe offline record creation across multiple disconnected devices (Android phones, Windows POS terminals, Linux desktops) because two offline clients allocate colliding IDs. Pure wall-clock timestamps (`DateTime.utcnow()`) drift across devices and break causal ordering during sync merges.
Decision:
- Use **UUIDv7** (`uuid` crate with `v7` feature, RFC 9562) as the primary key type for every entity table across PostgreSQL v2 and local SQLCipher SQLite, wrapped in strongly typed Rust newtypes (`BusinessId(Uuid)`, `DocumentId(Uuid)`, `PersonId(Uuid)`, etc.) in `hesabix-core`.
- Use **Hybrid Logical Clocks (HLC)** encoded compactly as `(physical_ms: u64, logical: u16, node_id: u64)` (or lexicographically sortable canonical string `"{ms:013}-{logical:05}-{node_hex:016}"` / packed 128-bit representation) for causal ordering and Tier 1 master-data field merges.
- Server-side `sync_changelog` assigns a strictly monotonic per-business `server_seq: i64` inside the database transaction so pull cursors never skip or reorder rows due to client clock skew.
- Server rejects client HLC timestamps drifted beyond a configured skew ceiling (default `+5 minutes` ahead of server UTC) and clamps/re-stamps using server HLC.
Consequences: Zero ID collisions offline, B-tree index locality preserved via time-ordered UUIDv7, deterministic multi-device ordering; requires `legacy_id_map` during migration from integer PKs (`ADR-011`).

## ADR-005: Exact Base-10 Financial Math (`rust_decimal::Decimal`) & Currency Rounding
Status: accepted (2026-12-18)
Context: Upstream SQLAlchemy models define exact fixed-point columns:
- `DocumentLine`: `debit`/`credit` `Numeric(18, 2)`, `quantity` `Numeric(18, 6)`, `exchange_rate` `Numeric(24, 10)` (`1 unit of doc currency = exchange_rate * base currency`), `debit_base`/`credit_base` `Numeric(24, 6)`.
- `InvoiceItemLine`: `quantity` `Numeric(18, 6)`, `ledger_unit_cogs` `Numeric(18, 6)`, `ledger_line_cogs` `Numeric(18, 2)`, `ledger_line_gross_profit` `Numeric(18, 2)`.
- `Currency`: `decimal_places` (`SmallInteger`, e.g., `0` for IRR/Toman, `2` for USD/EUR) and `round_monetary_amounts` (`bool`).
Using `f32`/`f64` introduces silent binary floating-point drift that breaks double-entry zero-sum checks.
Decision:
- Represent all monetary amounts, quantities, exchange rates, discounts, taxes, and COGS with `rust_decimal::Decimal` (28–29 decimal digits, exact base-10 arithmetic) wrapped in domain newtypes (`Money`, `Quantity`, `ExchangeRate`, `BaseMoney`) in `hesabix-core`.
- Forbid `f32`/`f64` anywhere in accounting, inventory, invoice, tax, or FX math (enforced by code review and Clippy/test checks in `RULES.md`).
- Store money in PostgreSQL as `NUMERIC(18,2)` / `NUMERIC(24,6)` / `NUMERIC(24,10)` / `NUMERIC(18,6)` matching upstream precision bounds, and in SQLCipher SQLite as normalized decimal `TEXT` (never SQLite `REAL`) to prevent IEEE-754 conversion.
- Apply currency-specific rounding using `Currency.decimal_places` and explicit `RoundingStrategy::MidpointNearestEven` or `MidpointAwayFromZero` verified via parity test vectors against upstream Python `Decimal` (see [research/jalali-and-fixed-point.md](research/jalali-and-fixed-point.md)).
- Enforce `MC = OFF` zero-friction mode: when a business has only `default_currency_id` (no secondary currency in `business_currencies`), hide FX fields and set `exchange_rate = 1`, `debit_base = debit`, `credit_base = credit`.
Consequences: Exact accounting parity and balanced ledgers across Rust server, SQLCipher client, and JSON wire format; JSON consumers must parse decimal strings rather than numbers.

## ADR-006: Encrypted Local Database — SQLite + SQLCipher
Status: accepted (2026-12-18)
Context: Accounting databases cached on Android phones, Windows laptops, and Linux desktops hold sensitive PII, bank/card/Sheba numbers, national IDs, Sayad check IDs, customer balances, and offline invoice drafts. Plaintext SQLite violates data-at-rest security (`THREAT-MODEL.md` asset `A3`).
Decision:
- Use `rusqlite` with **`bundled-sqlcipher-vendored-openssl`** (256-bit AES-CBC + HMAC-SHA512 per page, SQLCipher 4 defaults) inside `hesabix-local-db`, running in **WAL mode** with `foreign_keys = ON`, `secure_delete = ON`, and `busy_timeout = 5000`.
- **Mandatory per-connection initialization invariant**: `PRAGMA key = "x'<64-hex-chars>'";` MUST be the very first statement executed on every opened connection (including every pooled reader/writer connection via pool initialization hook) BEFORE `PRAGMA journal_mode = WAL;` or any schema query, followed immediately by a sentinel verification query (`SELECT count(*) FROM sqlite_master;`). Never rely on setting `PRAGMA key` once during initial pool creation.
- **OS Keystore key wrapping**: Generate a random 256-bit Data Encryption Key (DEK) per `(user_id, business_id, device_id)` database file; store the wrapped/raw DEK in:
  - Android: Android Keystore-backed encrypted preferences / hardware-backed AES-GCM wrapping key.
  - Windows: Windows DPAPI (`CryptProtectData`) / Credential Manager via `keyring` or native Win32 bindings.
  - Linux: Secret Service / KWallet (`oo7` / `keyring`); on headless/no-keyring Linux desktops, derive a wrapping key from a mandatory local app passphrase using Argon2id (never silently fall back to plaintext or hardcoded keys!).
- **Contingency fallback**: If `bundled-sqlcipher-vendored-openssl` fails Android NDK cross-compilation in CI (Plan 010), evaluate **SQLite3MC** (amalgamation without OpenSSL dependency) in a superseding ADR rather than ever disabling encryption.
- Track upstream RustSec advisories for `libsqlite3-sys` / `sqlcipher-src` (including WAL uninitialized-memory advisories) in CI via `cargo-audit` / `cargo-deny`.
- Store one isolated encrypted DB file per `(user_id, business_id)` so multi-business switching and logout/revocation wiping remove data cleanly without cross-tenant contamination.
Consequences: Strong encryption-at-rest across all three client OSes and zero plaintext DB/WAL leaks; increases binary size and requires careful OpenSSL/NDK cross-compile setup in CI (documented in [research/offline-storage-sqlcipher.md](research/offline-storage-sqlcipher.md)).

## ADR-007: Accounting-Safe Hybrid Offline Sync Protocol
Status: accepted (2026-12-18)
Context: Naive Last-Write-Wins (LWW) sync silently overwrites posted invoices, breaks double-entry balance, destroys sequential document numbering required for tax audits, or allows duplicate postings after dropped HTTP responses. Hesabix requires full offline operation across Android, Windows, and Linux with zero data loss and accounting consistency on reconnect.
Decision: Implement a **two-tier hybrid sync engine** in `hesabix-sync` and `/api/v2/sync/*` (detailed in [research/accounting-sync-engine.md](research/accounting-sync-engine.md)):
- **Transactional Local Outbox**: Every local write commits both the entity projection and an `outbox_ops` row (`op_id: UUIDv7`, `idempotency_key: UUIDv7`, `entity_type`, `entity_id`, `op_kind`, `tier`, `base_version`, `hlc`, `payload_json`, `depends_on_op_id`, `status`) inside a single SQLCipher transaction.
- **Tier 1 — Master Data (`persons`, `person_groups`, `products`, `categories`, `warehouses`, `accounts` metadata, `bank_accounts`, `cash_registers`, `petty_cash`, `price_lists`, UI settings)**: Field-level HLC merge (per-field `(value, hlc)` LWW). Unique-constraint collisions (e.g., two offline users assigning the same `person.code`, `product.code`, `account.code`, or `check.sayad_code`) are **never** silently overwritten; they enter the Conflict Review Queue.
- **Tier 2 — Append-Only Financial & Inventory Documents (`documents`, `document_lines`, `invoices`, `invoice_item_lines`, `warehouse_documents`, `warehouse_document_lines`, `receipts_payments`, `transfers`, `checks`)**:
  - **No LWW overwriting** of posted documents. Corrections occur via reversal/adjustment documents or new draft revisions linked to `base_version`.
  - **Provisional Offline Numbering**: Offline-created documents receive an immutable client display badge `OFF-<device_short>-<local_seq>` stored in `provisional_code` and flagged `sync_state = 'pending_sync'`. When synced, the server atomically assigns the canonical `code` from `document_number_counters` honoring `business_document_numbering_settings` (prefix, Jalali/Gregorian date, padding, reset period), logs the mapping in `document_code_mappings (business_id, document_id, provisional_code, canonical_code)`, and returns it so the client updates local UI references and keeps `provisional_code` searchable forever for printed receipts.
  - **Server-side Re-validation**: On push, the server re-verifies inside a PostgreSQL RLS transaction: (1) idempotency key deduplication (returning prior result on retry), (2) active RBAC & business membership, (3) open fiscal year covering `document_date`, (4) exact double-entry zero-sum balance in document and base currency, (5) negative-inventory policy (`business_inventory_negative_policy`) and COGS recalculation (FIFO/LIFO/WeightedAverage), and (6) `depends_on_op_id` causal ordering.
  - **Conflict Review Queue**: Operations failing server validation (e.g., closed fiscal year, insufficient stock under strict policy, unique-code collision, stale base version on draft edit, or revoked permission) are quarantined in `sync_conflicts` on both server and client with structured `conflict_reason` and user actions (`accept_server`, `rebase_and_resubmit`, `save_as_new_draft`, `discard`). Original user payload is **never** dropped silently.
- **Pull & Auto-Sync**: Cursor-paginated `GET /api/v2/sync/pull?after_seq=<n>&limit=500` driven by server `sync_changelog`, triggered by OS connectivity recovery, app resume, local write debounce (2s), periodic jittered timer (60s), and optional SSE/WebSocket wake hints, with exponential backoff + jitter on transient errors.
Consequences: Guarantees double-entry invariants, legal sequential numbering, idempotent retries, and zero silent data loss across flaky mobile/desktop networks.

## ADR-008: PostgreSQL v2 Storage & Row-Level Security (RLS) Multi-Tenancy
Status: accepted (2026-12-18)
Context: Upstream `hesabixAPI` relies on application-level `.filter(Model.business_id == business_id)` predicates across 159 models. A single omitted filter leaks cross-tenant accounting records. Moreover, upstream lacks table partitioning guidance implemented in code (`docs/DATABASE_SCALABILITY_GUIDE.md` notes growth pressure on `documents`, `activity_logs`, `file_storage`).
Decision:
- Use **PostgreSQL 16+** with **`sqlx 0.8`** (compile-time checked queries / offline `.sqlx/` metadata cache, TLS via `rustls`).
- Enable PostgreSQL **Row-Level Security (`ALTER TABLE ... ENABLE ROW LEVEL SECURITY; FORCE ROW LEVEL SECURITY;`)** on every tenant-owned table with policy `business_id = current_setting('app.current_business_id', true)::uuid`.
- Use a non-superuser application database role (`hesabix_app`, `NOBYPASSRLS`) for all runtime queries. Every tenant-scoped request opens a transaction and executes `SELECT set_config('app.current_business_id', $1, true);` (transaction-local) before running repository queries.
- Use `sync_changelog` (monotonically sequenced per `business_id` via row-locked counter or partitioned sequence table), `sync_idempotency (business_id, idempotency_key)` storing canonical response JSON for safe retries, and `SELECT ... FOR UPDATE` row-locked `document_number_counters` for gap-free canonical numbering.
- Plan declarative monthly/yearly range partitioning on `audit_logs` and `sync_changelog` once row counts warrant it; keep pre-beta schema clean with covering composite indexes `(business_id, fiscal_year_id, document_date)` and `(business_id, server_seq)`.
Consequences: Defense-in-depth tenant isolation enforced by PostgreSQL itself, not only Rust code; requires strict transaction-local `set_config(..., true)` usage so pooled connections never bleed tenant context across requests.

## ADR-009: Authentication, Session Rotation, Pure Argon2id & SSRF-Safe Egress
Status: accepted (2026-12-18)
Context: Hesabix v2 is a pure greenfield implementation (`ADR-015`). It does not need legacy `bcrypt` compatibility or legacy hash migration, allowing a clean, modern security posture from day one while fixing the DNS-rebinding TOCTOU SSRF vulnerability observed in upstream `egress_policy.py`.
Decision:
- **Password hashing**: Hash and verify all passwords exclusively with **Argon2id** (`argon2` crate, OWASP recommended memory/iterations, CSPRNG `OsRng` salt, zero `bcrypt` dependency).
- **Sessions & tokens**: Short-lived **Ed25519 (EdDSA)** JWT access tokens (15 min TTL, `kid` rotation support) paired with opaque CSPRNG **rotating refresh tokens** (30-day TTL, hashed with SHA-256 in DB, bound to `device_id`, reuse detection revokes the entire token family).
- **API & MCP keys**: Prefix `ak_live_` (or `ak_mcp_`), store SHA-256 hash only with constant-time comparison (`subtle`). MCP keys MUST stay pinned to a single `business_id` stored on the key record — never override tenant from `X-Business-ID` or request body.
- **TenantContext extractor**: Every protected Axum handler extracts `TenantContext`, which verifies: (1) non-deleted business (`deleted_at IS NULL`), (2) user is `owner_id` OR holds typed `PermissionSet` with `join == true` AND `membership_expires_at` is `NULL` or `> now_utc()`, (3) required fine-grained permission flag, and (4) sets transaction-local RLS `app.current_business_id`.
- **SSRF-safe outbound egress**: Implement a custom `reqwest::dns::Resolve` implementation in `hesabix-auth` that resolves DNS, validates *every* returned IP against the full blocklist (loopback, RFC1918, link-local, unique-local IPv6 `fc00::/7`, IPv4-mapped IPv6 `::ffff:0:0/96`, multicast, reserved, CGNAT `100.64.0.0/10`, `0.0.0.0`, `::`, cloud metadata `169.254.169.254`), pins the validated socket address directly into the connection (no second DNS lookup!), and disables redirects by default.
- **Native firewall & rate limiter**: Tower layer enforcing dynamic IP/path/method deny rules and per-policy token-bucket rate limits.
Consequences: Zero legacy crypto surface, eliminates DNS-rebinding TOCTOU SSRF flaws, and guarantees revocable multi-device offline sessions.

## ADR-010: Jalali (Shamsi) Calendar, Timezones & Bilingual i18n
Status: accepted (2026-12-18)
Context: Upstream `hesabixAPI/app/core/calendar.py` converts between Gregorian and Jalali (`jdatetime`) calendars with Persian month/weekday names, and `BusinessDocumentNumberingSetting` supports `calendar_type: "gregorian" | "jalali"`. Users enter Persian digits (`۰-۹`), Arabic-Indic digits (`٠-٩`), and mixed RTL/LTR strings.
Decision:
- Store **all timestamps in UTC** (`TIMESTAMPTZ` in Postgres, RFC 3339 UTC `TEXT` in SQLCipher) and **all accounting calendar dates as ISO-8601 Gregorian `DATE`** (`YYYY-MM-DD`, `chrono::NaiveDate`). Never store Jalali strings as primary date keys.
- Provide a dedicated `hesabix-core::calendar` module backed by a vetted Rust Jalali crate (`icu_calendar` or `jalali-calendar` — final crate selection locked in Plan 002 after running leap-year parity tests over years 1300–1500 SH against Python `jdatetime`; see [research/jalali-and-fixed-point.md](research/jalali-and-fixed-point.md)).
- Normalize Persian (`۰-۹`), Arabic-Indic (`٠-٩`), and Arabic letter variants (`ي` -> `ی`, `ك` -> `ک`) at input parsing boundaries before validation, numeric parsing, or FTS search indexing.
- Drive UI/API translations via compile-time-checked key enums (`MessageKey`) backed by embedded `fa` (RTL) and `en` (LTR) Fluent/TOML catalogs — zero untranslated fallback crashes offline.
Consequences: Eliminates timezone/DST and Jalali leap-year corruption in fiscal period checks and document numbering while delivering crisp native Persian UX.

## ADR-011: Legacy Hesabix Arc PostgreSQL Migration Strategy
Status: superseded by ADR-015 (2026-12-18)
Context: Existing deployments of `hesabix/arc` run PostgreSQL databases with up to 159 tables, auto-increment integer PKs, legacy `bcrypt` hashes, polymorphic JSON `business_permissions` (`dict` | `[[k,v],...]` | `[{k:v},...]`), and historical accounting documents across multiple fiscal years.
Decision: Build a standalone CLI crate `hesabix-migrate` that connects read-only to the legacy PostgreSQL database and writes transactionally into PostgreSQL v2:
- Maintains a persistent `legacy_id_map (entity_table, legacy_id, v2_uuid)` table so every foreign key remaps deterministically and migrations are **idempotent and resumable** via checkpoints.
- Preserves original `argon2` and `$2y$`/`$2a$`/`$2b$` `bcrypt` hashes verbatim (`ADR-009`).
- Normalizes `business_permissions` legacy list shapes into strongly typed JSONB permission maps.
- Supports `--dry-run`, `--business-id <legacy_id>` selective migration, and `--verify-only`.
- **Mandatory exit gate**: Computes and compares per `(business_id, fiscal_year_id)` row counts, per-account `SUM(debit)` and `SUM(credit)`, inventory stock quantities per `(warehouse_id, product_id)`, and document balance sums between legacy and v2. Any non-zero discrepancy exits non-zero and prints a structured JSON diff report.
Consequences: Safe, auditable cutover from `hesabix/arc` with cryptographic confidence in ledger preservation.

## ADR-012: Target Platforms, MSRV, Android 16KB Alignment & Performance Budgets
Status: accepted (2026-12-18)
Context: The rewrite targets speed, modern Rust architecture, and Android/Windows/Linux parity. Google Play requires 16KB memory page-size alignment for native Android `.so` libraries (NDK r27+).
Decision:
- **Rust toolchain**: Pin **Rust Edition 2024**, **MSRV `1.88+`** (pinned in `rust-toolchain.toml` to a concrete tested stable release in Plan 001).
- **Target triples**:
  - Server (`hesabix-server`, `hesabix-migrate`): `x86_64-unknown-linux-gnu` (plus `aarch64-unknown-linux-gnu` and optional musl container target).
  - Linux Desktop (`hesabix-app`): `x86_64-unknown-linux-gnu` (built on `ubuntu-22.04` for broad glibc compatibility).
  - Windows Desktop (`hesabix-app`): `x86_64-pc-windows-msvc`.
  - Android (`hesabix-app`): `aarch64-linux-android` (primary) and `armv7-linux-androideabi` (secondary) built with **Android NDK r27+** and 16KB ELF page-size alignment flags verified by `readelf -l` / `zipalign` in CI.
- **Target performance & footprint budgets** (measured in benchmarks in Plans 005, 006, 008, and 010):
  - Core server simple read API p95 latency: `< 15 ms` (local PG); invoice post + double-entry validation p95: `< 35 ms`.
  - Server idle RSS: `< 40 MB` (vs Python FastAPI multi-worker baseline).
  - Desktop cold start to interactive cached dashboard (offline): `< 1.0 s`.
  - Local SQLCipher search across 50,000 products/persons via FTS5: `< 50 ms`.
  - Client offline write latency (commit + outbox append): `< 20 ms`.
Consequences: Clear, measurable performance targets validating the rewrite's engineering goals and Android Play Store compatibility from day one.

## ADR-013: GitHub Actions CI/CD, Pre-Beta Release Packaging & Supply-Chain Hardening
Status: accepted (2026-12-18)
Context: The user requested GitHub Actions for final builds and pre-beta releases across Android, Windows, and Linux. Upstream `.forgejo/workflows/flutter-windows.yml` only covered Windows Flutter builds.
Decision: Implement three GitHub Actions workflows (created in Plans 001 & 010; see [research/ci-release-and-supply-chain.md](research/ci-release-and-supply-chain.md)):
- `ci.yml`: Runs on PRs and `main` — `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (with PostgreSQL 16 service container for RLS tests), `hesabix-app` compile check, and SQLx offline check (`cargo sqlx prepare --check`).
- `security-audit.yml`: Scheduled + PR workflow running `cargo-audit`, `cargo-deny check`, and `zizmor`/actionlint checks on workflow YAML.
- `release-prebeta.yml`: Triggered exclusively on `v*-beta.*` / `v*-rc.*` tags or protected `workflow_dispatch` — matrix builds:
  - `hesabix-server` + `hesabix-migrate` (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, OCI container pushed to GHCR).
  - Linux Desktop (`.AppImage`, `.deb`, `.tar.gz` on `ubuntu-22.04`).
  - Windows Desktop (`.msi`, `.exe` NSIS installer on `windows-latest`).
  - Android (`.apk`, `.aab` signed from GitHub Environment secrets on `ubuntu-latest` with NDK r27+ 16KB check).
  - Generates SHA-256 checksums, CycloneDX SBOM, and GitHub Artifact Attestations (`actions/attest-build-provenance`), publishing a **Pre-release** GitHub Release.
- **Supply-chain controls**: Pin every third-party GitHub Action to a full 40-char commit SHA; minimal per-job `permissions:`; **never** run `pull_request_target` on untrusted fork code; keep signing secrets exclusively in a protected `release` GitHub Environment.
Consequences: Reproducible, attested pre-beta artifacts for server, Windows, Linux, and Android with strong supply-chain guarantees.

## ADR-014: Post-Pre-Beta Modular Plugin Architecture (`hesabix-plugin-sdk`)
Status: accepted (2026-12-18)
Context: Upstream `hesabix/arc` ships ~130 routers beyond Core Accounting: Iranian Tax/Moadian, FX auto-sync/revaluation, Document Studio, CRM, Customer Club, Payroll, Fixed Assets, Advanced Production, Barcode Labels, Distribution, Repair Shop, Procurement, Workflows, Office Automation (with strict confidentiality rules), AI/MCP/Voice, Payment Gateways, Messengers, Support, and Admin Operations.
Decision: Introduce `hesabix-plugin-sdk` defining stable traits (`PluginManifest`, `PluginMigration`, `PluginRouter`, `PluginSyncCodec`, `PluginPermissionCatalog`, `PluginMenuItem`) compiled via Cargo feature flags (static, zero-overhead, type-safe plugin crates inside the workspace). Untrusted dynamic scripts (future HScript replacement) MUST run inside a resource-limited sandbox (e.g., `wasmtime` with fuel + memory caps, no filesystem/network host calls) — never via native `dlopen` or unrestricted eval. Classified Office Automation data MUST carry a mandatory `classification_level` enforced centrally in query predicates, exports, search indexes, and AI/MCP redaction gates.
Consequences: Keeps the pre-beta core fast and minimal while providing a clean, type-safe extension path for Waves 3–6 without sacrificing security isolation.

## ADR-015: Pure Greenfield Implementation (No Legacy Migration)
Status: accepted (2026-12-18)
Context: The owner clarified on 2026-12-18 that Hesabix v2 is an independent, from-scratch pure-Rust implementation prioritizing speed, modern architecture, optimization, security, and reliability — without legacy migration requirements from the official Python/PostgreSQL deployment.
Decision: Retire `hesabix-migrate`, `legacy_id_map`, `migration_checkpoints`, legacy `bcrypt` hash fallback, and Plan `009`. The workspace comprises exactly **9 pure-Rust crates**: `hesabix-core`, `hesabix-proto`, `hesabix-auth`, `hesabix-db-pg`, `hesabix-server`, `hesabix-local-db`, `hesabix-sync`, `hesabix-app`, and `hesabix-plugin-sdk`.
Consequences: Dramatically simplifies schema, auth surface, testing, and CI while enabling optimal greenfield design decisions. A separate migration tool can always be introduced in a future ADR if needed.
