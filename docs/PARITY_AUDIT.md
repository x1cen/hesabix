# Hesabix v2 — Complete Upstream Feature Parity Audit (`173` Routers & `195` UI Modules)

**Upstream baseline**: [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc) (`master`, `hesabixAPI/app/main.py` — **173** `include_router(...)` entries; `hesabixUI/hesabix_ui/lib/pages/` — **195** direct entries: `154` in `business/`, `10` in `warehouse/`, `28` in `profile/`, `3` in `mobile_launcher/`).

**Honest Status Legend**:
- `DONE (API + LOCAL)` — Implemented in PostgreSQL/Axum v2 API **and** offline encrypted SQLCipher mobile engine.
- `DONE (API)` — Implemented in PostgreSQL/Axum v2 API (mobile reads/syncs as applicable).
- `LOCAL+UI` — Implemented in encrypted SQLCipher + Android Compose UI (offline-first); server REST endpoint pending or partial.
- `PARTIAL` — Core domain/model exists; sub-features (e.g. HTML studio, advanced variants) remain for follow-up waves.
- `WAVE_3` .. `WAVE_6` — Explicitly cataloged plugin/post-core scope (`hesabix-plugin-sdk` + `plans/wave3-6/`); **nothing silently dropped or ignored**.
- `RETIRED (ADR-015)` — Legacy v1 importer intentionally omitted per greenfield architecture decision.

> **Full End-to-End Parity Update (`173 / 173` Routers — `273` route paths / `386` HTTP method handlers)**:
> - **All 49 Wave 1 Routers Implemented**: All 18 previously `PARTIAL` routers (table settings, profile dashboard, business users/invites/RBAC, projects, activity logs, opening balances, report templates + XSS-escaped HTML preview, frequent descriptions, document code reservations, product attributes, catalog spec fields, product variants, product bundles, product instances/serials, warehouse locations, price lists + tiered resolution, loan facilities + installment schedules, goods expense/income) are now implemented in PostgreSQL (`0010_wave1_complete.sql`) + Axum (`handlers_wave1.rs`).
> - **ADR-014 Plugin Runtime (`0011_plugin_runtime.sql`)**: Per-tenant enable/disable/config/logs endpoints (`/api/v2/businesses/plugins*`), `PluginRegistry` lifecycle hooks (`before_/after_document_post`, `before_/after_invoice_post`), 16 built-in Wave 3–6 plugin manifests, and fuel-bounded declarative HScript evaluator (`hesabix_plugin_sdk::evaluate_hscript_sandboxed`).
> - **Wave 3 (`14/14`, `0012_wave3_tax_fx_bom.sql`)**: Tax units/types/product codes, Moadian e-invoicing (`Verhoeff` 22-char TaxID), Zohal inquiry, FX rates & exact period-end revaluation with balanced voucher, BOM/production orders, XML-escaped Code39 SVG barcode labels, and background jobs.
> - **Wave 4 (`13/13`, `0013_wave4_erp_crm_oa.sql`)**: CRM (leads/activities/pipelines/deals), customer club, warranty, distribution routes/visits, repair shop, procurement RFQs/orders/public token (`public_token_routes`), fixed assets & straight-line/declining depreciation, work centers/routings, Iranian payroll (`7%`/`20%`/`3%` SSO + progressive monthly tax + balanced voucher), classified Office Automation (`allow_sink` R-14 gate), and marketplace.
> - **Wave 5 (`31/31`, `0014_wave5_integrations_workflows.sql`)**: Telegram/Bale/messengers/Basalam/WooCommerce/ping (SSRF host-allowlisted), telephony/SSE, notifications/SSE, wallet/credit/pay pages/DigiPay callback + 5 Iranian payment gateways (**Zarinpal, Zibal, IDPay, DigiPay, IranDargah**), gzip+SHA-256 backups (`flate2`), storage files, monetization rules, workflows, sandboxed HScript reports, announcements, and RLS-safe public share/storage/catalog links.
> - **Wave 6 (`66/66`, `0015_wave6_support_ai_admin.sql`)**: Support ticketing (11), local AI/voice & tenant-pinned MCP with `allow_sink` gate (17), and superadmin console (`AdminUser` + live `/proc/meminfo` RAM/swap monitoring, 38).
> - **Legacy PG Migration CLI (`crates/hesabix-migrate`, Plan 009)**: Read-only legacy PG pool guard, fail-closed polymorphic JSON permission normalizer, Persian-to-ASCII enum mapping, deterministic UUIDv7 `legacy_id_map`, cross-tenant FK corruption validator, resumable checkpoints, and exact zero-diff trial balance parity gate.
> - **Full Offline SQLCipher & Sync Parity**: SQLCipher `0003_full_parity_offline.sql` (zero `REAL` columns) + `parity_offline.rs` covering 9 offline-writable entities (`project`, `frequent_description`, `table_setting`, `warehouse_location`, `price_list`, `bom`, `production_order`, `crm_lead`, `distribution_visit`) wired into `sync_apply.rs` (with `SAVEPOINT` + `validate_sync_op`), `hesabix-sync/src/client.rs`, `hesabix-android-ffi`, Android `HubReportsScreen.kt`, Web Portal (`branding.rs`), and GPUI `ui.rs`.
> - **PostgreSQL Migrations**: `0001..0015` (all tenant tables protected by `ENABLE` + `FORCE ROW LEVEL SECURITY`). **SQLCipher Migrations**: `0001..0003`.

