# Plan 009: Build Legacy `hesabix/arc` PostgreSQL Migration CLI (`hesabix-migrate`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-migrate/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P2
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: plans/003-postgres-v2-schema-rls-and-storage.md, plans/004-auth-rbac-security-and-egress.md
- **Category**: migration
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

Because Hesabix v2 uses a greenfield UUIDv7 + RLS schema (`ADR-003`, `ADR-004`, `ADR-011`), existing `hesabix/arc` PostgreSQL deployments require a rock-solid, resumable, auditable migration CLI before production cutover. `hesabix-migrate` converts integer PKs deterministically, normalizes legacy polymorphic JSON permissions without failing open, preserves Argon2 and bcrypt password hashes verbatim, and enforces a mandatory zero-diff trial-balance parity gate (`THREAT-MODEL.md` surface `S7`).

## Current state

- Plans `003` and `004` provide PostgreSQL v2 tables including `legacy_id_map (entity_table, legacy_id, v2_uuid)` and `migration_checkpoints`.
- Documented upstream `hesabix/arc` quirks (from `rust/research/legacy-pg-migration.md`):
  - `business_permissions.business_permissions` JSON may be a `dict`, list of 2-element arrays `[["join", true], ...]`, or list of dicts `[{"join": true}, ...]`. **Fail closed** on unknown shapes (never infer `join = true`).
  - Older models (`Account`, `FiscalYear`, `WarehouseDocument`, `BankAccount`, `Currency`) use **naive UTC** timestamps; newer models (`Document`) use timezone-aware UTC. Always interpret naive timestamps as UTC.
  - Persian enum strings stored directly in Postgres (`BusinessType`, `BusinessField`, `PersonType`, `ProductItemType`) map explicitly to ASCII v2 enum codes.
  - Password hashes (`$argon2...`, `$2y$`, `$2a$`, `$2b$`) copied verbatim.
  - `businesses.deleted_at` soft-deletes preserved verbatim.
  - `document_number_counters` MUST migrate `last_number` accurately (`next_val > MAX(parsed_seq)`).
  - Legacy `document_line.account_id` is nullable and `warehouse_document.business_id` lacks a SQL FK — audit orphans and cross-tenant FK links during `--dry-run`.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Test migrator | `TEST_LEGACY_DB_URL=... TEST_V2_DB_URL=... cargo test -p hesabix-migrate` | all pass |
| Dry-run | `cargo run -p hesabix-migrate -- --legacy-url ... --v2-url ... --dry-run --report /tmp/mig.json` | exit 0, JSON report |
| Verify-only parity | `cargo run -p hesabix-migrate -- --legacy-url ... --v2-url ... --verify-only` | exit 0, zero diff |
| Clippy | `cargo clippy -p hesabix-migrate --all-targets -- -D warnings` | exit 0 |

## Scope

**In scope**:
- `crates/hesabix-migrate/Cargo.toml`
- `crates/hesabix-migrate/src/{main,lib,cli,id_map,permissions,enums,validate,loader,checkpoints,parity,report}.rs`
- `crates/hesabix-migrate/tests/{permission_normalization,migration_e2e_parity,resume_idempotency,cross_tenant_corruption}.rs`
- `crates/hesabix-migrate/tests/fixtures/legacy_mini_schema.sql`
- `plans/README.md` (status row for 009 only)

**Out of scope**:
- Migrating Wave 3–6 plugin tables (Tax/Moadian, CRM, Payroll, OA, AI — added as plugin migration steps in Plan 012)
- Writing to the legacy database (legacy PG connection MUST enforce `SET default_transaction_read_only = on;`)

## Git workflow

- Branch: `feat/009-legacy-pg-migration`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Implement CLI, read-only guard, `permissions.rs`, `enums.rs`, and `id_map.rs`

- `cli.rs`: `--legacy-url`, `--v2-url`, `--dry-run`, `--verify-only`, `--business-id <legacy_id>`, `--batch-size <N>`, `--report <path>`. Never print DB passwords in logs/reports (`R-13`).
- Open legacy pool with `after_connect` executing `SET default_transaction_read_only = on;` (`S7 I1`).
- `permissions.rs`: parse `dict`, `[[k,v],...]`, and `[{k:v},...]` into canonical `PermissionSet`; log malformed entries to exception report and emit `join: false` (fail closed, `S7 I2`).
- `enums.rs`: explicit Persian-to-ASCII enum mapping tables; unknown enum values recorded as exceptions.
- `id_map.rs`: transactional lookup/allocate in `legacy_id_map (entity_table, legacy_id, v2_uuid)` generating time-ordered UUIDv7 from row `created_at` when present.

