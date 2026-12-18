# Research: Accounting-Safe Hybrid Offline Sync Engine

## Decision Context

Accounting software cannot safely use naive Last-Write-Wins (LWW) replication. Two cashiers offline simultaneously who both issue an invoice must **never** overwrite each other's sales, break double-entry zero-sum balance, collide on legal sequential invoice numbers, or lose data if the network drops mid-POST (`ADR-004`, `ADR-007`).

## Architecture: Two-Tier Hybrid Sync + Transactional Outbox

### 1. Client-Side Atomic Write Path
Every offline or online mutation in `hesabix-app` writes locally first (local-first feel, `< 20 ms` commit):
1. Open a single SQLCipher transaction.
2. Upsert the local entity projection (UUIDv7 primary key, `sync_state = 'pending_sync'`).
3. If Tier 2 financial/warehouse doc: allocate `provisional_code = format!("OFF-{device_short}-{local_seq:06}")` from local monotonic `local_device_counters`.
4. Insert an `outbox_ops` row:
   - `op_id: UUIDv7` (monotonic local identity)
   - `idempotency_key: UUIDv7` (immutable across retries)
   - `entity_type`, `entity_id`, `op_kind` (`create | update_fields | post | reverse | cancel | delete_draft`)
   - `tier`: `MasterMerge` (Tier 1) or `AppendOnlyFinancial` (Tier 2)
   - `base_version: i64` (server version observed before local edit, `0` for creates)
   - `hlc: Hlc` (ticked locally before insert)
   - `depends_on_op_id: Option<UUIDv7>` (e.g., invoice referencing an offline-created `Person` or `Product`)
   - `payload_json` (exact canonical JSON with decimal strings)
   - `status`: `queued | in_flight | acked | conflicted | rejected`
5. Commit transaction; trigger debounced (2s) auto-sync worker.

### 2. Tier 1 — Master Data (Field-Level HLC Merge)
Applies to: `persons`, `person_groups`, `products`, `categories`, `warehouses`, `accounts` metadata, `bank_accounts`, `cash_registers`, `petty_cash`, `price_lists`, UI preferences.
- Each mutable column has a corresponding `(field_name, hlc)` metadata map (`field_clocks`).
- On concurrent edits (e.g., Device A updates `person.phone`, Device B updates `person.address`), both changes survive cleanly.
- On same-field concurrent edit, higher HLC wins (breaking ties deterministically by `node_id`), while **clamping client HLC** against server UTC `+5 minutes` max skew.
- **Exception — Unique Business Codes**: Collisions on `(business_id, code)` (accounts, persons, products, warehouses), `(business_id, check_number)`, or `(business_id, sayad_code)` are **never** silently overwritten; server returns `ConflictReason::UniqueKeyCollision` -> client Conflict Review Queue.

### 3. Tier 2 — Financial & Inventory Documents (Append-Only + Provisional Remap)
Applies to: `documents`, `document_lines`, `invoices`, `invoice_item_lines`, `warehouse_documents`, `warehouse_document_lines`, `receipts_payments`, `transfers`, `checks`.
- Posted documents are **immutable**. Edits create reversal + replacement documents or draft revisions validated against `base_version`.
- **Server transaction inside `POST /api/v2/sync/push`** (under PostgreSQL RLS `TenantContext`):
  1. Check `sync_idempotency (business_id, idempotency_key)` -> if already processed, return stored `op_result` immediately (zero double posting on retry).
  2. Verify `depends_on_op_id` succeeded (or is in same earlier batch item).
  3. Verify active RBAC permission for `entity_type`/`op_kind` at push time (revoked offline user gets `ConflictReason::PermissionDenied`, payload quarantined for manager export/review, never applied).
  4. Verify `document_date` falls within an **open** `fiscal_year`.
  5. Recompute and validate `SUM(debit) == SUM(credit)` in document currency AND base currency (`hesabix-core::ledger`).
  6. Validate warehouse negative-inventory policy (`business_inventory_negative_policy`) and compute authoritative COGS (`FIFO`, `LIFO`, `WeightedAverage`).
  7. Allocate canonical sequential `code` using row-locked `SELECT ... FOR UPDATE` on `document_number_counters` honoring `business_document_numbering_settings` (`prefix`, `calendar_type: gregorian|jalali`, `date_format`, `separator`, `number_padding`, `reset_period`).
  8. Persist `document_code_mappings (business_id, document_id, provisional_code, canonical_code, mapped_at)`.
  9. Append row to `sync_changelog` with monotonic per-business `server_seq`.
  10. Save response in `sync_idempotency` and commit.