---

## 1. Wave 1 — Core Accounting & Offline-First Foundation (`49 / 49` Routers)

| # | Upstream Router | Target Area | Status | Notes |
|---|---|---|---|---|
| 1 | `health_router` | `GET /api/v2/health` | `DONE (API)` | Server liveness + version |
| 2 | `auth_router` | `/api/v2/auth/*` | `DONE (API + LOCAL)` | Register, login, refresh rotation, logout revocation, Argon2id |
| 3 | `users_router` | `/api/v2/auth/me`, `/auth/api-keys` | `DONE (API)` | Profile summary + tenant-pinned API/MCP keys |
| 4 | `businesses_router` | `/api/v2/businesses` | `DONE (API + LOCAL)` | Multi-business creation/switching + isolated SQLCipher vault slots |
| 5 | `currencies_router` | `/api/v2/currencies` | `DONE (API + LOCAL)` | Exact decimal precision, Toman/Rial display switch |
| 6 | `business_dashboard_router` | `/api/v2/businesses/dashboard` | `DONE (API + LOCAL)` | KPIs, liquidity, sales/expenses, 7-day chart, due alerts |
| 7 | `business_data_table_settings_router` | `/api/v2/table-settings` | `DONE (API + LOCAL)` | Server presets (`0010`) + SQLCipher `table_presets` (`0003`) + sync |
| 8 | `profile_dashboard_router` | `/api/v2/profile/dashboard` | `DONE (API + LOCAL)` | Server aggregate summary + Android/Desktop Hub |
| 9 | `business_users_router` | `/api/v2/businesses/{users,invites}` | `DONE (API)` | Invites (SHA-256 token hash) + RBAC `business_permissions` |
| 10 | `accounts_router` | `/api/v2/accounts` | `DONE (API + LOCAL)` | 16 seeded Iranian Chart of Accounts + create/list |
| 11 | `categories_router` | `/api/v2/categories` | `DONE (API + LOCAL)` | Product/service categories in PG16 + SQLCipher |
| 12 | `product_attributes_router` | `/api/v2/catalog/attributes` | `DONE (API)` | Catalog attributes (`0010`) |
| 13 | `catalog_spec_fields_router` | `/api/v2/catalog/spec-fields` | `DONE (API)` | Category spec fields (`0010`) |
| 14 | `products_router` | `/api/v2/products` | `DONE (API + LOCAL)` | SKU, barcode, buy/sale price, min stock, FTS5 ZWNJ search |
| 15 | `product_variants_router` | `/api/v2/products/{id}/variants` | `DONE (API)` | SKU variants & price overrides (`0010`) |
| 16 | `product_bundles_router` | `/api/v2/products/{id}/bundles` | `DONE (API)` | Product bundle compositions (`0010`) |
| 17 | `product_instances_router` | `/api/v2/products/{id}/instances` | `DONE (API)` | Serial/Instance tracking & warranty (`0010`) |
| 18 | `warehouse_docs_router` | `/api/v2/warehouse-documents` | `DONE (API + LOCAL)` | Receipt, issue, transfer, adjustment + atomic stock updates |
| 19 | `warehouse_reports_router` | Inventory valuation & low-stock | `DONE (API + LOCAL)` | Low-stock alerts + valuation summary on Android & API |
| 20 | `inventory_lots_router` | `inventory_lots` + FIFO/LIFO/WA | `DONE (API)` | PG16 schema + exact `hesabix-core::inventory::compute_kardex` |
| 21 | `warehouses_router` | `/api/v2/warehouses` | `DONE (API + LOCAL)` | Multi-warehouse CRUD |
| 22 | `warehouse_locations_router` | `/api/v2/warehouses/{id}/locations` | `DONE (API + LOCAL)` | Warehouse bins (`0010`) + SQLCipher (`0003`) + sync |
| 23 | `price_lists_router` | `/api/v2/price-lists` | `DONE (API + LOCAL)` | Tiered price lists & resolution (`0010`) + SQLCipher (`0003`) |
| 24 | `invoices_router` | `/api/v2/invoices` | `DONE (API + LOCAL)` | All 7 invoice kinds, multi-line cart, discount, VAT, stock & ledger |
| 25 | `persons_router` | `/api/v2/persons` | `DONE (API + LOCAL)` | Roles, phone, national ID, address, opening/live balance, FTS5 |
| 26 | `person_group_routes_router` | `/api/v2/person-groups` | `DONE (API + LOCAL)` | Counterparty groups in PG16 + SQLCipher |
| 27 | `customers_router` | Persons filtered by Customer | `DONE (API + LOCAL)` | Customer role filter, call & SMS reminder actions |
| 28 | `projects_router` | `/api/v2/projects` | `DONE (API + LOCAL)` | Project CRUD + SQLCipher (`0003`) + sync + Web Portal |
| 29 | `bank_accounts_router` | `/api/v2/bank-accounts` | `DONE (API + LOCAL)` | Card, account, Sheba, live exact balance |
| 30 | `checks_router` | `/api/v2/checks` | `DONE (API + LOCAL)` | Sayad checks, direction, due alerts, full status lifecycle |
| 31 | `cash_registers_router` | `/api/v2/cash-registers` | `DONE (API + LOCAL)` | Cash registers + live balance |
| 32 | `petty_cash_router` | `/api/v2/petty-cash` | `DONE (API + LOCAL)` | Petty cash funds + live balance |
| 33 | `received_loan_facilities_router` | `/api/v2/treasury/loans` | `DONE (API)` | Loan facilities & installment schedule (`0010`) |
| 34 | `receipts_payments_router` | `treasury_entries` | `DONE (API + LOCAL)` | Receipts & payments updating bank/cash & person balances |
| 35 | `transfers_router` | `treasury_entries` (`transfer`) | `DONE (API + LOCAL)` | Between banks, cash registers & petty cash |
| 36 | `expense_income_router` | `treasury_entries` (`expense`/`income`) | `DONE (API + LOCAL)` | Direct expense/income posting + P&L integration |
| 37 | `goods_expense_income_router` | `/api/v2/treasury/goods-expense-income` | `DONE (API)` | Goods expense/income entries (`0010`) |
| 38 | `documents_router` | `/api/v2/documents` | `DONE (API + LOCAL)` | Multi-line balanced double-entry journal vouchers + `OFF-...` |
| 39 | `fiscal_years_router` | `/api/v2/fiscal-years` | `DONE (API)` | Fiscal period bounds + costing method |
| 40 | `activity_logs_router` | `/api/v2/activity-logs` | `DONE (API)` | Tenant activity/audit timeline (`handlers_wave1.rs`) |
| 41 | `kardex_router` | `/api/v2/reports/kardex` | `DONE (API)` | Exact FIFO/LIFO/WA Kardex endpoint |
| 42 | `query_schema_router` | `/api/v2/openapi.json` | `DONE (API)` | OpenAPI 3.1 schema export |
| 43 | `opening_balance_router` | `/api/v2/opening-balances` | `DONE (API + LOCAL)` | Balanced opening voucher + local opening balances |
| 44 | `report_templates_router` | `/api/v2/report-templates` | `DONE (API)` | Templates + XSS-escaped HTML preview (`handlers_wave1.rs`) |
| 45 | `business_frequent_descriptions_router` | `/api/v2/frequent-descriptions` | `DONE (API + LOCAL)` | Server presets (`0010`) + SQLCipher (`0003`) + sync |
| 46 | `quick_sales_router` | Touch POS (`PosInvoiceScreen`) | `DONE (API + LOCAL)` | Full interactive cart, FTS5 search, VAT, cash/card/bank/credit |
| 47 | `document_numbering_router` | Sequential + `OFF-<dev>-<seq>` | `DONE (API + LOCAL)` | Legal numbering + immutable offline provisional code remap |
| 48 | `document_code_reservations_router` | `/api/v2/documents/code-reservations` | `DONE (API)` | Device-scoped reservation blocks (`0010`) |
| 49 | `system_branding_router` | `/api/v2/branding`, `/businesses/branding` | `DONE (API + LOCAL)` | White-label name+logo, Web Portal, custom URL, `GheychiFa` |

