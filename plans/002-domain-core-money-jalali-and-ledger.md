# Plan 002: Implement Pure Domain Core (`hesabix-core`) and v2 Wire DTOs (`hesabix-proto`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-core/ crates/hesabix-proto/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: HIGH
- **Depends on**: plans/001-workspace-scaffold-and-ci-foundation.md
- **Category**: migration
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

`hesabix-core` is the pure, zero-I/O accounting brain shared identically by the Axum server, the offline Android/Windows/Linux client, and the legacy PostgreSQL migrator. Sharing one exact implementation of UUIDv7 IDs, Hybrid Logical Clocks, `rust_decimal` fixed-point math, Jalali calendar conversion, balanced double-entry posting, FIFO/LIFO/WeightedAverage inventory costing, and RBAC guarantees zero divergence between offline client validation and server authority (`THREAT-MODEL.md` invariants `G1` and `G4`).

## Current state

- Plan 001 leaves `crates/hesabix-core` and `crates/hesabix-proto` as empty stubs under Rust Edition 2024 with `unsafe_code = "deny"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`.
- Inlined upstream `hesabix/arc` precision and domain specifications (from `hesabixAPI/adapters/db/models/` and `docs/INVOICE_ACCOUNTING_REVIEW.md`):
  - `DocumentLine`: `debit`/`credit` `NUMERIC(18,2)`, `quantity` `NUMERIC(18,6)`, `exchange_rate` `NUMERIC(24,10)` (`1 unit of doc currency = exchange_rate * base currency`), `debit_base`/`credit_base` `NUMERIC(24,6)`.
  - `InvoiceItemLine`: `quantity` `NUMERIC(18,6)`, `ledger_unit_cogs` `NUMERIC(18,6)`, `ledger_line_cogs` `NUMERIC(18,2)`, `ledger_line_gross_profit` `NUMERIC(18,2)`, `ledger_recognition_event` (`warehouse_document_posting | sales_invoice_document`).
  - `Currency`: `decimal_places` (`0` for IRR/Toman, `2` for USD/EUR), `round_monetary_amounts: bool`. `MC = OFF` when a business has only `default_currency_id`.
  - `FiscalYear`: `start_date`, `end_date`, `is_last`, `inventory_valuation_method` (`FIFO | LIFO | WeightedAverage`).
  - `INVOICE_SALES` double-entry posting: Dr Person (`10401`, `total_with_tax`) + Dr Sales Discount (`50003`, `discount`) = Cr Revenue (`50001`, `gross`) + Cr Output Tax (`20101`, `tax`), where `net = gross - discount` and `total_with_tax = net + tax`. Optional installment unrealized interest and salesperson commission lines keep zero-sum balance.
  - `INVOICE_SALES_RETURN` reversal: Dr Sales Return (`50002`, `gross`) + Dr Output Tax (`20101`, `tax`) = Cr Person (`10401`, `total_with_tax`) + Cr Sales Discount (`50003`, `discount`).
  - `PersonType`: `CUSTOMER`, `MARKETER`, `EMPLOYEE`, `SUPPLIER`, `PARTNER`, `SELLER`, `SHAREHOLDER`.
  - `ProductItemType`: `PRODUCT`, `SERVICE`.
  - `BusinessType`: `COMPANY`, `SHOP`, `STORE`, `UNION`, `CLUB`, `INSTITUTE`, `INDIVIDUAL`; `BusinessField`: `MANUFACTURING`, `TRADING`, `SERVICE`, `OTHER`.
  - `WarehouseDocType`: `receipt | issue | transfer | production_in | production_out | adjustment`; `WarehouseDocStatus`: `draft | posted | cancelled`.
  - `DocumentNumberingSetting`: `prefix`, `include_date`, `calendar_type` (`gregorian | jalali`), `date_format`, `separator`, `start_number`, `number_padding`, `reset_period`, `custom_format`.
- Zero `f32`/`f64` allowed anywhere in `hesabix-core` or `hesabix-proto` (`R-01`). All JSON decimals serialize as normalized base-10 strings (`ADR-003`).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Test core + proto | `cargo test -p hesabix-core -p hesabix-proto` | all tests pass |
| Clippy | `cargo clippy -p hesabix-core -p hesabix-proto --all-targets -- -D warnings` | exit 0 |
| Float ban check | `grep -rnE '\b(f32|f64)\b' crates/hesabix-core/src crates/hesabix-proto/src` | no matches |

## Scope

