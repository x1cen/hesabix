# Research: Legacy `hesabix/arc` PostgreSQL to v2 UUIDv7 Migration

## Decision Context

Because v2 uses a greenfield `/api/v2/*` schema with **UUIDv7** primary keys, **HLC** fields, and **PostgreSQL RLS** (`ADR-003`, `ADR-004`, `ADR-008`, `ADR-011`), existing production `hesabix/arc` PostgreSQL databases (up to 159 tables, 248 Alembic migrations) need a safe, repeatable, zero-loss migration tool (`hesabix-migrate`).

## Key Upstream Schema Quirks Observed

1. **Polymorphic `business_permissions.business_permissions` JSON** (`hesabixAPI/app/core/auth_dependency.py`):
   - Legacy rows may hold a JSON `dict` (`{"join": true, ...}`), a list of 2-element arrays (`[["join", true], ...]`), OR a list of single-key dicts (`[{"join": true}, ...]`).
   - `hesabix-migrate` MUST normalize all three forms into a canonical JSONB map, flagging unrecognized shapes in an exception report rather than silently discarding privileges (or granting `join: true` by mistake!).
2. **Password hashes** (`hesabixAPI/app/core/security.py`):
   - Users may hold Argon2 hashes (`$argon2id$...`) OR legacy `bcrypt` hashes (`$2y$`, `$2a$`, `$2b$`) created with 72-byte UTF-8 truncation.
   - Copy `password_hash` verbatim — `hesabix-auth` verifies both formats and transparently rehashes bcrypt to Argon2id on first login (`ADR-009`).
3. **Mixed naive vs aware UTC timestamps**:
   - `business_membership.py` and older models (`Account`, `FiscalYear`, `WarehouseDocument`, `BankAccount`, `Currency`) use naive UTC `DateTime` columns (`datetime.utcnow()`).
   - Newer models (`Document`) use timezone-aware `DateTime(timezone=True)`.
   - Convert all naive timestamps explicitly assuming `UTC` (`assume_utc()`) — never local server timezone.
4. **Soft-deleted businesses (`businesses.deleted_at`)**:
   - Preserve `deleted_at` verbatim so RLS/auth continues denying access to deleted tenants after cutover (`auth_dependency.py` rejects `deleted_at IS NOT NULL`).
5. **Dual-status & nullable FK legacy rows**:
   - `DocumentLine.account_id` is `nullable=True` in legacy schema; `WarehouseDocument.business_id` has no FK constraint in legacy SQLAlchemy model (`Column(Integer, nullable=False)`).
   - Audit orphan rows during `--dry-run` before loading into strict v2 FK + RLS tables.
6. **Persian enum values stored directly in Postgres**:
   - `BusinessType` (`"شرکت"`, `"مغازه"`, ...), `BusinessField` (`"تولیدی"`, ...), `PersonType` (`"مشتری"`, ...), `ProductItemType` (`"کالا"`, `"خدمت"`).
   - Map explicitly to stable English ASCII enum codes in v2 (`company`, `shop`, `product`, `service`, etc.) with UI translations handled via `MessageKey`.
7. **Uniqueness constraints & `NULL` semantics**:
   - `checks`: unique `(business_id, check_number)` and `(business_id, sayad_code)` (multiple `NULL`s allowed in PostgreSQL).
   - `accounts`, `documents`, `warehouse_documents`, `persons`, `products`: unique `(business_id, code)`.

## Migration Algorithm (`hesabix-migrate`)

1. **Pre-flight (`--dry-run`)**: Connect read-only to legacy PG; report schema Alembic revision, row counts per table, orphan FKs, duplicate codes, invalid Persian enum strings, unbalanced legacy documents, and malformed permission JSONs.
2. **Deterministic ID mapping**: Persist `legacy_id_map (entity_table TEXT, legacy_id BIGINT, v2_uuid UUID, PRIMARY KEY (entity_table, legacy_id))`. Generate UUIDv7 preserving chronological `created_at` ordering when available so B-tree locality stays high. Re-running skips already-mapped IDs (idempotent & resumable).
3. **Topological Load Order**:
   1. Global reference tables: `currencies`, `users`, `api_keys` (re-key hashes cleanly; flag expired/revoked).
   2. Tenant roots: `businesses`, `business_currencies`, `business_permissions` (normalized), `fiscal_years`, `business_document_numbering_settings`, `document_number_counters`.
   3. Tier 1 master data: `accounts` (two-pass for `parent_id`), `person_groups`, `persons`, `categories`, `warehouses`, `warehouse_locations`, `products`, `bank_accounts`, `cash_registers`, `petty_cash`, `checks`, `projects`.
   4. Tier 2 financial & inventory: `documents`, `document_lines`, `invoice_item_lines`, `warehouse_documents`, `warehouse_document_lines`, `inventory_lots`, `activity_logs`.
   5. Bootstrap `sync_changelog` watermark (`server_seq = 1` per business snapshot marker) so fresh v2 clients pull migrated state cleanly without replaying millions of individual insert events.
4. **Mandatory Parity Gate (`--verify-only`)**:
   - Compare per `(business_id, fiscal_year_id)`:
     - Row counts for every migrated table.
     - Per-account `SUM(debit)`, `SUM(credit)`, `SUM(debit_base)`, `SUM(credit_base)` (must equal legacy to exact decimal zero diff!).
     - Per-`(warehouse_id, product_id)` net stock quantity.
     - Per-business `SUM(debit) - SUM(credit)` balance check.
   - Any discrepancy emits a structured JSON diff and exits non-zero.

## Primary Sources

- Upstream `hesabix/arc`: `hesabixAPI/adapters/db/models/*.py` (159 model files), `hesabixAPI/migrations/versions/` (248 migrations), `hesabixAPI/app/core/auth_dependency.py`, `business_membership.py`, `security.py`, `docs/MIGRATION_ANALYSIS_REPORT.md`.

## Semantic Traps & Pitfalls

1. **Silently resetting `document_number_counters`**: If the v2 counter starts at `1` instead of `legacy_last_number + 1`, the first new online invoice collides with historical invoices. Migrate counter values atomically and verify `next_val > MAX(parsed_seq)`.
2. **Legacy `$2y$` PHP/bcrypt prefix incompatibility**: Rust `bcrypt` crates may reject `$2y$` unless normalized to `$2b$`. Verify both in migrator tests and `hesabix-auth` login tests.
3. **Naive-to-local timezone shift**: Parsing naive `DateTime` columns using host OS timezone (e.g. `Asia/Tehran` `+03:30`) silently shifts every `membership_expires_at` and `registered_at` by 3.5 hours. Always interpret naive legacy timestamps as UTC.
4. **Migrating with RLS bypassed without verifying `business_id` consistency**: Cross-tenant FK links in corrupted legacy data (e.g., a `document_line` referencing an `account_id` belonging to a different `business_id`) MUST be caught and reported during `--dry-run`.
5. **Giant `sync_changelog` storm**: Emitting one `sync_changelog` row per migrated historical line forces new mobile clients to replay hundreds of thousands of rows. Emit a single snapshot epoch marker and serve initial sync via `/api/v2/sync/bootstrap`.