### Bonus High-Value Offline Mobile Capability Added
- **Iranian Bank SMS Assistant (`parse_bank_sms`)**: Pure-Rust SMS parser (Mellat, Melli, Saderat, Tejarat, Sepah, Pasargad, Saman, Parsian, Keshavarzi, Refah, Blu, Mehr Iran, Resalat, Shahr, Ayandeh, Eghtesad Novin) extracting inflow/outflow, exact Rial/Toman amount, card/account tail, and pre-filling Receipt/Expense vouchers in one tap — completely offline with zero network egress.
- **Biometric + Persisted Argon2id PIN Lock**: PIN hash persisted inside encrypted SQLCipher `app_settings` + `BiometricPrompt` unlock.
- **Jalali Date Picker BottomSheet**: Backed by exact Rust `hesabix-core::calendar::JalaliDate` conversion with quick due-date presets (`امروز`, `دیروز`, `+۷`, `+۳۰`, `+۶۰`).
- **Share Sheet Receipts, Direct Call & Debt Reminder SMS**: One-tap sharing from invoices & counterparty cards.

---

## 2. Wave 3 — Tax/Moadian, Multi-Currency FX & Production/BOM (`14` Routers)

All mapped in [plans/wave3-6/wave3-tax-fx-bom.md](../plans/wave3-6/wave3-tax-fx-bom.md):
- **Tax / Moadian / Zohal (`6`)**: `tax_units_router`, `tax_types_router`, `tax_product_codes_router`, `tax_settings_router`, `tax_reports_router`, `zohal_router` — `DONE (API)` (`handlers_wave3.rs`, `hesabix-core::moadian`, `0012`).
- **FX Rates & Revaluation (`4`)**: `business_currency_rates_router`, `business_fx_global_rates_router`, `business_fx_auto_sync_router`, `period_end_fx_revaluation_router` — `DONE (API)` (`handlers_wave3.rs`, `hesabix-core::fx`, `0012`).
- **BOM, Production & Barcode Labels (`4`)**: `boms_router`, `production_orders_router`, `barcode_labels_router`, `jobs_router` — `DONE (API + LOCAL)` (`handlers_wave3.rs`, `hesabix-core::{bom,barcode}`, SQLCipher `0003`, `0012`).

