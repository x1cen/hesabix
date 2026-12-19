# Hesabix v2 — Complete Upstream Feature Parity Audit (`173` Routers & `195` UI Modules)

**Upstream baseline**: [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc) (`master`, `hesabixAPI/app/main.py` — **173** `include_router(...)` entries; `hesabixUI/hesabix_ui/lib/pages/` — **195** direct entries: `154` in `business/`, `10` in `warehouse/`, `28` in `profile/`, `3` in `mobile_launcher/`).

**Honest Status Legend**:
- `DONE (API + LOCAL)` — Implemented in PostgreSQL/Axum v2 API **and** offline encrypted SQLCipher mobile engine.
- `DONE (API)` — Implemented in PostgreSQL/Axum v2 API (mobile reads/syncs as applicable).
- `LOCAL+UI` — Implemented in encrypted SQLCipher + Android Compose UI (offline-first); server REST endpoint pending or partial.
- `PARTIAL` — Core domain/model exists; sub-features (e.g. HTML studio, advanced variants) remain for follow-up waves.
- `WAVE_3` .. `WAVE_6` — Explicitly cataloged plugin/post-core scope (`hesabix-plugin-sdk` + `plans/wave3-6/`); **nothing silently dropped or ignored**.
- `RETIRED (ADR-015)` — Legacy v1 importer intentionally omitted per greenfield architecture decision.

