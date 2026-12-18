# Plan 008: Implement Core Accounting Pre-Beta Screens in `hesabix-app`

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-app/src/screens/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: L
- **Risk**: MED
- **Depends on**: plans/007-pure-rust-ui-shell-rtl-and-offline-ux.md
- **Category**: migration
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

This plan turns the Dioxus 0.7 shell from Plan 007 into a fully usable, **offline-first Core Accounting Pre-Beta application** across **Android, Windows, and Linux**. Users can run day-to-day invoicing, POS quick sales, inventory/warehouse operations, treasury, journal entries, and core financial reports seamlessly with zero internet connection, with every change safely queued in SQLCipher and automatically synchronized on reconnect.

## Current state

- Plan 007 delivers `nav_shell`, `bidi_text`, `money_input`, `jalali_date_picker`, `data_table`, `sync_banner`, `conflict_drawer`, `lock`, and `app_state` wired to `hesabix-local-db` + `hesabix-sync`.
- Upstream feature parity reference: `hesabixUI/hesabix_ui/lib/pages/` (business dashboard, accounts, persons, products, warehouses, invoices, quick sales, treasury, journal docs, reports, settings).
- Mandatory UX rules:
  - **`MC = OFF` zero friction (`R-03`)**: Hide currency/FX rate inputs across invoices, receipts/payments, and reports when the active business has only `default_currency_id`.
  - **Provisional offline code badge (`R-17`)**: Any offline-created document displays its `OFF-<device_short>-<seq>` badge with a subtle "Pending Sync" indicator until remapped; once synced, both `canonical_code` and searchable `provisional_code` remain visible in detail/history views.
  - **Local-first responsiveness (`ADR-012`)**: Cold start to cached dashboard `< 1.0 s`; local writes commit + return control in `< 20 ms`.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Check app | `cargo check -p hesabix-app` | exit 0 |
| Test viewmodels/flows | `cargo test -p hesabix-app` | all pass |
| Clippy | `cargo clippy -p hesabix-app --all-targets -- -D warnings` | exit 0 |
| Build desktop release | `dx bundle --release --platform desktop` | exit 0 |

## Scope

**In scope**:
- `crates/hesabix-app/src/routes.rs` (register all pre-beta routes)
- `crates/hesabix-app/src/screens/{mod,auth,business_switcher,dashboard,accounts,persons,products,warehouses,invoices,quick_sale,treasury,journal_docs,reports,settings_sync}.rs`
- `crates/hesabix-app/src/print_pdf.rs` (local offline PDF/receipt generator honoring RTL + provisional code watermark)
- `crates/hesabix-app/tests/core_flows.rs` (headless viewmodel tests driving `hesabix-local-db` + `hesabix-sync`)
- `plans/README.md` (status row for 008 only)

**Out of scope**:
- Wave 3–6 plugin screens (Tax/Moadian, CRM, Payroll, Fixed Assets, Office Automation, AI Chat, Admin Console — Plan 012)
- Server API modifications (if a missing endpoint is discovered, log it as a STOP condition)

## Git workflow

- Branch: `feat/008-core-accounting-screens`
- Conventional commits per screen group; do NOT push unless instructed.

## Steps

### Step 1: Implement Auth, Business Switcher, and Dashboard screens

- `auth.rs`: Server URL configuration (custom self-hosted HTTPS URL support, validating `https://` unless explicitly dev loopback), Login/Register, headless Linux local vault passphrase setup prompt (`ADR-006`).
- `business_switcher.rs`: Create/select active business, manage member list & expiration badges (online), warn before voluntary logout if `pending_ops_count > 0`, handle forced `MembershipRevoked` lock screen with `export_payload` recovery (`R-19`).
- `dashboard.rs`: Today's sales, cash/bank balances, receivables/payables KPIs computed locally from SQLCipher (zero network spinner!), pending outbox count, recent documents, quick action shortcuts.

**Verify**: `cargo check -p hesabix-app` exits 0.

### Step 2: Implement Master Data screens (Chart of Accounts, Persons, Products, Warehouses)

