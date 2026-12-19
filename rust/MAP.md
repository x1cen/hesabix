# Hesabix v2 Whole-App Rewrite Map (`rust/MAP.md`)

**Goal**: Rewrite [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc) (Python/FastAPI + Dart/Flutter, 173 API routers, 159 DB models, 248 Alembic migrations) into a 100% pure-Rust stack targeting **Linux Server**, **Android**, **Windows**, and **Linux Desktop**, featuring a greenfield `/api/v2/*` API, UUIDv7 + HLC, PostgreSQL RLS, encrypted SQLCipher offline storage, accounting-safe hybrid auto-sync, pure Argon2id auth (`ADR-015`, no legacy migration), and attested GitHub Actions pre-beta releases (`v0.1.0-beta.N`).

**Pre-Beta Definition of Done**:
- Plans `001` through `011` marked `DONE` in [../plans/README.md](../plans/README.md).
- All Wave 0–2 crates compile cleanly with `cargo clippy --workspace --all-targets -- -D warnings` and pass unit, RLS isolation, accounting parity, and offline sync replay tests.
- Every `G1`–`G8` invariant in [../THREAT-MODEL.md](../THREAT-MODEL.md) verified.
- GitHub Actions produces pre-beta release artifacts for Server (Linux x86_64/arm64 + container), Windows (`.msi`/`.exe`), Linux (`.AppImage`/`.deb`/`.tar.gz`), and Android (`.apk`/`.aab` with 16KB page alignment).
- Line-by-line audit of all 173 upstream `hesabix/arc` routers and 195 UI pages is maintained in [../docs/PARITY_AUDIT.md](../docs/PARITY_AUDIT.md); the redesigned Neo-Fintech Android Compose UI specification is in [../docs/ANDROID_UI_SKILL_SPEC.md](../docs/ANDROID_UI_SKILL_SPEC.md).

## ADR Index ([DECISIONS.md](DECISIONS.md))

| ADR | Title | Status |
|---|---|---|
| ADR-001 | Greenfield Pure Rust Workspace & Rewrite Scope | accepted |
| ADR-002 | Cross-Platform 100% Pure Rust UI Framework — Dioxus 0.7 (Wry/WebView) | accepted |
| ADR-003 | Greenfield `/api/v2/*` REST & Sync API Design | accepted |
| ADR-004 | Primary Keys (`UUIDv7`) & Distributed Ordering (`HLC`) | accepted |
| ADR-005 | Exact Base-10 Financial Math (`rust_decimal::Decimal`) & Currency Rounding | accepted |
| ADR-006 | Encrypted Local Database — SQLite + SQLCipher | accepted |
| ADR-007 | Accounting-Safe Hybrid Offline Sync Protocol | accepted |
| ADR-008 | PostgreSQL v2 Storage & Row-Level Security (RLS) Multi-Tenancy | accepted |
| ADR-009 | Authentication, Session Rotation, Pure Argon2id & SSRF-Safe Egress | accepted |
| ADR-010 | Jalali (Shamsi) Calendar, Timezones & Bilingual i18n | accepted |
| ADR-011 | Legacy Hesabix Arc PostgreSQL Migration Strategy | superseded by ADR-015 |
| ADR-012 | Target Platforms, MSRV, Android 16KB Alignment & Performance Budgets | accepted |
| ADR-013 | GitHub Actions CI/CD, Pre-Beta Release Packaging & Supply-Chain Hardening | accepted |
| ADR-014 | Post-Pre-Beta Modular Plugin Architecture (`hesabix-plugin-sdk`) | accepted |
| ADR-015 | Pure Greenfield Implementation (No Legacy Migration) | accepted |

## Research Memos

- [research/ui-framework.md](research/ui-framework.md) — Dioxus 0.7 vs Tauri v2 vs Slint vs Flutter+FFI (RTL, WebViews, packaging)
- [research/offline-storage-sqlcipher.md](research/offline-storage-sqlcipher.md) — SQLCipher, OS keystores, Android 16KB alignment, SQLite3MC contingency
- [research/accounting-sync-engine.md](research/accounting-sync-engine.md) — UUIDv7/HLC, two-tier hybrid sync, provisional numbering, conflict queue
- [research/jalali-and-fixed-point.md](research/jalali-and-fixed-point.md) — `rust_decimal` precision, currency rounding, Jalali crates, numeral normalization
- [research/legacy-pg-migration.md](research/legacy-pg-migration.md) — `legacy_id_map`, hash migration, permission normalization, trial-balance parity
- [research/ci-release-and-supply-chain.md](research/ci-release-and-supply-chain.md) — GitHub Actions matrix, signing, SBOM, provenance attestations

