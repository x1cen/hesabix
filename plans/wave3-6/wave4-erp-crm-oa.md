# Wave 4 Follow-Up Brief: Commercial, ERP & Office Automation (13 routers)

- **Plugins**: `hesabix-plugin-crm`, `hesabix-plugin-commerce`, `hesabix-plugin-erp`, `hesabix-plugin-oa`, `hesabix-plugin-marketplace`
- **Upstream Routers (13)**: `crm_router`, `crm_enterprise_router`, `customer_club_router`, `warranty_router`, `distribution_router`, `repair_shop_router`, `procurement_router`, `procurement_public_router`, `fixed_assets_router`, `advanced_production_router`, `payroll_router`, `office_automation_router`, `marketplace_router`
- **Offline Tier**: `OfflineWritable` for CRM leads/activities & distribution field visits; `OnlineOnly` for classified OA approval workflows.
- **Security**: Mandatory `classification_level` via `hesabix_plugin_sdk::classification::allow_sink` blocking `Confidential`/`Secret` records from emails, ECE exports, webhooks, and AI/MCP summaries (`R-14`).