**Verify**: `cargo test -p hesabix-migrate --test permission_normalization` → all shapes and malformed fail-closed cases pass.

### Step 2: Implement `validate.rs`, `checkpoints.rs`, and topological `loader.rs`

- `validate.rs`: detect orphan FKs, **cross-business FK corruption** (e.g., `document_line.account_id` belonging to another `business_id`), duplicate codes, unbalanced legacy documents, and missing `fiscal_year_id`.
- `loader.rs` (batch-sized, resumable via `migration_checkpoints`):
  1. `currencies`, `users` (copy `password_hash` verbatim), `api_keys` (flag expired).
  2. `businesses` (preserve `deleted_at`), `business_currencies`, `business_permissions`, `fiscal_years`, `business_document_numbering_settings`, `document_number_counters`.
  3. Two-pass `accounts` (`parent_id`), `person_groups`, `persons`, `categories`, `warehouses`, `warehouse_locations`, `products`, `bank_accounts`, `cash_registers`, `petty_cash`, `checks`, `projects`.
  4. `documents`, `document_lines`, `invoice_item_lines`, `warehouse_documents`, `warehouse_document_lines`, `inventory_lots`, `activity_logs`.
  5. Insert single snapshot epoch marker in `business_sync_sequences` (`server_seq = 1`) instead of generating millions of changelog rows!

**Verify**: `TEST_LEGACY_DB_URL=... TEST_V2_DB_URL=... cargo test -p hesabix-migrate --test resume_idempotency` → killing mid-batch and re-running produces identical row counts and UUID mappings.

### Step 3: Implement `parity.rs` mandatory zero-diff verifier

Compare per `(business_id, fiscal_year_id)`:
- Row counts per table.
- Per-account `SUM(debit)`, `SUM(credit)`, `SUM(debit_base)`, `SUM(credit_base)` (exact decimal zero diff).
- Per-`(warehouse_id, product_id)` net stock quantity.
- Document counter sanity check (`v2_next_val > legacy_max_seq`).
Exit non-zero with structured JSON diff report on **any** discrepancy (`S7 I3`).

**Verify**: `TEST_LEGACY_DB_URL=... TEST_V2_DB_URL=... cargo test -p hesabix-migrate --test migration_e2e_parity --test cross_tenant_corruption && cargo clippy -p hesabix-migrate --all-targets -- -D warnings` → all exit 0.

## Test plan

- `permission_normalization.rs`: dict, list-of-pairs, list-of-dicts, corrupted string, mixed types -> never grants `join: true` on error.
- `migration_e2e_parity.rs`: realistic multi-business legacy PG fixture with Persian enums, naive timestamps, `$2y$` bcrypt hashes, soft-deleted business, multi-currency docs, and inventory lots -> migrate -> verify zero diff -> verify legacy bcrypt user logs in via `hesabix-auth` and rehashes to Argon2id!
- `resume_idempotency.rs`: stop after batch 1, resume -> exact same `v2_uuid`s, zero duplicate rows.
- `cross_tenant_corruption.rs`: inject a legacy `document_line` referencing Business B's `account_id` -> `--dry-run` flags it and aborts cleanly.

## Done criteria

- [ ] All 4 integration test suites pass against two PostgreSQL 16 instances.
- [ ] Legacy pool enforces read-only transactions.
- [ ] Parity verifier detects even a `0.01` debit/credit mismatch and exits non-zero.
- [ ] `cargo clippy -p hesabix-migrate --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `009` updated to `DONE`.

## STOP conditions

- A real customer legacy database contains historical unbalanced documents that fail the strict `trg_documents_check_balanced` trigger (report exact legacy document IDs to the owner for remediation decision — never disable the trigger silently!).
- Dual PostgreSQL 16 test databases cannot be launched in CI/local env.

## Maintenance notes

- Export `legacy_id_map` to cold backup post-cutover for 1 year of audit traceability.
- Keep `hesabix-migrate` modular so Wave 3–6 plugins attach table loaders cleanly.
