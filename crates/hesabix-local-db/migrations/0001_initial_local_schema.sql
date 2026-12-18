-- Hesabix v2 Encrypted Local SQLCipher Mirror Schema
-- Zero SQLite REAL columns allowed (R-01, G1): all amounts, quantities & rates are normalized decimal TEXT.

CREATE TABLE IF NOT EXISTS sync_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    business_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    device_short TEXT NOT NULL,
    last_server_seq INTEGER NOT NULL DEFAULT 0,
    last_sync_at TEXT,
    hlc_ms INTEGER NOT NULL DEFAULT 0,
    hlc_logical INTEGER NOT NULL DEFAULT 0,
    hlc_node INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS local_device_counters (
    doc_type TEXT PRIMARY KEY,
    next_seq INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    parent_id TEXT,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    account_type TEXT NOT NULL,
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'synced',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS persons (
    id TEXT PRIMARY KEY,
    person_group_id TEXT,
    code TEXT NOT NULL UNIQUE,
    alias_name TEXT NOT NULL,
    search_fold TEXT NOT NULL,
    person_types_json TEXT NOT NULL DEFAULT '[]',
    phone TEXT,
    email TEXT,
    address TEXT,
    national_id TEXT,
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'synced',
    updated_at TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_persons USING fts5(
    person_id UNINDEXED,
    search_fold,
    code
);

CREATE TABLE IF NOT EXISTS products (
    id TEXT PRIMARY KEY,
    category_id TEXT,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    search_fold TEXT NOT NULL,
    item_type TEXT NOT NULL DEFAULT 'product',
    sale_price TEXT NOT NULL DEFAULT '0',
    purchase_price TEXT NOT NULL DEFAULT '0',
    barcode TEXT,
    unit TEXT NOT NULL DEFAULT 'unit',
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'synced',
    updated_at TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_products USING fts5(
    product_id UNINDEXED,
    search_fold,
    code,
    barcode
);

CREATE TABLE IF NOT EXISTS warehouses (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 1,
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'synced',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS documents (
    id TEXT PRIMARY KEY,
    fiscal_year_id TEXT NOT NULL,
    currency_id TEXT NOT NULL,
    code TEXT,
    provisional_code TEXT,
    document_date TEXT NOT NULL,
    document_type TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'posted',
    description TEXT,
    payload_json TEXT NOT NULL,
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_local_docs_code ON documents(code);
CREATE INDEX IF NOT EXISTS ix_local_docs_prov ON documents(provisional_code);

CREATE TABLE IF NOT EXISTS document_code_mappings (
    document_id TEXT PRIMARY KEY,
    provisional_code TEXT NOT NULL UNIQUE,
    canonical_code TEXT NOT NULL,
    mapped_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS outbox_ops (
    op_id TEXT PRIMARY KEY,
    idempotency_key TEXT NOT NULL UNIQUE,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    op_kind TEXT NOT NULL,
    tier TEXT NOT NULL,
    base_version INTEGER NOT NULL DEFAULT 0,
    hlc_ms INTEGER NOT NULL,
    hlc_logical INTEGER NOT NULL,
    hlc_node INTEGER NOT NULL,
    depends_on_op_id TEXT,
    provisional_code TEXT,
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    retry_count INTEGER NOT NULL DEFAULT 0,
    next_retry_at TEXT,
    last_error TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_outbox_status ON outbox_ops(status, created_at);
CREATE INDEX IF NOT EXISTS ix_outbox_entity ON outbox_ops(entity_type, entity_id);

CREATE TABLE IF NOT EXISTS sync_conflicts (
    id TEXT PRIMARY KEY,
    op_id TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    message TEXT NOT NULL,
    local_payload_json TEXT NOT NULL,
    server_snapshot_json TEXT,
    resolution TEXT,
    resolved_at TEXT,
    created_at TEXT NOT NULL
);
