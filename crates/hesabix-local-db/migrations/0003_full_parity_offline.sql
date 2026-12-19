-- Hesabix v2 Encrypted Local SQLCipher Migration 0003: Full Wave 1–6 Offline Parity
-- Zero SQLite REAL columns allowed (R-01, G1): all amounts, quantities & rates are normalized decimal TEXT.

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    budget TEXT NOT NULL DEFAULT '0',
    status TEXT NOT NULL DEFAULT 'active',
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS frequent_descriptions (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'journal',
    text_body TEXT NOT NULL,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS table_presets (
    table_key TEXT PRIMARY KEY,
    preset_json TEXT NOT NULL,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS warehouse_locations (
    id TEXT PRIMARY KEY,
    warehouse_id TEXT,
    code TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS price_lists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    currency_code TEXT NOT NULL DEFAULT 'IRR',
    items_json TEXT NOT NULL DEFAULT '[]',
    is_active INTEGER NOT NULL DEFAULT 1,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS boms (
    id TEXT PRIMARY KEY,
    product_id TEXT,
    name TEXT NOT NULL,
    overhead_cost TEXT NOT NULL DEFAULT '0',
    components_json TEXT NOT NULL DEFAULT '[]',
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS production_orders (
    id TEXT PRIMARY KEY,
    bom_id TEXT NOT NULL,
    order_code TEXT NOT NULL UNIQUE,
    quantity TEXT NOT NULL DEFAULT '1',
    status TEXT NOT NULL DEFAULT 'planned',
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS crm_leads (
    id TEXT PRIMARY KEY,
    full_name TEXT NOT NULL,
    phone TEXT,
    email TEXT,
    source TEXT,
    stage TEXT NOT NULL DEFAULT 'new',
    estimated_value TEXT NOT NULL DEFAULT '0',
    notes TEXT,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS distribution_visits (
    id TEXT PRIMARY KEY,
    route_name TEXT,
    person_name TEXT NOT NULL,
    visit_date TEXT NOT NULL,
    outcome TEXT NOT NULL DEFAULT 'planned',
    notes TEXT,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tenant_plugins_cache (
    plugin_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    version TEXT NOT NULL,
    offline_capability TEXT NOT NULL,
    is_enabled INTEGER NOT NULL DEFAULT 0,
    config_json TEXT NOT NULL DEFAULT '{}',
    cached_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notifications_cache (
    id TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    read_at TEXT,
    cached_at TEXT NOT NULL
);
