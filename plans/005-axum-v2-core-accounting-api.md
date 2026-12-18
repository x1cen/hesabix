# Plan 005: Implement Axum 0.8 Core Accounting API v2 and Sync Server (`hesabix-server`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-server/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: plans/004-auth-rbac-security-and-egress.md
- **Category**: migration
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

`hesabix-server` delivers the greenfield `/api/v2/*` HTTP/JSON API covering all **49 Wave 1 Core Accounting routers** plus the authoritative **`/api/v2/sync/*`** endpoints (`push`, `pull`, `bootstrap`, `conflicts`, SSE/WS wake hints). It enforces `TenantContext` + PostgreSQL RLS on every tenant route, delivers `< 15 ms` p95 simple read latency and `< 35 ms` invoice posting (`ADR-012`), and publishes a generated OpenAPI 3.1 contract.

## Current state

- Plans `002`–`004` provide `hesabix-core`, `hesabix-proto`, `hesabix-db-pg` (`TenantTx`, repositories, `numbering`, `sync_changelog`, `idempotency`), and `hesabix-auth` (`password`, `jwt`, `session`, `api_key`, `TenantContext`, `firewall`, `egress`).
- `crates/hesabix-server` is currently an empty binary + lib stub.
- Target Wave 1 scope from `rust/MAP.md` (**49 upstream routers** mapped into clean v2 `/api/v2/*` routes):
  - Health/Auth/Users (3), Business/Dashboard/Branding (6), Currencies/Fiscal/Numbering (5), Accounts/Ledger/Audit/Query/Reports (6), Persons/Customers/Projects (4), Products/Categories/Warehouses/Kardex (13), Invoices/Quick Sales/Price Lists (3), Treasury & Expense/Income (9).
- All monetary/quantity/rate fields in JSON are strings (`ADR-003`), `snake_case`, wrapped in `ApiSuccess<T>` / `ApiError`.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Server tests | `TEST_DATABASE_URL=... cargo test -p hesabix-server` | all pass |
| Clippy | `cargo clippy -p hesabix-server --all-targets -- -D warnings` | exit 0 |
| Build release binary | `cargo build --release -p hesabix-server` | exit 0 |
| Export OpenAPI | `cargo run -p hesabix-server -- --dump-openapi > /tmp/openapi.json` | valid OpenAPI 3.1 JSON |

## Scope

**In scope**:
- `crates/hesabix-server/Cargo.toml`
- `crates/hesabix-server/src/{main,lib,config,state,middleware/mod,middleware/firewall,middleware/request_id,middleware/locale,extractors}.rs`
- `crates/hesabix-server/src/routes/{mod,health,auth,users,businesses,currencies,fiscal_years,numbering,accounts,documents,persons,products,warehouses,kardex,invoices,treasury,reports,sync,events}.rs`
- `crates/hesabix-server/src/sync_apply.rs`
- `crates/hesabix-server/tests/{auth_api,accounting_e2e,sync_protocol,cross_tenant_http}.rs`
- `plans/README.md` (status row for 005 only)

**Out of scope**:
- Wave 3–6 plugin routes (Tax/Moadian, FX auto-sync, CRM, Payroll, Office Automation, AI/MCP, Admin — Plan 012)
- Serving frontend UI assets (pure API/sync server; Dioxus desktop/mobile clients talk over HTTPS)

## Git workflow

- Branch: `feat/005-axum-v2-core-api`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Build server bootstrap, config, middleware, and extractors

- `config.rs`: typed env config (`DATABASE_URL`, `BIND_ADDR`, `ED25519_PRIVATE_KEY_PEM`/`ED25519_KEYS_JSON`, `TRUSTED_PROXY_CIDRS`, `CORS_ALLOWED_ORIGINS`, `MAX_BODY_BYTES`, `LOG_FORMAT`). Fail fast on startup if `ED25519_*` or `DATABASE_URL` missing or insecure defaults detected in non-dev mode.
- `middleware/`: Tower layers for `request_id`, structured `tracing` (zero secret/PII logging per `R-13`), `Accept-Language` locale negotiation (`fa`/`en`), `firewall` (IP/path/method deny + token-bucket rate limit using `TRUSTED_PROXY_CIDRS`), security headers (`X-Content-Type-Options: nosniff`, `Cache-Control: no-store` on auth/financial routes), body size limits, request timeouts.
- `extractors.rs`: Axum `AuthUser` and `Tenant(TenantContext)` extractors calling `hesabix_auth::tenant::resolve_tenant_context`.

**Verify**: `cargo test -p hesabix-server --lib` → compiles and config/middleware tests pass.

### Step 2: Wire Core Accounting `/api/v2/*` routers (49-router Wave 1 scope)

Wire REST handlers cleanly using `Tenant(ctx)` + `ctx.begin_tx(&state.db)`:
- `health`: `GET /api/v2/health`, `GET /api/v2/ready` (DB ping).
- `auth` & `users`: register, login (transparent bcrypt->Argon2id rehash!), refresh (rotating family reuse check), logout, sessions list/revoke, personal & MCP API keys CRUD, profile.
- `businesses`: CRUD, switcher list, soft delete, dashboard summary, data-table settings, member invites/permissions/expiry, branding.
- `currencies`, `fiscal_years`, `numbering`: currencies (`is_multi_currency`), fiscal years (open/close/valuation method), numbering settings & reservations, frequent descriptions.
- `accounts`, `documents`: chart of accounts tree, journal docs CRUD/post/reverse (validating `SUM(debit) == SUM(credit)` in doc & base currency), opening balance, activity logs, query schema, report templates.
- `persons`: persons, person groups, customers view, projects.
- `products`, `warehouses`, `kardex`: categories, attributes/spec fields, products/variants/bundles/instances, warehouses/locations, warehouse docs (draft/post/cancel), inventory lots, Kardex & warehouse reports.
- `invoices`: price lists, sales/purchase/return/consumption/waste/production invoices (posting balanced journal + warehouse movements atomically), quick sales.
- `treasury`: bank accounts, checks (unique `check_number`/`sayad_code`), cash registers, petty cash, loans, receipts/payments, transfers, expense/income, goods expense/income.
- `reports`: trial balance, account ledger, P&L / balance sheet summary, receivables/payables aging.