---

## Complete Legacy Router-to-Rust Wave Mapping (173 / 173 Routers Accounted)

Per `rust-anything/whole-app.md`, each unit starts `open` / `unclaimed`. A session claims one unit (recording session ID + UTC timestamp) before editing, and marks `done` only when its plan's done criteria pass.

### Wave 0 — Workspace Foundation & Pure Domain (Pre-Beta)

| Unit | Legacy Scope | Target Rust Crate | Plan | State | Claim |
|---|---|---|---|---|---|
| `w0-workspace` | Repo scaffold, lints, `deny.toml`, CI baseline | workspace root | [001](../plans/001-workspace-scaffold-and-ci-foundation.md) | done | pre-beta |
| `w0-core-proto` | Core accounting math, Jalali, double-entry engine, inventory costing, RBAC, v2 DTOs | `hesabix-core`, `hesabix-proto` | [002](../plans/002-domain-core-money-jalali-and-ledger.md) | done | pre-beta |

### Wave 1 — Core Accounting Backend (Pre-Beta — 49 routers)

| Unit | Router Count | Upstream `hesabixAPI/app/main.py` Routers | Target Rust Crate | Plan | State | Claim |
|---|---|---|---|---|---|---|
| `w1-db-pg` | 0 | (Schema/RLS foundation for core models: `business`, `fiscal_year`, `account`, `document`, `document_line`, `invoice_item_line`, `person`, `person_group`, `product`, `category`, `warehouse*`, `inventory_lot`, `bank_account`, `cash_register`, `petty_cash`, `check`, `currency`, `document_numbering`, `user`, `api_key`, `business_permission`, `activity_log`) | `hesabix-db-pg` | [003](../plans/003-postgres-v2-schema-rls-and-storage.md) | done | pre-beta |
| `w1-auth-egress` | 3 | `health_router`, `auth_router`, `users_router` | `hesabix-auth`, `hesabix-server` | [004](../plans/004-auth-rbac-security-and-egress.md) | done | pre-beta |
| `w1-biz-settings` | 6 | `businesses_router`, `business_dashboard_router`, `business_data_table_settings_router`, `profile_dashboard_router`, `business_users_router`, `system_branding_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-currency-fiscal` | 5 | `currencies_router`, `fiscal_years_router`, `document_numbering_router`, `document_code_reservations_router`, `business_frequent_descriptions_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-ledger-core` | 6 | `accounts_router`, `documents_router`, `opening_balance_router`, `activity_logs_router`, `query_schema_router`, `report_templates_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-persons-projects` | 4 | `persons_router`, `person_group_routes_router`, `customers_router`, `projects_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-catalog-warehouse` | 13 | `categories_router`, `product_attributes_router`, `catalog_spec_fields_router`, `products_router`, `product_variants_router`, `product_bundles_router`, `product_instances_router`, `warehouse_docs_router`, `warehouse_reports_router`, `inventory_lots_router`, `warehouses_router`, `warehouse_locations_router`, `kardex_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-invoices-pos` | 3 | `price_lists_router`, `invoices_router`, `quick_sales_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-treasury` | 9 | `bank_accounts_router`, `checks_router`, `cash_registers_router`, `petty_cash_router`, `received_loan_facilities_router`, `receipts_payments_router`, `transfers_router`, `expense_income_router`, `goods_expense_income_router` | `hesabix-server` | [005](../plans/005-axum-v2-core-accounting-api.md) | done | pre-beta |
| `w1-migrate` | 0 | (Retired per ADR-015 — greenfield from scratch; legacy migration out of scope) | — | [009](../plans/009-legacy-postgres-migration-tool.md) | rejected | — |

*Wave 1 router subtotal: 49*

### Wave 2 — Offline Sync Engine, Pure-Rust Client UI, Release CI & Security Gate (Pre-Beta)

