# Plan 003: Implement PostgreSQL v2 Schema, Row-Level Security (RLS), and Storage (`hesabix-db-pg`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-db-pg/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: plans/002-domain-core-money-jalali-and-ledger.md
- **Category**: security
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

Upstream `hesabixAPI` relies solely on application-level `.filter(Model.business_id == ...)` clauses across 159 models. `hesabix-db-pg` enforces multi-tenant isolation inside **PostgreSQL itself** via `ENABLE`/`FORCE ROW LEVEL SECURITY` scoped to transaction-local `app.current_business_id` (`ADR-008`, `THREAT-MODEL.md` surface `S2`), while providing gap-free row-locked document counters, transactional idempotency deduplication, monotonic per-business `sync_changelog`, and the `legacy_id_map` table for migration.

## Current state

- `hesabix-core` and `hesabix-proto` (Plan 002) provide typed `UUIDv7` IDs, `Hlc`, `Money`/`Quantity`/`ExchangeRate`, `JournalDocument`, and `SyncPush`/`SyncPull` types.
- `crates/hesabix-db-pg` is currently an empty stub crate.
- Key PostgreSQL v2 requirements from `ADR-004`, `ADR-005`, `ADR-007`, `ADR-008`, `ADR-011`:
  - Database: **PostgreSQL 16+**, `sqlx 0.8` (`runtime-tokio`, `tls-rustls`, `postgres`, `uuid`, `rust_decimal`, `chrono`, `json`, `migrate`).
  - Application runtime role `hesabix_app` MUST have `NOBYPASSRLS` (migrations run under separate owner role `hesabix_migrator`).
  - Tenant policy on every business-owned table: `USING (business_id = current_setting('app.current_business_id', true)::uuid) WITH CHECK (business_id = current_setting('app.current_business_id', true)::uuid)`.
  - Every `TenantTx::begin(&pool, business_id)` runs `SELECT set_config('app.current_business_id', $1, true);` (3rd arg `true` = transaction-local!).
  - Exact numeric columns: `NUMERIC(18,2)` (`debit`, `credit`, `ledger_line_cogs`, `ledger_line_gross_profit`), `NUMERIC(18,6)` (`quantity`, `ledger_unit_cogs`), `NUMERIC(24,10)` (`exchange_rate`), `NUMERIC(24,6)` (`debit_base`, `credit_base`).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Start local PG 16 test DB | `docker run --rm -d --name hbx-pg -e POSTGRES_PASSWORD=dev -p 54329:5432 postgres:16` | container running |
| Run migrations | `DATABASE_URL=... sqlx migrate run --source crates/hesabix-db-pg/migrations` | exit 0 |
| Prepare offline SQLx cache | `cargo sqlx prepare --workspace` | writes `.sqlx/` |
| RLS + repo tests | `TEST_DATABASE_URL=... cargo test -p hesabix-db-pg` | all pass |
| Clippy | `cargo clippy -p hesabix-db-pg --all-targets -- -D warnings` | exit 0 |

## Scope

**In scope**:
- `crates/hesabix-db-pg/Cargo.toml`
- `crates/hesabix-db-pg/migrations/{0001_roles_and_extensions,0002_identity_and_tenants,0003_accounting_core,0004_catalog_and_warehouse,0005_treasury_and_invoices,0006_sync_and_migration,0007_rls_and_triggers}.sql`
- `crates/hesabix-db-pg/src/{lib,pool,tenant_tx,query_builder,numbering,sync_changelog,idempotency,repos/mod,repos/auth,repos/business,repos/accounts,repos/documents,repos/persons,repos/products,repos/warehouse,repos/invoices,repos/treasury,repos/reports}.rs`
- `crates/hesabix-db-pg/tests/{rls_isolation,numbering_concurrency,ledger_trigger,sync_idempotency}.rs`
- `.sqlx/` metadata files
- `plans/README.md` (status row for 003 only)