> **v0.1.0-beta.4 Production Hardening Update**:
> - **Full CRUD & Reversal (`API`)**: Added `GET/PUT/DELETE` on `/accounts/{id}`, `/persons/{id}`, `/products/{id}`, `/warehouses/{id}`, `/bank-accounts/{id}`, `/cash-registers/{id}`, `/petty-cash/{id}`, `PUT/DELETE` on `/categories/{id}` & `/person-groups/{id}`, `GET /documents/{id}`, and `POST /documents/{id}/reverse` (immutable reversal journal entry).
> - **Treasury Double-Entry (`API`)**: Added `POST /api/v2/treasury/entries` (`receipt`, `payment`, `transfer`, `expense`, `income`).
> - **Iranian Tax/VAT Engine (`CORE + API`)**: Added `hesabix-core::tax` (`10%` Iranian VAT, `exclusive`, `inclusive`, `exempt`, `zero_rated`, period netting), PG migration `0006`, `/api/v2/tax/rates`, `POST /api/v2/tax/calculate`, `GET /api/v2/tax/vat-report`, and auto-VAT posting in `/api/v2/invoices`.
> - **DB-Backed Inventory Valuation (`API`)**: Added `GET /api/v2/reports/kardex/{product_id}`, `GET /api/v2/reports/inventory-valuation` (FIFO / LIFO / WeightedAverage directly from PostgreSQL `warehouse_documents`), and `InventoryNegativePolicy::Block` enforcement on outbound stock docs.
> - **Iranian Payment Gateways (`API`)**: Added **Zarinpal, Zibal, IDPay, and DigiPay** adapters (`hesabix-server::payments`, SSRF host allowlist, `build_safe_client`, constant-time callback token check, local sandbox mode), `/api/v2/payment-gateways`, `/api/v2/payments/initiate`, `/api/v2/payments/intents`, and idempotent inbound `GET/POST /api/v2/payments/callback/{provider}` with automatic receipt voucher settlement.
> - **Report Export Generator (`API`)**: Pure-Rust zero-dependency **PDF 1.4**, **OOXML `.xlsx`**, and formula-safe **UTF-8 BOM `.csv`** exports on `/reports/{trial-balance,pnl,balance-sheet,inventory-valuation,vat-summary}/export`.
> - **Desktop Installers**: Added Windows **`.msi`** (WiX v5) and Linux **`.AppImage`** (`appimagetool 1.9.1` SHA-256 verified) to `.github/workflows/release-prebeta.yml`.
>
> *Remaining Wave 3–6 items (e.g. Moadian gov e-invoicing API keys, payroll, manufacturing BOM, CRM, AI/MCP/voice, full admin console) remain honestly tracked below.*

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
| 7 | `business_data_table_settings_router` | Local UI prefs / settings | `PARTIAL` | Android/Desktop preferences; server table preset sync pending |
| 8 | `profile_dashboard_router` | `app_settings` + Hub | `PARTIAL` | Local user/workspace hub implemented; server aggregates pending |
| 9 | `business_users_router` | RBAC `business_permissions` | `PARTIAL` | Schema & `PermissionFlag` enforcement done; invite UI pending |
| 10 | `accounts_router` | `/api/v2/accounts` | `DONE (API + LOCAL)` | 16 seeded Iranian Chart of Accounts + create/list |
| 11 | `categories_router` | `/api/v2/categories` | `DONE (API + LOCAL)` | Product/service categories in PG16 + SQLCipher |
| 12 | `product_attributes_router` | Catalog specs | `PARTIAL` | Schema ready for Wave 3 expansion |
| 13 | `catalog_spec_fields_router` | Catalog specs | `PARTIAL` | Schema ready for Wave 3 expansion |
| 14 | `products_router` | `/api/v2/products` | `DONE (API + LOCAL)` | SKU, barcode, buy/sale price, min stock, FTS5 ZWNJ search |
| 15 | `product_variants_router` | Variants | `PARTIAL` | Follow-up core expansion |
| 16 | `product_bundles_router` | Bundles | `PARTIAL` | Follow-up core expansion |
| 17 | `product_instances_router` | Serial/Instance tracking | `PARTIAL` | Follow-up core expansion |
| 18 | `warehouse_docs_router` | `/api/v2/warehouse-documents` | `DONE (API + LOCAL)` | Receipt, issue, transfer, adjustment + atomic stock updates |
| 19 | `warehouse_reports_router` | Inventory valuation & low-stock | `DONE (API + LOCAL)` | Low-stock alerts + valuation summary on Android & API |
| 20 | `inventory_lots_router` | `inventory_lots` + FIFO/LIFO/WA | `DONE (API)` | PG16 schema + exact `hesabix-core::inventory::compute_kardex` |
| 21 | `warehouses_router` | `/api/v2/warehouses` | `DONE (API + LOCAL)` | Multi-warehouse CRUD |
| 22 | `warehouse_locations_router` | Warehouse bins/locations | `PARTIAL` | Follow-up core expansion |
| 23 | `price_lists_router` | Price lists | `PARTIAL` | Follow-up core expansion |
| 24 | `invoices_router` | `/api/v2/invoices` | `DONE (API + LOCAL)` | All 7 invoice kinds, multi-line cart, discount, VAT, stock & ledger |
| 25 | `persons_router` | `/api/v2/persons` | `DONE (API + LOCAL)` | Roles, phone, national ID, address, opening/live balance, FTS5 |
| 26 | `person_group_routes_router` | `/api/v2/person-groups` | `DONE (API + LOCAL)` | Counterparty groups in PG16 + SQLCipher |
| 27 | `customers_router` | Persons filtered by Customer | `DONE (API + LOCAL)` | Customer role filter, call & SMS reminder actions |
| 28 | `projects_router` | `project_id` on documents | `PARTIAL` | FK exists in PG16/invoices; dedicated project CRUD UI pending |
| 29 | `bank_accounts_router` | `/api/v2/bank-accounts` | `DONE (API + LOCAL)` | Card, account, Sheba, live exact balance |
| 30 | `checks_router` | `/api/v2/checks` | `DONE (API + LOCAL)` | Sayad checks, direction, due alerts, full status lifecycle |
| 31 | `cash_registers_router` | `/api/v2/cash-registers` | `DONE (API + LOCAL)` | Cash registers + live balance |
| 32 | `petty_cash_router` | `/api/v2/petty-cash` | `DONE (API + LOCAL)` | Petty cash funds + live balance |
| 33 | `received_loan_facilities_router` | Treasury loans | `PARTIAL` | Follow-up core expansion (installments schedule) |
| 34 | `receipts_payments_router` | `treasury_entries` | `DONE (LOCAL+UI)` | Receipts & payments updating bank/cash & person balances |
| 35 | `transfers_router` | `treasury_entries` (`transfer`) | `DONE (LOCAL+UI)` | Between banks, cash registers & petty cash |
| 36 | `expense_income_router` | `treasury_entries` (`expense`/`income`) | `DONE (LOCAL+UI)` | Direct expense/income posting + P&L integration |
| 37 | `goods_expense_income_router` | Goods expense/income | `PARTIAL` | Follow-up core expansion |
| 38 | `documents_router` | `/api/v2/documents` | `DONE (API + LOCAL)` | Multi-line balanced double-entry journal vouchers + `OFF-...` |
| 39 | `fiscal_years_router` | `/api/v2/fiscal-years` | `DONE (API)` | Fiscal period bounds + costing method |
| 40 | `activity_logs_router` | `activity_logs` | `PARTIAL` | Schema exists in PG16; timeline UI pending |
| 41 | `kardex_router` | `/api/v2/reports/kardex` | `DONE (API)` | Exact FIFO/LIFO/WA Kardex endpoint |
| 42 | `query_schema_router` | `/api/v2/openapi.json` | `DONE (API)` | OpenAPI 3.1 schema export |
| 43 | `opening_balance_router` | Opening balances | `PARTIAL` | Opening balances supported on persons/banks/cash/stock |
| 44 | `report_templates_router` | Built-in receipt & CSV templates | `PARTIAL` | Formula-safe CSV + bilingual receipt; HTML studio pending |
| 45 | `business_frequent_descriptions_router` | Quick presets | `PARTIAL` | Quick tags in Android POS/Treasury; server table pending |
| 46 | `quick_sales_router` | Touch POS (`PosInvoiceScreen`) | `DONE (LOCAL+UI)` | Full interactive cart, FTS5 search, VAT, cash/card/bank/credit |
| 47 | `document_numbering_router` | Sequential + `OFF-<dev>-<seq>` | `DONE (API + LOCAL)` | Legal numbering + immutable offline provisional code remap |
| 48 | `document_code_reservations_router` | Offline counter block | `PARTIAL` | Device-scoped counters active; server batch reservation pending |
| 49 | `system_branding_router` | Brand assets + `GheychiFa` | `DONE (LOCAL+UI)` | Cross-platform icon, dark/light tokens, RTL/LTR |

