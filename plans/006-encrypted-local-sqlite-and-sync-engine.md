# Plan 006: Implement Encrypted Local SQLCipher DB (`hesabix-local-db`) and Offline Sync Engine (`hesabix-sync`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-local-db/ crates/hesabix-sync/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: plans/002-domain-core-money-jalali-and-ledger.md, plans/005-axum-v2-core-accounting-api.md
- **Category**: migration
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

This plan implements the heart of Hesabix v2's offline-first guarantee across **Android, Windows, and Linux** (`ADR-006`, `ADR-007`, `THREAT-MODEL.md` surfaces `S3` and `S4`). Every user action commits locally in `< 20 ms` into an AES-256 encrypted SQLCipher database with zero plaintext fallback, and automatically synchronizes with `hesabix-server` when connectivity returns — preserving double-entry integrity, provisional-to-canonical document numbers, and zero silent data loss.

## Current state

- Plans `002` and `005` provide `hesabix-core`, `hesabix-proto`, and the running `/api/v2/sync/*` contract (`push`, `pull`, `bootstrap`, `conflicts`, `events`).
- `crates/hesabix-local-db` and `crates/hesabix-sync` are currently stub crates.
- Mandatory invariants from `rust/RULES.md` and `rust/research/offline-storage-sqlcipher.md`:
  - `rusqlite` with **`bundled-sqlcipher-vendored-openssl`** (SQLite3MC documented strictly as contingency fallback via superseding ADR if Android OpenSSL cross-compile fails CI).
  - **`PRAGMA key = "x'<64-hex-chars>'";` MUST be statement #1** on every opened connection BEFORE `PRAGMA journal_mode = WAL;`, followed immediately by `SELECT count(*) FROM sqlite_master;`, `PRAGMA foreign_keys = ON;`, `PRAGMA secure_delete = ON;`, `PRAGMA temp_store = MEMORY;`, `PRAGMA busy_timeout = 5000;`.
  - Money/qty/rates stored as normalized decimal `TEXT` (never SQLite `REAL`).
  - One isolated DB file per `(user_id, business_id)` (`0700` dir / `0600` files on Unix; Android `noBackupFilesDir`; Windows `%LOCALAPPDATA%\Hesabix\vault\`).
  - Key wrapping: Android Keystore, Windows DPAPI, Linux Secret Service (`oo7`/`keyring`) with mandatory Argon2id local passphrase fallback when no keyring daemon exists (never plaintext key files!).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Test local DB + sync | `cargo test -p hesabix-local-db -p hesabix-sync` | all pass |
| Clippy | `cargo clippy -p hesabix-local-db -p hesabix-sync --all-targets -- -D warnings` | exit 0 |
| Plaintext/REAL check | `grep -rnE '\bREAL\b' crates/hesabix-local-db/migrations` | no matches |

## Scope

**In scope**:
- `crates/hesabix-local-db/Cargo.toml`
- `crates/hesabix-local-db/migrations/0001_initial_local_schema.sql`
- `crates/hesabix-local-db/src/{lib,error,paths,key_store,pool,migrations,fts,repo,wipe}.rs`
- `crates/hesabix-local-db/tests/{encryption_at_rest,wrong_key_rejected,wipe_lifecycle,fts_persian}.rs`
- `crates/hesabix-sync/Cargo.toml`
- `crates/hesabix-sync/src/{lib,error,outbox,connectivity,client,engine,merge,conflicts,worker,status}.rs`
- `crates/hesabix-sync/tests/{offline_queue_replay,disconnect_recovery,provisional_remap,conflict_resolution}.rs`
- `plans/README.md` (status row for 006 only)

**Out of scope**:
- Dioxus UI components (Plans 007 and 008)
- Android Gradle / Kotlin Keystore bridge wiring (stub trait impl for Android compiled cleanly behind `#[cfg(target_os = "android")]`, completed in Plan 007)

## Git workflow

- Branch: `feat/006-sqlcipher-and-sync-engine`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Implement `hesabix-local-db` encryption, keystore, and connection pool

- `paths.rs`: cross-platform vault path builder enforcing `0700` dir / `0600` file permissions on Unix.
- `key_store.rs`: `DbKeyProvider` trait with implementations for Linux Secret Service (`keyring` / `oo7`) + Argon2id passphrase fallback, Windows DPAPI/Credential Manager, and Android Keystore trait adapter (`#[cfg(target_os = "android")]`). Fails closed if key unavailable (`R-15`, `S4 I2`).
- `pool.rs`: single serialized writer actor/connection + bounded read-only WAL connections; **every** connection executes `init_cipher_conn(conn, &dek)` running `PRAGMA key = "x'<hex>'";` statement #1 -> `cipher_compatibility = 4` -> `SELECT count(*) FROM sqlite_master;` -> `foreign_keys = ON` -> `WAL` -> `secure_delete = ON` -> `temp_store = MEMORY` -> `busy_timeout = 5000`.
- `wipe.rs`: closes handles, executes `PRAGMA wal_checkpoint(TRUNCATE);`, deletes `.db`, `.db-wal`, `.db-shm`, and removes the DEK from `DbKeyProvider` (`R-19`).

**Verify**: `cargo test -p hesabix-local-db --test encryption_at_rest --test wrong_key_rejected --test wipe_lifecycle` → confirms DB file bytes contain no plaintext markers, wrong key fails immediately, and wipe removes `.db`, `.db-wal`, `.db-shm`.

### Step 2: Implement local mirror schema, FTS5 Persian search, and local repositories

- `0001_initial_local_schema.sql`: mirrors all Core Accounting tables using UUIDv7 `TEXT` PKs and normalized decimal `TEXT` columns, plus:
  - `sync_meta` (`business_id`, `device_id`, `device_short`, `last_server_seq`, `last_sync_at`, `hlc_*`).
  - `local_device_counters` (`doc_type` PK, `next_seq`).
  - `outbox_ops` (`op_id`, `idempotency_key`, `entity_type`, `entity_id`, `op_kind`, `tier`, `base_version`, `hlc_*`, `depends_on_op_id`, `payload_json`, `status`, `retry_count`, `next_retry_at`, `last_error`).
  - `document_code_mappings` (`document_id`, `provisional_code`, `canonical_code`, `mapped_at`).
  - `sync_conflicts` (`conflict_id`, `op_id`, `entity_type`, `entity_id`, `reason`, `local_payload_json`, `server_snapshot_json`, `resolved_at`, `resolution`).
  - `fts_persons` and `fts_products` FTS5 virtual tables storing ZWNJ-folded search keys (`hesabix_core::text::search_fold`).
- `repo.rs`: atomic write helper `commit_local_mutation_with_outbox(...)` writing both projection + `provisional_code` (for Tier 2 creates) + `outbox_ops` in **one** transaction.

**Verify**: `cargo test -p hesabix-local-db --test fts_persian` → 50,000-row FTS5 benchmark/test completes `< 50 ms` per query on desktop dev build and finds Persian text both with and without ZWNJ / Arabic `ي`/`ك` variants.

### Step 3: Implement `hesabix-sync` engine, conflict resolver, and auto-sync worker

- `outbox.rs`: FIFO/DAG selector respecting `depends_on_op_id` and retry backoff timestamps.
- `client.rs`: HTTPS client using `reqwest` (`rustls`), bearer JWT auto-refresh, `/api/v2/sync/{push,pull,bootstrap,conflicts}` + optional SSE wake listener.
- `engine.rs` & `merge.rs`:
  - **Push first, then Pull** to prevent dirty local edits flickering under stale server snapshots.
  - On `Acked`: update local entity `server_version`, swap displayed `code` to `canonical_code`, preserve `provisional_code` in both `documents` and `document_code_mappings` (`R-17`).
  - On `Duplicate`: treat identically to `Acked` (network retry recovery).
  - On `Conflicted`: save to `sync_conflicts` with structured `ConflictReason`; mark outbox item `conflicted` (never delete user payload!).
  - Pull cursor loop updating `sync_meta.last_server_seq` atomically per page, skipping overwrites on entities with active local dirty `outbox_ops` until pushed/resolved.
- `conflicts.rs`: `accept_server`, `rebase_and_resubmit`, `save_as_new_draft`, `export_payload`.
- `worker.rs`: Tokio background actor watching connectivity events, app resume notifications, 2s debounced local-write channel, 60s jittered timer, and SSE hints, with exponential backoff `1s -> 2s -> ... -> 5m` + full jitter. Halts cleanly on `403` membership-revoked and notifies UI to lock/wipe vault (`R-19`).
- `status.rs`: `SyncStatus` watch channel (`Offline`, `OnlineIdle`, `Syncing { pushed, pulled }`, `Backoff { retry_at }`, `ConflictsPending(usize)`, `AuthRequired`, `MembershipRevoked`) + `pending_ops_count`.

**Verify**: `cargo test -p hesabix-sync && cargo clippy -p hesabix-local-db -p hesabix-sync --all-targets -- -D warnings` → all exit 0.

## Test plan

- `encryption_at_rest.rs`: insert secret sentinel `"SECRET_SAYAD_99887766"`, checkpoint WAL, scan raw bytes of `.db` and `.db-wal` -> assert 0 plaintext occurrences.
- `wrong_key_rejected.rs`: open encrypted vault with flipped 1-bit DEK -> must error immediately, never corrupt or recreate file.
- `wipe_lifecycle.rs`: wipe vault -> confirm `.db`, `.db-wal`, `.db-shm` removed and keystore DEK deleted.
- `offline_queue_replay.rs` & `disconnect_recovery.rs`: spin up real in-process `hesabix-server` router (against test PG or mock HTTP boundary), cut network mid-POST after server commit, reconnect -> assert **exact 1** server document, `provisional_code` mapped to canonical code, `provisional_code` still searchable, zero duplicate postings.
- `conflict_resolution.rs`: exercise `accept_server`, `rebase_and_resubmit`, `save_as_new_draft`, `export_payload`, and `403` revocation transition.

## Done criteria

- [ ] All 8 integration test suites across `hesabix-local-db` and `hesabix-sync` pass.
- [ ] `grep -rnE '\bREAL\b' crates/hesabix-local-db/migrations` returns no matches.
- [ ] 50,000-row FTS5 search test completes `< 50 ms` on dev machine.
- [ ] `cargo clippy -p hesabix-local-db -p hesabix-sync --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `006` updated to `DONE`.

## STOP conditions

- `bundled-sqlcipher-vendored-openssl` fails to compile in the target environment after two targeted fixes (report error and evaluate SQLite3MC contingency ADR — NEVER switch to plaintext SQLite!).
- Any connection path bypasses `init_cipher_conn`.

## Maintenance notes

- Always run `PRAGMA wal_checkpoint(PASSIVE);` periodically on mobile apps moving to background to bound WAL disk growth.
- Wave 3–6 plugins register local table migrations and `PluginSyncCodec` handlers through `hesabix-plugin-sdk` (Plan 012).