**In scope**:
- `Cargo.toml` (only adding `proptest`, `thiserror`, `jalali-calendar` or `icu_calendar` / `parsidate`, `chrono`, `uuid` v7, `rust_decimal` workspace deps)
- `crates/hesabix-core/Cargo.toml`
- `crates/hesabix-core/src/{lib,error,ids,hlc,money,text,calendar,rbac,entities,ledger,inventory,invoice,numbering}.rs`
- `crates/hesabix-core/tests/{jalali_parity,ledger_props,inventory_costing,invoice_posting}.rs`
- `crates/hesabix-core/tests/fixtures/` (golden Jalali 1300–1500 SH CSV & Python `Decimal` rounding fixtures)
- `crates/hesabix-proto/Cargo.toml`
- `crates/hesabix-proto/src/{lib,envelope,i18n,auth,accounting,sync}.rs`
- `plans/README.md` (status row for 002 only)

**Out of scope**:
- Database drivers (`sqlx`, `rusqlite`), HTTP servers (`axum`), UI (`dioxus`), crypto password hashing (`argon2`, `bcrypt`). Keep both crates 100% pure, fast, and WASM/Android-friendly.

## Git workflow

- Branch: `feat/002-domain-core-proto`
- Conventional commits per module group; do NOT push unless instructed.

## Steps

### Step 1: Implement `error.rs`, `ids.rs`, `hlc.rs`, and `text.rs`

- `error.rs`: `DomainError` (`thiserror::Error`) covering arithmetic overflow, unbalanced document, closed fiscal year, negative inventory violation, invalid Jalali date, invalid numeral, invalid provisional code, unauthorized permission, invalid transition.
- `ids.rs`: `define_id!` macro generating strongly typed `UUIDv7` newtypes (`BusinessId`, `UserId`, `FiscalYearId`, `AccountId`, `DocumentId`, `DocumentLineId`, `InvoiceItemLineId`, `PersonId`, `PersonGroupId`, `ProductId`, `CategoryId`, `WarehouseId`, `WarehouseDocumentId`, `BankAccountId`, `CashRegisterId`, `PettyCashId`, `CheckId`, `CurrencyId`, `ProjectId`, `OpId`, `IdempotencyKey`, `DeviceId`) with `serde`, `Display`, `FromStr`, `new_v7()`.
- `hlc.rs`: `Hlc { physical_ms: u64, logical: u16, node_id: u64 }` with `tick(now_ms)`, `receive(remote, now_ms)`, `clamp_to_max_skew(server_ms, max_skew_ms)` (`+5 minutes` default per `ADR-004`), total ordering (`Ord`), and canonical lexicographic string encoding.
- `text.rs`: `normalize_digits` (`۰-۹`/`٠-٩` -> `0-9`), `normalize_persian_text` (`ي` -> `ی`, `ك` -> `ک`, **preserving ZWNJ `U+200C`**), and `search_fold` (optionally stripping ZWNJ for forgiving FTS matching).

**Verify**: `cargo test -p hesabix-core --lib ids hlc text` → all pass.

### Step 2: Implement `money.rs` and `calendar.rs` (with Jalali golden parity fixture)

- `money.rs`: Newtypes `Money`, `BaseMoney`, `Quantity`, `ExchangeRate` wrapping `rust_decimal::Decimal` with checked arithmetic (`checked_add`, `checked_sub`, `checked_mul`, `checked_div`), currency rounding (`round_for_currency(decimal_places, strategy)`), `to_base(rate, base_decimal_places)` handling trailing-zero normalization to avoid premature overflow on large IRR × `NUMERIC(24,10)` FX products, and string-only `serde` serialization (`rust_decimal::serde::str`).
- `calendar.rs`: Select the Jalali crate (`icu_calendar`, `jalali-calendar`, or `parsidate`) ONLY after testing every day from `1300-01-01` SH through `1500-12-29/30` SH against a Python `jdatetime` golden CSV fixture (`tests/fixtures/jalali_1300_1500.csv`). Include `add_jalali_years_clamped` (`1403/12/30` + 1 year -> `1404/12/29`), Persian month/weekday names, and `CalendarType` (`Gregorian | Jalali`).

**Verify**: `cargo test -p hesabix-core --test jalali_parity` → 0 day mismatches across 200+ Jalali years.

### Step 3: Implement `rbac.rs`, `entities.rs`, and `numbering.rs`

- `rbac.rs`: `PermissionFlag` enum, `PermissionSet` (typed map replacing legacy untyped JSON), `membership_is_active(expires_at, now_utc)`.
- `entities.rs`: Pure Rust enums/structs for `Business`, `BusinessType`, `BusinessField`, `FiscalYear`, `InventoryValuationMethod`, `Currency`, `Account`, `Person`, `PersonType`, `Product`, `ProductItemType`, `Warehouse`, `WarehouseDocType`, `WarehouseDocStatus`, `Check` (with `SayadCode` format validator). Include `Business::is_multi_currency(&self, secondary_currency_count: usize) -> bool`.
- `numbering.rs`: `DocumentNumberingSetting`, `format_canonical_code(setting, date, seq)`, `ProvisionalCode` (`OFF-<device_short>-<seq:06>`) with strict parser/validator and round-trip tests.