### 4. Client Reconciliation & Conflict Review Queue
- On `acked`: replace displayed `code` with `canonical_code`, keep `provisional_code` indexed for search (`R-17`), update `sync_state = 'synced'`, update local `server_version`.
- On `conflicted`: persist server snapshot + local payload + structured `ConflictReason` in local `sync_conflicts` table. Supported user resolutions:
  - `accept_server`: drop local mutation (after explicit confirmation).
  - `rebase_and_resubmit`: edit conflicting field (e.g., assign free SKU code, change warehouse/date, adjust qty) and enqueue a new `op_id` + `idempotency_key`.
  - `save_as_new_draft`: demote rejected posted invoice to an editable local draft so no customer line items are lost.
  - `export_payload`: export signed JSON bundle for accountant/admin review (essential when permissions were revoked).

### 5. Pull Protocol & Auto-Sync Triggers
- `GET /api/v2/sync/pull?after_seq=<cursor>&limit=500` returns ordered `sync_changelog` events + `next_seq` + `has_more` + optional snapshot bootstrap endpoint `POST /api/v2/sync/bootstrap` for fresh devices (paginated encrypted snapshot with watermark `snapshot_seq`).
- Auto-sync triggers: (a) OS connectivity restored, (b) app foregrounded/resumed, (c) debounced 2s after local write, (d) periodic 60s jittered timer while online, (e) manual "Sync Now" button, (f) SSE/WebSocket wake hint (`sync_available { business_id, server_seq }`).
- Backoff: exponential `1s -> 2s -> 4s ... -> 5m` with full jitter on network/5xx errors; stop immediately on `401` (refresh token first) or `403` membership-revoked (lock vault per `R-19`).

## Primary Sources

- Upstream `hesabix/arc`:
  - `adapters/db/models/document.py` (`(business_id, code)` unique constraint)
  - `adapters/db/models/document_numbering.py` & `docs/DOCUMENT_NUMBERING_SETTINGS_SCENARIO.md`
  - `adapters/db/models/warehouse_document.py` (`draft|posted|cancelled`)
  - `docs/INVOICE_ACCOUNTING_REVIEW.md` (double-entry rules)
  - `hesabixAPI/migrations/versions/20260416_000003_business_inventory_negative_policy.py` (negative inventory policy)
  - `hesabixAPI/adapters/db/models/check.py` (unique `check_number` & `sayad_code`)
- UUIDv7 RFC 9562 (`uuid` crate `v7` feature): `https://crates.io/crates/uuid`.
- Hybrid Logical Clocks (Kulkarni et al., 2014).

## Semantic Traps & Pitfalls

1. **Duplicate posting after TCP drop**: Server commits invoice, TCP drops before HTTP 200 reaches phone. Without `sync_idempotency` keyed by client-generated `idempotency_key`, retry posts two invoices. Always persist the idempotency response inside the **same** PostgreSQL transaction as the ledger insert.
2. **Orphaned foreign keys in batched push**: Client creates a new `Person` offline and immediately creates an `Invoice` referencing it. Without `depends_on_op_id` topological ordering (or server deferring child ops), invoice push fails with FK violation.
3. **Device clock manipulation / skew**: A laptop clock set to year 2030 could dominate HLC Tier 1 merges forever. Server MUST cap accepted client physical HLC to `now_utc + 5m` and stamp its own authoritative `server_seq`.
4. **Pull-before-push visual flicker**: Applying server pull rows over an entity that still has unacked `outbox_ops` makes the user's offline edits briefly disappear. Always push pending outbox first (or keep local dirty overlay projected above `server_snapshot` until acked).
5. **Re-opening a closed fiscal year silently**: Never allow offline sync to bypass fiscal year closing locks; reject to `sync_conflicts` with `ConflictReason::FiscalYearClosed`.
6. **Non-atomic provisional code remap**: If a receipt printed offline shows `OFF-A1B2-000042` and the client deletes that string upon remap, the cashier can never match the customer's paper receipt. Always keep `provisional_code` searchable and displayed alongside `canonical_code` in document history.