| Unit | Legacy Scope | Target Rust Crate / Path | Plan | State | Claim |
|---|---|---|---|---|---|
| `w2-local-sync` | SQLCipher local DB, OS Keystores, HLC outbox, `/api/v2/sync/*` client engine, conflict queue, auto-sync | `hesabix-local-db`, `hesabix-sync` | [006](../plans/006-encrypted-local-sqlite-and-sync-engine.md) | done | pre-beta |
| `w2-ui-shell` | Dioxus 0.7 Wry/WebView shell, Persian RTL/LTR, Jalali picker, offline banner, conflict drawer, local lock | `hesabix-app` | [007](../plans/007-pure-rust-ui-shell-rtl-and-offline-ux.md) | done | pre-beta |
| `w2-ui-core-screens` | Full Core Accounting Pre-Beta UI (Auth, Dashboard, Accounts, Persons, Catalog/Warehouse, Invoices/POS, Treasury, Journal, Reports, Sync Inspector) | `hesabix-app` | [008](../plans/008-core-accounting-ui-screens.md) | done | pre-beta |
| `w2-ci-release` | GitHub Actions matrix (Server Linux, Windows `.zip`, Linux `.deb`/`.tar.gz`, Android arm64 `.so` + 16KB check), SBOM, provenance, pre-beta release | `.github/workflows/` | [010](../plans/010-github-actions-cross-platform-release.md) | done | pre-beta |
| `w2-security-gate` | Pre-beta audit gate verifying `THREAT-MODEL.md` `G1`–`G8`, RLS isolation, sync replay tests, WebView/Keystore checks | workspace-wide | [011](../plans/011-security-hardening-and-audit-gate.md) | done | pre-beta |

### Wave 3 — Tax, Multi-Currency FX & Core Production Plugins (Post-Pre-Beta — 14 routers)

| Unit | Router Count | Upstream Routers | Target Plugin Crate | Plan | State | Claim |
|---|---|---|---|---|---|---|
| `w3-tax-moadian` | 6 | `tax_units_router`, `tax_types_router`, `tax_product_codes_router`, `tax_settings_router`, `tax_reports_router`, `zohal_router` | `hesabix-plugin-tax` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w3-fx-reval` | 4 | `business_currency_rates_router`, `business_fx_global_rates_router`, `business_fx_auto_sync_router`, `period_end_fx_revaluation_router` | `hesabix-plugin-fx` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w3-bom-labels-jobs` | 4 | `boms_router`, `production_orders_router`, `barcode_labels_router`, `jobs_router` | `hesabix-plugin-production`, `hesabix-server` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |

*Wave 3 router subtotal: 14*

### Wave 4 — Commercial, ERP & Office Automation Plugins (Post-Pre-Beta — 13 routers)

| Unit | Router Count | Upstream Routers | Target Plugin Crate | Plan | State | Claim |
|---|---|---|---|---|---|---|
| `w4-crm-sales` | 6 | `crm_router`, `crm_enterprise_router`, `customer_club_router`, `warranty_router`, `distribution_router`, `repair_shop_router` | `hesabix-plugin-crm`, `hesabix-plugin-commerce` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w4-erp-assets-hr` | 5 | `procurement_router`, `procurement_public_router`, `fixed_assets_router`, `advanced_production_router`, `payroll_router` | `hesabix-plugin-erp` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w4-oa-marketplace` | 2 | `office_automation_router`, `marketplace_router` | `hesabix-plugin-oa` (strict classification isolation), `hesabix-plugin-marketplace` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |

*Wave 4 router subtotal: 13*

### Wave 5 — Integrations, Messaging, Workflows, Backups & Billing (Post-Pre-Beta — 31 routers)