**Verify**: `cargo test -p hesabix-core --lib rbac entities numbering` → all pass.

### Step 4: Implement `ledger.rs`, `invoice.rs`, and `inventory.rs`

- `ledger.rs`: `JournalDocument`, `DocumentLine`, `validate_balanced_document` checking: non-empty lines, non-negative `debit`/`credit`, not both debit and credit positive on one line (unless explicitly allowed), `SUM(debit) == SUM(credit)` in document currency AND `SUM(debit_base) == SUM(credit_base)` in base currency, `document_date` inside `FiscalYear`, `MC = OFF` rate forced to `1`.
- `invoice.rs`: `build_invoice_posting(input, account_map, currency, rate, negative_policy)` covering all 7 invoice kinds (`Sales`, `Purchase`, `SalesReturn`, `PurchaseReturn`, `DirectConsumption`, `Waste`, `Production`), discounts, taxes, installment unrealized interest, salesperson commissions, and purchase price snapshots, always producing balanced `JournalDocument`s.
- `inventory.rs`: Pure COGS/Kardex engine supporting `FIFO`, `LIFO`, and `WeightedAverage`, returning `KardexLedger`, `InventoryLot` updates, `ledger_unit_cogs`, `ledger_line_cogs`, and rejecting negative stock when `allow_negative == false`.

**Verify**: `cargo test -p hesabix-core --test ledger_props --test inventory_costing --test invoice_posting` → all pass.

### Step 5: Implement `hesabix-proto` v2 wire DTOs

Define `serde`-serializable `snake_case` DTOs (`utoipa::ToSchema` optional feature `openapi`):
- `envelope.rs`: `ApiSuccess<T>`, `ApiError { error_code, message_key, message, details, request_id }`, `PageRequest`, `PageResponse<T>`.
- `i18n.rs`: `Locale` (`Fa | En`), `MessageKey` enum with embedded `fa`/`en` lookups (zero missing keys enforced by exhaustive `match`).
- `auth.rs`, `accounting.rs`, `sync.rs`: Request/response DTOs including `SyncPushRequest`, `SyncPushResponse`, `OutboxOpDto`, `OpOutcome` (`Acked { server_seq, canonical_code, server_version } | Duplicate { prior_outcome } | Conflicted { reason, server_snapshot }`), `SyncPullResponse`, `ConflictReason`, `ConflictResolution`.

**Verify**: `cargo test -p hesabix-proto && cargo clippy -p hesabix-core -p hesabix-proto --all-targets -- -D warnings && ! grep -rnE '\b(f32|f64)\b' crates/hesabix-core/src crates/hesabix-proto/src` → exit 0.

## Test plan

- `proptest` property tests in `crates/hesabix-core/tests/ledger_props.rs` (1,000+ random multi-line invoices, discounts, taxes, IRR/USD FX rates confirming exact balance or clean `ArithmeticOverflow` — never panic, never silent imbalance).
- `jalali_parity.rs`: every day `1300–1500 SH` verified against Python `jdatetime` golden fixture + leap-year clamping.
- `inventory_costing.rs`: deterministic hand-computed test vectors for `FIFO`, `LIFO`, and `WeightedAverage`, including partial lot consumption, returns, and strict negative-stock rejection.
- `invoice_posting.rs`: exact verification of `INVOICE_SALES` and `INVOICE_SALES_RETURN` account lines matching `docs/INVOICE_ACCOUNTING_REVIEW.md`.
- `hesabix-proto` JSON round-trip tests proving decimals serialize as JSON strings (`"12500.50"`), never JSON floats.

## Done criteria

- [ ] `cargo test -p hesabix-core -p hesabix-proto` exits 0 including all 4 integration test suites.
- [ ] `grep -rnE '\b(f32|f64)\b' crates/hesabix-core/src crates/hesabix-proto/src` returns empty.
- [ ] `jalali_parity` verifies 100% match across 1300–1500 SH with zero mismatches.
- [ ] `cargo clippy -p hesabix-core -p hesabix-proto --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `002` updated to `DONE`.

## STOP conditions

- Rounding strategy (`MidpointNearestEven` vs `MidpointAwayFromZero`) for legacy tax lines is unresolved by owner (Open Question #3 in `rust/MAP.md`) — default to asking rather than guessing if upstream test fixtures disagree.
- No candidate Jalali crate matches Python `jdatetime` across 1300–1500 SH without patching.
- Large IRR × `NUMERIC(24,10)` test vectors overflow `rust_decimal` and require introducing `bigdecimal` for intermediate products.

## Maintenance notes

- Every new plugin in Wave 3+ imports IDs, `Money`, `Hlc`, and `MessageKey` from `hesabix-core`/`hesabix-proto` rather than duplicating types.
- Any change to `SyncPushRequest` or `OutboxOpDto` must bump `sync_protocol_version` in `hesabix-proto` and remain backwards-compatible for queued offline client outboxes!