- `accounts.rs`: hierarchical Chart of Accounts tree, create/edit account metadata (Tier 1 HLC merge, unique-code collision surfaced via Conflict Drawer).
- `persons.rs`: paginated FTS5-searchable list, person groups, create/edit all 7 `PersonType` roles, ledger balance summary.
- `products.rs`: categories, product/service catalog (`PRODUCT` vs `SERVICE`), barcode field, pricing/tax defaults, FTS5 search (`< 50 ms` across 50k items).
- `warehouses.rs`: warehouses/locations list, stock on hand, draft/post/cancel warehouse documents (`receipt`, `issue`, `transfer`, `adjustment`) with offline provisional code.

**Verify**: `cargo test -p hesabix-app --lib` passes.

### Step 3: Implement Invoices, Quick Sale POS, Treasury & Journal Documents

- `invoices.rs`: all Core invoice types (Sales, Purchase, Sales Return, Purchase Return) with real-time `hesabix_core::invoice` totals, discounts, tax, `MC = OFF` hidden FX fields, offline creation with `OFF-...` badge, and draft/post workflow.
- `quick_sale.rs`: touch-friendly Android/tablet & keyboard-driven desktop POS layout committing sales in `< 20 ms` offline + printing thermal/A4 receipt with provisional code note.
- `treasury.rs`: bank accounts (Sheba/card `<bdi>` formatted), cash registers, petty cash, checks (unique `check_number`/`sayad_code` validation), receipts, payments, internal transfers.
- `journal_docs.rs`: manual multi-line journal entry editor showing live `SUM(debit) - SUM(credit)` balance bar (blocks posting unless exactly zero in doc and base currency!).
- `print_pdf.rs`: local offline receipt/invoice PDF export with sanitized filename (`S5 I4`) and clear "Provisional Offline Number" label when unsynced.

**Verify**: `cargo test -p hesabix-app --test core_flows` passes.

### Step 4: Implement Core Reports and Settings / Sync Inspector

- `reports.rs`: Trial Balance, Account Ledger (per account/person), Kardex (per product/warehouse with FIFO/LIFO/WeightedAverage COGS), CSV export (with formula-injection escaping `S5 I4`).
- `settings_sync.rs`: Locale (`fa` RTL / `en` LTR), theme (light/dark), calendar (`jalali`/`gregorian`), fiscal year selector, numbering preview, local PIN/biometric lock toggle, **Sync Inspector** (outbox queue list, last sync timestamp, error log redacted of secrets, manual Sync Now, Conflict Review Queue shortcut, encrypted local backup export).

**Verify**: `cargo clippy -p hesabix-app --all-targets -- -D warnings && cargo test -p hesabix-app` → exits 0.

## Test plan

- `core_flows.rs` (running headless viewmodel actions directly against temporary SQLCipher DB):
  - Offline create Person -> Product -> Sales Invoice (`MC = OFF` and `MC = ON`) -> Receipt -> verify Trial Balance nets to zero locally and `outbox_ops` queues topologically ordered ops with `depends_on_op_id`.
  - Simulate sync ack remapping `OFF-DEV1-000001` -> `INV-1405-0001` -> assert searching `"OFF-DEV1-000001"` still finds the invoice!
  - Simulate `ConflictReason::UniqueKeyCollision` -> assert conflict appears in Conflict Drawer state and resolves cleanly.
  - Voluntary logout with `pending_ops_count > 0` -> assert guard blocks silent wipe until confirmed.

## Done criteria

- [ ] All 14 screen modules implemented and routed in `crates/hesabix-app/src/routes.rs`.
- [ ] `core_flows.rs` and `ui_helpers.rs` pass.
- [ ] Zero hardcoded untranslated strings; all copy flows through `MessageKey`.
- [ ] Zero `f32`/`f64` inside screen calculations (use `hesabix_core::money`).
- [ ] `cargo clippy -p hesabix-app --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `008` updated to `DONE`.

## STOP conditions

- Any required screen operation lacks a corresponding `/api/v2/*` endpoint from Plan 005 or sync codec in Plan 006.
- Cold start or 50k FTS5 search materially misses `ADR-012` budgets (`> 2x` regression) — pause and profile before shipping.

## Maintenance notes

- Keep screen business logic inside testable Rust viewmodel structs separate from `rsx!` templates so core flows stay unit-testable without a WebView.
- Verify Android soft-keyboard viewport resize (`adjustResize`) and thermal printer paper widths (`58mm`/`80mm`) on real pre-beta test devices.
