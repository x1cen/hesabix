# Wave 3 Follow-Up Brief: Tax/Moadian, Multi-Currency FX & Production/BOM (14 routers)

- **Plugins**: `hesabix-plugin-tax`, `hesabix-plugin-fx`, `hesabix-plugin-production`
- **Upstream Routers (14)**: `tax_units_router`, `tax_types_router`, `tax_product_codes_router`, `tax_settings_router`, `tax_reports_router`, `zohal_router`, `business_currency_rates_router`, `business_fx_global_rates_router`, `business_fx_auto_sync_router`, `period_end_fx_revaluation_router`, `boms_router`, `production_orders_router`, `barcode_labels_router`, `jobs_router`
- **Offline Tier**: `OnlineOnly` for Moadian/Zohal submission & FX auto-sync; `OfflineCached` for tax codes/FX history; `OfflineWritable` for draft BOM/production orders.
- **Security**: All outbound HTTP calls via `hesabix_auth::egress::build_safe_client()`; FORCE RLS on every new table.