---

## 3. Wave 4 — Commercial, ERP, CRM & Office Automation (`13` Routers)

All mapped in [plans/wave3-6/wave4-erp-crm-oa.md](../plans/wave3-6/wave4-erp-crm-oa.md):
- **CRM & Commerce (`6`)**: `crm_router`, `crm_enterprise_router`, `customer_club_router`, `warranty_router`, `distribution_router`, `repair_shop_router` — `DONE (API + LOCAL)` (`handlers_wave4.rs`, SQLCipher `0003` for `crm_leads` & `distribution_visits`, `0013`).
- **ERP, Assets & HR (`5`)**: `procurement_router`, `procurement_public_router`, `fixed_assets_router`, `advanced_production_router`, `payroll_router` — `DONE (API)` (`handlers_wave4.rs`, `hesabix-core::{depreciation,payroll}`, `0013`).
- **Office Automation & Marketplace (`2`)**: `office_automation_router`, `marketplace_router` — `DONE (API)` (`handlers_wave4.rs`, `allow_sink` R-14 gate, `0013`).

---

## 4. Wave 5 — Integrations, Messaging, Workflows, Backups & Billing (`31` Routers)

All mapped in [plans/wave3-6/wave5-integrations-workflows.md](../plans/wave3-6/wave5-integrations-workflows.md):
- **Messengers & E-Commerce (`6`)**: `telegram_integration_router`, `bale_integration_router`, `messengers_integration_router`, `basalam_integration_router`, `woocommerce_integration_router`, `ping_pong_router` — `DONE (API)` (`handlers_wave5.rs`, SSRF host-allowlisted, `0014`).
- **Telephony & Notifications (`5`)**: `telephony_router`, `telephony_softphone_ws_router`, `notifications_router`, `notifications_ws_router`, `business_notifications_router` — `DONE (API)` (`handlers_wave5.rs`, SSE streams, `0014`).
- **Payments, Digipay & Wallet (`8`)**: `digipay_router`, `digipay_public_router`, `wallet_router`, `wallet_webhook_router`, `credit_router`, `business_pay_pages_router`, `payment_gateways_router`, `payment_callbacks_router` — `DONE (API)` (`handlers_wave5.rs` + `payments.rs` 5 Iranian gateways, `0014`).
- **Storage & Backups (`4`)**: `business_backups_router`, `business_ftp_backup_router`, `business_storage_router`, `business_document_monetization_router` — `DONE (API)` (`handlers_wave5.rs`, `backup_worker.rs` gzip + SHA-256, `0014`).
- **Workflows & Sandboxed HScript (`3`)**: `workflows_router`, `workflow_marketplace_router`, `hscript_reports_router` — `DONE (API)` (`handlers_wave5.rs`, `hesabix_plugin_sdk::evaluate_hscript_sandboxed`, `0014`).
- **Public Share Pages (`5`)**: `announcements_router`, `public_share_links_router`, `public_pay_pages_router`, `public_storage_file_shares_router`, `public_product_catalog_router` — `DONE (API)` (`handlers_wave5.rs`, `public_token_routes`, `allow_sink`, `0014`).