**Out of scope**:
- Axum HTTP handlers (Plan 005), auth crypto (Plan 004), Wave 3–6 plugin tables (Plan 012).

## Git workflow

- Branch: `feat/003-postgres-v2-schema-rls`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Write SQL migrations `0001` through `0006`

- `0001`: `CREATE EXTENSION IF NOT EXISTS pgcrypto;`; create `hesabix_app` (`NOBYPASSRLS`) guidance/test helper role (note: production passwords come from operator env, never hardcoded in migrations!).
- `0002`: `currencies`, `users` (`password_hash TEXT`, `email`, `mobile`, `referral_code`, `email_verified`, `mobile_verified`), `refresh_sessions` (`token_hash`, `family_id`, `device_id`, `revoked_at`, `expires_at`), `api_keys` (`key_hash`, `key_type CHECK (key_type IN ('session','personal','mcp'))`, `business_id`, `scopes`, `mcp_tool_permissions`), `businesses` (`default_currency_id`, `deleted_at`, `inventory_negative_policy`), `business_currencies`, `business_permissions` (`business_permissions JSONB`, `membership_expires_at TIMESTAMPTZ`), `fiscal_years`, `business_document_numbering_settings`, `document_number_counters`, `business_sync_sequences`, `firewall_rules`, `firewall_rate_policies`, `audit_logs`.
- `0003`: `accounts` (`UNIQUE (business_id, code)`, self-FK `parent_id`), `projects`, `documents` (`code`, `provisional_code`, `fiscal_year_id`, `currency_id`, `document_date`, `registered_at`, `status`, `version`, `hlc_ms`, `hlc_logical`, `hlc_node`), `document_lines` (exact `NUMERIC` scales + `CHECK (debit >= 0 AND credit >= 0)`), `document_code_mappings` (`UNIQUE (business_id, document_id)` and `UNIQUE (business_id, provisional_code)`).
- `0004`: `categories`, `products` (`UNIQUE (business_id, code)`), `warehouses`, `warehouse_locations`, `warehouse_documents`, `warehouse_document_lines`, `inventory_lots`.
- `0005`: `person_groups`, `persons` (`UNIQUE (business_id, code)`), `bank_accounts`, `cash_registers`, `petty_cash`, `checks` (`UNIQUE (business_id, check_number)`, `UNIQUE (business_id, sayad_code)`), `price_lists`, `invoice_item_lines` (exact `NUMERIC` COGS + snapshot columns).
- `0006`: `sync_changelog` (`(business_id, server_seq)` PK, `entity_type`, `entity_id`, `op_kind`, `hlc_*`, `payload_json`), `sync_idempotency` (`(business_id, idempotency_key)` PK, `op_id`, `response_json`, `created_at`), `sync_conflicts` (`conflict_id`, `business_id`, `op_id`, `reason`, `local_payload_json`, `server_snapshot_json`, `resolution`), `legacy_id_map` (`(entity_table, legacy_id)` PK, `v2_uuid`), `migration_checkpoints`.

**Verify**: `sqlx migrate run --source crates/hesabix-db-pg/migrations` against fresh Postgres 16 exits 0.

### Step 2: Add `0007_rls_and_triggers.sql`

- Enable AND force RLS on every single tenant table (`business_id` column).
- Add a **deferred constraint trigger** `trg_documents_check_balanced` firing at `COMMIT` whenever a `document` has `status = 'posted'`, asserting `SUM(debit) = SUM(credit)` and `SUM(debit_base) = SUM(credit_base)` (`G4` DB-level backstop!).
- Add composite covering indexes `(business_id, fiscal_year_id, document_date)` on `documents`, `(business_id, server_seq)` on `sync_changelog`, and trigram/BTREE indexes for person/product code and name lookup.
- Enforce composite same-tenant foreign keys (or `business_id` CHECK triggers) so `document_lines` cannot link an `account_id` or `person_id` belonging to another business!

**Verify**: Query `pg_class` in test DB confirming `relrowsecurity = true AND relforcerowsecurity = true` for every table containing a `business_id` column (excluding auth lookup table `api_keys` / `businesses` which have explicit owner/key policies documented in comments).

