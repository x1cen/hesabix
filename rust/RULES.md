# Engineering, Accounting & Security Rules — Hesabix v2

Every contributor, coding agent, and automated reviewer working on Hesabix v2 MUST follow these rules (adapted from `rust-anything`'s `RULES.md` convention). When a review or test reveals a new invariant or behavioral correction, append it here with the next `R-NN` number before continuing.

## Accounting & Domain Correctness

- **R-01 — Zero floating point for money, quantity, or rates**: Never use `f32`, `f64`, or SQLite `REAL` for monetary amounts, quantities, tax rates, discounts, FX rates, or COGS. Use `rust_decimal::Decimal` newtypes (`Money`, `BaseMoney`, `Quantity`, `ExchangeRate`), PostgreSQL `NUMERIC`, and SQLCipher normalized decimal `TEXT`.
- **R-02 — Double-entry zero-sum invariant**: Every posted `JournalDocument` MUST satisfy `SUM(debit) == SUM(credit)` in document currency AND `SUM(debit_base) == SUM(credit_base)` in base currency (after rounding policy), enforced both in `hesabix-core::ledger` AND before commit in PostgreSQL.
- **R-03 — Single-currency zero friction (`MC = OFF`)**: When a business has only `default_currency_id`, hide FX selectors/columns across the UI and store `exchange_rate = 1`, `debit_base = debit`, `credit_base = credit`.
- **R-04 — UTC storage, Jalali at boundaries**: Store all timestamps in UTC (RFC 3339 / `TIMESTAMPTZ`) and accounting dates as ISO-8601 Gregorian `NaiveDate`. Perform Jalali conversion only at presentation, formatting, and document-numbering boundaries using `hesabix-core::calendar`. Normalize Persian/Arabic digits (`۰-۹`, `٠-٩`) and Arabic letter variants (`ي`/`ك`) at input edges.
- **R-05 — Preserve exact rounding & error parity**: Round per `Currency.decimal_places` with explicit `RoundingStrategy`. Never silently coerce invalid numeric, date, or account input to zero or default values.

## Rust Safety & Code Quality

- **R-06 — No panics on fallible paths**: Library crates forbid `unwrap()`, `expect()`, and `panic!` on fallible operations (enforced via workspace Clippy lints `unwrap_used = "deny"`). Return typed `Result<T, DomainError>`. Reserve truly unreachable invariants for `// INFALLIBLE: <concrete proof>`.
- **R-07 — No `unsafe` without proof**: Workspace sets `unsafe_code = "deny"`. Any unavoidable OS FFI (e.g., Win32 DPAPI or Android JNI) must live in a tiny isolated helper module with `#[expect(unsafe_code, reason = "...")]` and a `// SAFETY:` proof above every `unsafe` block.
- **R-08 — Use `#[expect]`, never `#[allow]`**: Silence justified lints with `#[expect(lint, reason = "...")]` so stale suppressions fail compilation once fixed.
- **R-09 — Preserve bugs/parity separately during migration**: In `hesabix-migrate`, preserve original legacy data and password hashes faithfully; never silently drop malformed rows — log them to the migration exception report and fail the parity gate on ledger mismatches.

## Multi-Tenancy, Auth & Security

- **R-10 — RLS + `TenantContext` on every tenant query**: No handler or background worker may query a tenant table without first acquiring a `TenantContext` (verifying non-deleted business, owner or active `join == true` membership with unexpired `membership_expires_at`, and required permission flag) and setting transaction-local `set_config('app.current_business_id', $1, true)` inside the PostgreSQL transaction.
- **R-11 — MCP keys pinned to one business**: API keys with `key_type == "mcp"` MUST stay locked to `api_keys.business_id`. Ignore or reject any conflicting `X-Business-ID` header or request-body tenant ID.
- **R-12 — Connect-time SSRF protection**: All outbound HTTP calls to user- or tenant-configured URLs MUST use `hesabix-auth::egress`'s DNS-pinning `reqwest::dns::Resolve` implementation that blocks loopback, RFC1918, link-local, unique-local IPv6, IPv4-mapped IPv6, multicast, reserved, CGNAT `100.64.0.0/10`, `0.0.0.0`, `::`, and cloud metadata `169.254.169.254`. Never rely on pre-flight `getaddrinfo` checks.
- **R-13 — Zero secret leakage in logs or errors**: Never log passwords, tokens, API keys, SQLCipher DEKs, full card/Sheba numbers, national IDs, or classified document bodies. Redact sensitive fields via custom `Debug` impls or `secrecy::SecretString`.
- **R-14 — Classified document isolation (Wave 4+)**: Entities with restricted `classification_level` MUST be filtered before projection in lists, search indexes, exports, emails, webhooks, and AI/MCP payloads.

## Offline Storage & Sync Engine

- **R-15 — `PRAGMA key` is ALWAYS statement #1**: On every opened SQLCipher connection (including pooled connections), execute `PRAGMA key = "x'<hex>'";` before `PRAGMA journal_mode = WAL;` or any other statement, followed by `SELECT count(*) FROM sqlite_master;`. Never fall back to plaintext SQLite if keystore lookup fails.
- **R-16 — Never LWW-overwrite financial or inventory docs**: Tier 2 documents (`documents`, `document_lines`, `invoices`, `warehouse_documents`, `receipts_payments`, `transfers`, `checks`) are append-only/conflict-reviewed. Only Tier 1 master-data fields may merge by HLC.
- **R-17 — Keep provisional offline codes searchable forever**: Once synced and remapped to a canonical server `code`, keep `provisional_code` in both `documents` and `document_code_mappings` so printed offline receipts remain verifiable.
- **R-18 — Idempotent push & zero silent data loss**: Every outbox operation carries a stable `idempotency_key` (UUIDv7) generated once at local commit time. Failed operations stay in `outbox_ops` or `sync_conflicts` until explicitly resolved — never silently discarded.
- **R-19 — Clean local wipe on logout or revocation**: On explicit logout, password reset, or server `401/403` membership-revocation response, wipe session tokens, delete the user/business DEK from OS keystore, remove the `.db`/`.db-wal`/`.db-shm` files (warn user first if unsynced outbox ops exist during voluntary logout; lock immediately with export option on forced revocation).

## UI, Localization & Supply Chain

- **R-20 — Dioxus 0.7 Wry/WebView renderer only (no Blitz in pre-beta)**: All Android, Windows, and Linux UI builds must use system WebView rendering (`dir="rtl"`, CSS logical properties, bundled `Vazirmatn`/`YekanBakhFaNum`) for verified Persian shaping and BiDi accuracy.
- **R-21 — Pinned CI supply chain**: Every third-party GitHub Action is pinned to a full 40-char commit SHA. Never run `pull_request_target` with untrusted code checkout. Release signing secrets stay inside the protected `release` environment.