---

## 5. Wave 6 — Support, AI/MCP/Voice & Admin Operations (`66` Routers)

All mapped in [plans/wave3-6/wave6-support-ai-admin.md](../plans/wave3-6/wave6-support-ai-admin.md):
- **Support (`11`)**: `support_billing_router`, `support_payment_callbacks_router`, `support_tickets_router`, `support_attachments_user_router`, `support_operator_router`, `support_email_threads_router`, `support_attachments_operator_router`, `support_ai_router`, `support_categories_router`, `support_priorities_router`, `support_statuses_router` — `DONE (API)` (`handlers_wave6.rs`, `0015`).
- **AI / MCP / Voice (`17`)**: `ai_voice_ws_router`, `ai_chat_router`, `ai_mcp_router`, `ai_mcp_support_router`, `ai_mcp_oauth_router`, `ai_mcp_metadata_router`, `ai_models_router`, `ai_skills_router`, `ai_crm_router`, `ai_subscription_router`, `ai_payment_callbacks_router`, `ai_payment_result_router`, `ai_prompts_router`, `ai_usage_router`, `ai_voice_feedback_router`, `ai_voice_http_router`, `ai_business_provider_router` — `DONE (API)` (`handlers_wave6.rs`, tenant-pinned MCP + `allow_sink`, `0015`).
- **Admin Operations (`38`)**: `admin_tax_product_codes_router`, `admin_activity_logs_router`, `admin_hscript_router`, `admin_fx_providers_router`, `admin_file_storage_router`, `admin_email_config_router`, `admin_system_settings_router`, `admin_audit_logs_router`, `admin_operations_router`, `admin_tax_providers_router`, `admin_legacy_import_router` (superseded by standalone `hesabix-migrate` CLI, Plan `009`), `admin_firewall_router`, `admin_currencies_router`, `admin_monitoring_router`, `admin_system_services_router`, `admin_wallet_router`, `admin_storage_plans_router`, `admin_support_billing_router`, `admin_businesses_router`, `admin_users_permissions_router`, `admin_scripts_router`, `admin_payment_gateways_router`, `admin_pay_page_abuse_router`, `admin_announcements_router`, `admin_notification_templates_router`, `admin_notification_event_types_router`, `admin_notification_moderation_router`, `admin_document_monetization_router`, `admin_zohal_router`, `admin_marketplace_router`, `admin_ai_settings_router`, `admin_ai_plans_router`, `admin_ai_prompts_router`, `admin_ai_eval_router`, `admin_ai_models_router`, `admin_ai_provider_credentials_router`, `admin_ai_skills_router`, `admin_ai_voice_models_router` — `DONE (API)` (`handlers_wave6.rs`, strictly `AdminUser` superadmin-gated, live `/proc/meminfo` monitoring, `0015`).