### Step 3: Implement `pool.rs`, `tenant_tx.rs`, `query_builder.rs`, `numbering.rs`, `sync_changelog.rs`, `idempotency.rs`

- `TenantTx::begin(&pool, business_id)`: begins SQLx transaction and immediately executes `SELECT set_config('app.current_business_id', $1, true);`. Returns a typed handle; **repository functions accept `&mut TenantTx`, never raw `&PgPool`!**
- `numbering.rs`: `allocate_next_code(tx, business_id, doc_type, doc_date)` using `SELECT ... FOR UPDATE` on `document_number_counters` + `hesabix_core::numbering::format_canonical_code` (supports Gregorian and Jalali reset periods!).
- `sync_changelog.rs`: `append_event(tx, ...)` atomically incrementing `business_sync_sequences` with `UPDATE ... RETURNING last_seq` to guarantee strictly monotonic gap-safe per-business `server_seq`.
- `query_builder.rs`: Static allowlist filter/sort builder using parameterized binds (`QueryBuilder`), rejecting unknown fields with `DomainError`.

**Verify**: `cargo clippy -p hesabix-db-pg --all-targets -- -D warnings` exits 0.

### Step 4: Implement core repositories and generate `.sqlx/` offline cache

Implement repositories for auth, business, accounts, documents, persons, products, warehouse, invoices, treasury, and reports (trial balance, account ledger, Kardex), all parameterized with `&mut TenantTx` (except `repos/auth` global identity lookups). Run `cargo sqlx prepare --workspace`.

**Verify**: `TEST_DATABASE_URL=... cargo test -p hesabix-db-pg && SQLX_OFFLINE=true cargo check -p hesabix-db-pg` → exits 0.

## Test plan

- `rls_isolation.rs` (running strictly as `NOBYPASSRLS` role `hesabix_app`):
  - Insert data in Business A and Business B.
  - Under Business A `TenantTx`, prove `SELECT`, `UPDATE`, `DELETE` by Business B's exact UUID returns 0 rows.
  - Attempt `INSERT` into Business A `TenantTx` with `business_id = Business B` -> prove RLS `WITH CHECK` rejects it.
  - Verify connection pool reuse after Business A commit has empty `current_setting('app.current_business_id', true)`.
- `numbering_concurrency.rs`: 20 concurrent tasks allocating invoice numbers in the same business -> assert 20 unique, gap-free sequential codes.
- `ledger_trigger.rs`: Attempt to commit an unbalanced `status = 'posted'` document directly via SQL -> assert PostgreSQL constraint trigger rejects commit.
- `sync_idempotency.rs`: Concurrent duplicate `(business_id, idempotency_key)` pushes -> assert exactly one row committed and identical response JSON returned.

## Done criteria

- [ ] All 7 migrations apply cleanly on an empty PostgreSQL 16 database.
- [ ] All 4 integration test suites pass under `NOBYPASSRLS` role `hesabix_app`.
- [ ] `SQLX_OFFLINE=true cargo check -p hesabix-db-pg` exits 0 (`.sqlx/` committed).
- [ ] `cargo clippy -p hesabix-db-pg --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `003` updated to `DONE`.

## STOP conditions

- Docker / PostgreSQL 16 test instance cannot be started in the execution environment (do not fake RLS tests with mocks!).
- A tenant-owned table lacks `relforcerowsecurity = true` or accepts a cross-business FK.
- Any `sqlx::query` cannot be verified offline via `.sqlx/`.

## Maintenance notes

- Every new table introduced by Wave 3–6 plugins MUST include `business_id UUID NOT NULL`, `ENABLE`/`FORCE ROW LEVEL SECURITY`, and be added to the `rls_isolation.rs` table-coverage assertion.
- Plan future declarative range partitioning on `audit_logs` and `sync_changelog` when row counts cross ~50M rows (`ADR-008`).