| Unit | Router Count | Upstream Routers | Target Plugin Crate | Plan | State | Claim |
|---|---|---|---|---|---|---|
| `w5-messengers-ecom` | 6 | `telegram_integration_router`, `bale_integration_router`, `messengers_integration_router`, `basalam_integration_router`, `woocommerce_integration_router`, `ping_pong_router` | `hesabix-plugin-integrations` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w5-telephony-notif` | 5 | `telephony_router`, `telephony_softphone_ws_router`, `notifications_router`, `notifications_ws_router`, `business_notifications_router` | `hesabix-plugin-notifications` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w5-payments-wallet` | 8 | `digipay_router`, `digipay_public_router`, `wallet_router`, `wallet_webhook_router`, `credit_router`, `business_pay_pages_router`, `payment_gateways_router`, `payment_callbacks_router` | `hesabix-plugin-payments` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w5-storage-backups` | 4 | `business_backups_router`, `business_ftp_backup_router`, `business_storage_router`, `business_document_monetization_router` | `hesabix-plugin-storage` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w5-workflows-hscript` | 3 | `workflows_router`, `workflow_marketplace_router`, `hscript_reports_router` | `hesabix-plugin-workflows` (Wasmtime sandbox) | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w5-public-pages` | 5 | `announcements_router`, `public_share_links_router`, `public_pay_pages_router`, `public_storage_file_shares_router`, `public_product_catalog_router` | `hesabix-server` public module | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |

*Wave 5 router subtotal: 31*

### Wave 6 — Support, AI/MCP/Voice & Admin Operations (Post-Pre-Beta — 66 routers)

| Unit | Router Count | Upstream Routers | Target Plugin Crate | Plan | State | Claim |
|---|---|---|---|---|---|---|
| `w6-support` | 11 | `support_billing_router`, `support_payment_callbacks_router`, `support_tickets_router`, `support_attachments_user_router`, `support_operator_router`, `support_email_threads_router`, `support_attachments_operator_router`, `support_ai_router`, `support_categories_router`, `support_priorities_router`, `support_statuses_router` | `hesabix-plugin-support` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w6-ai-mcp-voice` | 17 | `ai_voice_ws_router`, `ai_chat_router`, `ai_mcp_router`, `ai_mcp_support_router`, `ai_mcp_oauth_router`, `ai_mcp_metadata_router`, `ai_models_router`, `ai_skills_router`, `ai_crm_router`, `ai_subscription_router`, `ai_payment_callbacks_router`, `ai_payment_result_router`, `ai_prompts_router`, `ai_usage_router`, `ai_voice_feedback_router`, `ai_voice_http_router`, `ai_business_provider_router` | `hesabix-plugin-ai` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |
| `w6-admin` | 38 | `admin_tax_product_codes_router`, `admin_activity_logs_router`, `admin_hscript_router`, `admin_fx_providers_router`, `admin_file_storage_router`, `admin_email_config_router`, `admin_system_settings_router`, `admin_audit_logs_router`, `admin_operations_router`, `admin_tax_providers_router`, `admin_legacy_import_router`, `admin_firewall_router`, `admin_currencies_router`, `admin_monitoring_router`, `admin_system_services_router`, `admin_wallet_router`, `admin_storage_plans_router`, `admin_support_billing_router`, `admin_businesses_router`, `admin_users_permissions_router`, `admin_scripts_router`, `admin_payment_gateways_router`, `admin_pay_page_abuse_router`, `admin_announcements_router`, `admin_notification_templates_router`, `admin_notification_event_types_router`, `admin_notification_moderation_router`, `admin_document_monetization_router`, `admin_zohal_router`, `admin_marketplace_router`, `admin_ai_settings_router`, `admin_ai_plans_router`, `admin_ai_prompts_router`, `admin_ai_eval_router`, `admin_ai_models_router`, `admin_ai_provider_credentials_router`, `admin_ai_skills_router`, `admin_ai_voice_models_router` | `hesabix-plugin-admin` | [012](../plans/012-post-prebeta-plugin-waves-roadmap.md) | open | unclaimed |

*Wave 6 router subtotal: 66*

**Grand total: 49 + 14 + 13 + 31 + 66 = 173 / 173 upstream routers accounted.**

## Open Questions (Confirm Before Plan 001 Execution)

1. **Confirm `ADR-002` (Dioxus 0.7 Wry/WebView)** — approve as proposed, or swap to Tauri v2 + Leptos/WASM or Slint before executing Plan 007.
2. **Pre-beta version tag & signing secrets** — confirm initial tag (`v0.1.0-beta.1`) and whether Android release keystore, Windows Authenticode certificate, and Linux GPG/AppImage signing keys will be configured in GitHub Environment `release` prior to Plan 010.
3. **Rounding strategy parity** — confirm whether legacy `round_monetary_amounts` uses `ROUND_HALF_UP` or `ROUND_HALF_EVEN` for IRR/USD invoice tax lines (`hesabix-core` parity fixtures in Plan 002).
4. **Linux headless keyring UX** — confirm mandatory local app passphrase prompt when Secret Service/KWallet is absent (`ADR-006`).

## Out of Scope

- Maintaining or porting PHP/WordPress/WooCommerce/VB.NET add-ons in upstream `extraScripts/`.
- Maintaining upstream Flutter `hesabixUI/hesabix_ui` or running a FastAPI strangler-fig proxy alongside v2.
- Rewriting the standalone `ion/` Flutter workspace/chat client (evaluated after Wave 6 if still needed).
- Writing or maintaining `hesabix-migrate` or legacy `bcrypt` hash compatibility (`ADR-015`).