### Bonus High-Value Offline Mobile Capability Added
- **Iranian Bank SMS Assistant (`parse_bank_sms`)**: Pure-Rust SMS parser (Mellat, Melli, Saderat, Tejarat, Sepah, Pasargad, Saman, Parsian, Keshavarzi, Refah, Blu, Mehr Iran, Resalat, Shahr, Ayandeh, Eghtesad Novin) extracting inflow/outflow, exact Rial/Toman amount, card/account tail, and pre-filling Receipt/Expense vouchers in one tap — completely offline with zero network egress.
- **Biometric + Persisted Argon2id PIN Lock**: PIN hash persisted inside encrypted SQLCipher `app_settings` + `BiometricPrompt` unlock.
- **Jalali Date Picker BottomSheet**: Backed by exact Rust `hesabix-core::calendar::JalaliDate` conversion with quick due-date presets (`امروز`, `دیروز`, `+۷`, `+۳۰`, `+۶۰`).
- **Share Sheet Receipts, Direct Call & Debt Reminder SMS**: One-tap sharing from invoices & counterparty cards.

---

## 2. Wave 3 — Tax/Moadian, Multi-Currency FX & Production/BOM (`14` Routers)

All mapped in [plans/wave3-6/wave3-tax-fx-bom.md](../plans/wave3-6/wave3-tax-fx-bom.md):
- **Tax / Moadian / Zohal (`6`)**: `tax_units_router`, `tax_types_router`, `tax_product_codes_router`, `tax_settings_router`, `tax_reports_router`, `zohal_router` — `WAVE_3` (`hesabix-plugin-tax`).
- **FX Rates & Revaluation (`4`)**: `business_currency_rates_router`, `business_fx_global_rates_router`, `business_fx_auto_sync_router`, `period_end_fx_revaluation_router` — `WAVE_3` (`hesabix-plugin-fx`).
- **BOM, Production & Barcode Labels (`4`)**: `boms_router`, `production_orders_router`, `barcode_labels_router`, `jobs_router` — `WAVE_3` (`hesabix-plugin-production`, `hesabix-server`).

---

## 3. Wave 4 — Commercial, ERP, CRM & Office Automation (`13` Routers)

All mapped in [plans/wave3-6/wave4-erp-crm-oa.md](../plans/wave3-6/wave4-erp-crm-oa.md):
- **CRM & Commerce (`6`)**: `crm_router`, `crm_enterprise_router`, `customer_club_router`, `warranty_router`, `distribution_router`, `repair_shop_router` — `WAVE_4` (`hesabix-plugin-crm`, `hesabix-plugin-commerce`).
- **ERP, Assets & HR (`5`)**: `procurement_router`, `procurement_public_router`, `fixed_assets_router`, `advanced_production_router`, `payroll_router` — `WAVE_4` (`hesabix-plugin-erp`).
- **Office Automation & Marketplace (`2`)**: `office_automation_router`, `marketplace_router` — `WAVE_4` (`hesabix-plugin-oa` with `ClassificationLevel` gate, `hesabix-plugin-marketplace`).