**Verify**: `TEST_DATABASE_URL=... cargo test -p hesabix-server --test auth_api --test accounting_e2e` → all pass.

### Step 3: Implement authoritative `/api/v2/sync/*` and real-time wake hints

- `POST /api/v2/sync/push` (`sync_apply.rs`): accepts up to 100 `OutboxOpDto` items per request, topologically respects `depends_on_op_id`, runs each op in a `TenantTx`:
  - Check `sync_idempotency` first (replay stored outcome on retry).
  - Clamp client HLC to `server_utc + 5 minutes`.
  - Tier 1 (`MasterMerge`): field-level HLC merge; unique code/check/sayad collisions -> `sync_conflicts` (`ConflictReason::UniqueKeyCollision`).
  - Tier 2 (`AppendOnlyFinancial`): reject LWW overwrite on posted docs; verify active RBAC, open fiscal year, double-entry balance, negative-inventory policy, compute authoritative COGS; allocate canonical sequential `code` via `numbering::allocate_next_code`, store `document_code_mappings (provisional_code -> canonical_code)`.
  - Append event to `sync_changelog` and emit in-process broadcast hint on `events.rs` (`GET /api/v2/sync/events` SSE carrying **only** `{ business_id, server_seq }`, never payload data, gated by `TenantContext`!).
- `GET /api/v2/sync/pull?after_seq=<n>&limit=500`: cursor-paginated delta stream returning ordered changelog events, `next_seq`, `has_more`.
- `POST /api/v2/sync/bootstrap`: paginated consistent initial snapshot at watermark `snapshot_seq` for fresh devices.
- `GET /api/v2/sync/conflicts` & `POST /api/v2/sync/conflicts/{id}/resolve`.

**Verify**: `TEST_DATABASE_URL=... cargo test -p hesabix-server --test sync_protocol` → idempotency, provisional remap, clock-skew clamping, Tier 1 merge, unique collision, closed fiscal year quarantine, and cursor pull all pass.

### Step 4: Export OpenAPI 3.1 schema and run cross-tenant HTTP test suite

Add `--dump-openapi` CLI flag using `utoipa` covering all `/api/v2/*` routes.

**Verify**: `TEST_DATABASE_URL=... cargo test -p hesabix-server --test cross_tenant_http && cargo clippy -p hesabix-server --all-targets -- -D warnings && cargo build --release -p hesabix-server` → all exit 0.

## Test plan

- `auth_api.rs`: register, login with legacy bcrypt hash (verify DB upgraded to `$argon2id$`), refresh rotation, reuse detection revoking family, MCP key tenant-pinning rejection.
- `accounting_e2e.rs`: create business -> fiscal year -> accounts -> person -> product -> purchase invoice -> sales invoice (`INVOICE_SALES` exact debit/credit check) -> Kardex FIFO/WeightedAverage COGS -> trial balance zero diff.
- `sync_protocol.rs`:
  - Offline create `Person` + `Invoice` referencing it (`depends_on_op_id`), pushed twice (same `idempotency_key`) -> 1 document created, `OFF-DEV1-000001` mapped to canonical code, identical response on retry.
  - Concurrent two-device `person.phone` vs `person.address` edit -> both preserved.
  - Concurrent two-device same `product.code` -> quarantined in `sync_conflicts`.
  - Offline invoice dated in closed fiscal year -> quarantined in `sync_conflicts` with `FiscalYearClosed`.
  - Client HLC set to year `2035` -> clamped to `server_utc + 5m`.
- `cross_tenant_http.rs`: User A requests every major resource UUID of Business B (including `/sync/pull`, `/sync/conflicts`, `/sync/events`, `/documents/{id}`, `/invoices/{id}`, `/reports/*`) -> strictly `403` or `404` with zero leaked fields.

## Done criteria

- [ ] All 4 integration test suites pass against real PostgreSQL 16 (`NOBYPASSRLS` role `hesabix_app`).
- [ ] `--dump-openapi` emits valid OpenAPI 3.1 JSON.
- [ ] `cargo build --release -p hesabix-server` succeeds and idle RSS / p95 benchmark notes recorded.
- [ ] `cargo clippy -p hesabix-server --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `005` updated to `DONE`.

## STOP conditions

- Any route accesses a tenant table without `Tenant(ctx)` (other than documented public health/auth endpoints).
- SSE `/api/v2/sync/events` fails to re-check membership expiration or sends entity bodies on the wake stream.
- PostgreSQL 16 test service is unavailable.

## Maintenance notes

- Keep server startup compatible with Linux `SIGTERM` graceful shutdown for Docker/systemd deployments.
- Wave 3–6 plugin routes attach to the Axum router via `hesabix-plugin-sdk` traits (Plan 012).