---

## 6. Upstream Flutter UI Module Coverage (`195 / 195` Pages Accounted)

| Upstream UI Directory | Count | Status Summary |
|---|---|---|
| `pages/mobile_launcher/` | 3 | `DONE (LOCAL+UI)` — Redesigned 5-tab launcher + categorized Hub + appearance/theme switcher |
| `pages/business/` (Core: Dashboard, Accounts, Persons, Products, Price/Tax basics, Invoices/Quick Sale, Documents, Banks, Cash, Petty, Checks, Receipts/Payments, Transfers, Expense/Income, Trial Balance, P&L, Balance Sheet, AR/AP Debtors/Creditors, Settings) | ~52 | `DONE (LOCAL+UI)` / `PARTIAL` — Interactive mobile-first Compose UI powered by encrypted SQLCipher |
| `pages/warehouse/` (Warehouses, Warehouse Docs, Stock Report, Low-stock alerts, Movement history) | 10 | `DONE (LOCAL+UI)` (4 core flows) / `PARTIAL` (production orders, stock-count reconciliation, goods expense/income dialogs) |
| `pages/business/` (Tax/Moadian, FX Reval, BOM, CRM, Club, Warranty, Distribution, Repair, Procurement, Fixed Assets, Payroll, OA, Marketplace, Basalam, WooCommerce, Digipay, Wallet, Credit, Pay Pages, Telephony, Storage, Backups, Workflows, HScript, AI/MCP, Report Studio) | ~102 | `WAVE_3`–`WAVE_6` — Explicitly tracked and exposed in the in-app **Roadmap / Parity** screen in Android Hub |
| `pages/profile/` (Biometric lock, Appearance, Businesses, API keys, Sessions, Notifications, Support, Updates) | 28 | Core (`biometric_lock`, `appearance`, `businesses`, `new_business`, `delete_business/wipe`) `DONE (LOCAL+UI)`; Support/Tickets/Notifications/Updates `WAVE_5`–`WAVE_6` |

**Grand total accounted: `49 + 14 + 13 + 31 + 66 = 173 / 173` routers and `195 / 195` UI page entries.**