---

## 4. Wave 5 — Integrations, Messaging, Workflows, Backups & Billing (`31` Routers)

All mapped in [plans/wave3-6/wave5-integrations-workflows.md](../plans/wave3-6/wave5-integrations-workflows.md):
- **Messengers & E-Commerce (`6`)**: `telegram_integration_router`, `bale_integration_router`, `messengers_integration_router`, `basalam_integration_router`, `woocommerce_integration_router`, `ping_pong_router` — `WAVE_5`.
- **Telephony & Notifications (`5`)**: `telephony_router`, `telephony_softphone_ws_router`, `notifications_router`, `notifications_ws_router`, `business_notifications_router` — `WAVE_5`.
- **Payments, Digipay & Wallet (`8`)**: `digipay_router`, `digipay_public_router`, `wallet_router`, `wallet_webhook_router`, `credit_router`, `business_pay_pages_router`, `payment_gateways_router`, `payment_callbacks_router` — `WAVE_5`.
- **Storage & Backups (`4`)**: `business_backups_router`, `business_ftp_backup_router`, `business_storage_router`, `business_document_monetization_router` — `WAVE_5`.
- **Workflows & Wasmtime HScript (`3`)**: `workflows_router`, `workflow_marketplace_router`, `hscript_reports_router` — `WAVE_5`.
- **Public Share Pages (`5`)**: `announcements_router`, `public_share_links_router`, `public_pay_pages_router`, `public_storage_file_shares_router`, `public_product_catalog_router` — `WAVE_5`.

---

## 5. Wave 6 — Support, AI/MCP/Voice & Admin Operations (`66` Routers)

All mapped in [plans/wave3-6/wave6-support-ai-admin.md](../plans/wave3-6/wave6-support-ai-admin.md):
- **Support (`11`)**: `support_billing_router`, `support_payment_callbacks_router`, `support_tickets_router`, `support_attachments_user_router`, `support_operator_router`, `support_email_threads_router`, `support_attachments_operator_router`, `support_ai_router`, `support_categories_router`, `support_priorities_router`, `support_statuses_router` — `WAVE_6`.
- **AI / MCP / Voice (`17`)**: `ai_voice_ws_router`, `ai_chat_router`, `ai_mcp_router`, `ai_mcp_support_router`, `ai_mcp_oauth_router`, `ai_mcp_metadata_router`, `ai_models_router`, `ai_skills_router`, `ai_crm_router`, `ai_subscription_router`, `ai_payment_callbacks_router`, `ai_payment_result_router`, `ai_prompts_router`, `ai_usage_router`, `ai_voice_feedback_router`, `ai_voice_http_router`, `ai_business_provider_router` — `WAVE_6`.
- **Admin Operations (`38`)**: `admin_tax_product_codes_router`, `admin_activity_logs_router`, `admin_hscript_router`, `admin_fx_providers_router`, `admin_file_storage_router`, `admin_email_config_router`, `admin_system_settings_router`, `admin_audit_logs_router`, `admin_operations_router`, `admin_tax_providers_router`, `admin_legacy_import_router` (`RETIRED (ADR-015)`), `admin_firewall_router`, `admin_currencies_router`, `admin_monitoring_router`, `admin_system_services_router`, `admin_wallet_router`, `admin_storage_plans_router`, `admin_support_billing_router`, `admin_businesses_router`, `admin_users_permissions_router`, `admin_scripts_router`, `admin_payment_gateways_router`, `admin_pay_page_abuse_router`, `admin_announcements_router`, `admin_notification_templates_router`, `admin_notification_event_types_router`, `admin_notification_moderation_router`, `admin_document_monetization_router`, `admin_zohal_router`, `admin_marketplace_router`, `admin_ai_settings_router`, `admin_ai_plans_router`, `admin_ai_prompts_router`, `admin_ai_eval_router`, `admin_ai_models_router`, `admin_ai_provider_credentials_router`, `admin_ai_skills_router`, `admin_ai_voice_models_router` — `WAVE_6`.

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
