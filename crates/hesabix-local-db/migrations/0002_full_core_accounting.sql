-- Hesabix v2 Encrypted Local SQLCipher Migration 0002: Full Core Accounting Engine
-- Zero SQLite REAL columns allowed (R-01, G1): all amounts, quantities & rates are normalized decimal TEXT.

CREATE TABLE IF NOT EXISTS categories (
    id TEXT PRIMARY KEY,
    parent_id TEXT,
    name TEXT NOT NULL,
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS person_groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    server_version INTEGER NOT NULL DEFAULT 0,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS person_meta (
    person_id TEXT PRIMARY KEY,
    opening_balance TEXT NOT NULL DEFAULT '0',
    balance TEXT NOT NULL DEFAULT '0',
    credit_limit TEXT NOT NULL DEFAULT '0',
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS product_meta (
    product_id TEXT PRIMARY KEY,
    category_name TEXT,
    stock_qty TEXT NOT NULL DEFAULT '0',
    min_stock TEXT NOT NULL DEFAULT '0',
    tax_percent TEXT NOT NULL DEFAULT '0',
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS bank_accounts (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    bank_name TEXT,
    account_number TEXT,
    card_number TEXT,
    sheba_number TEXT,
    balance TEXT NOT NULL DEFAULT '0',
    is_active INTEGER NOT NULL DEFAULT 1,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cash_registers (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    balance TEXT NOT NULL DEFAULT '0',
    is_active INTEGER NOT NULL DEFAULT 1,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS petty_cash (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    holder_name TEXT,
    balance TEXT NOT NULL DEFAULT '0',
    is_active INTEGER NOT NULL DEFAULT 1,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS treasury_entries (
    id TEXT PRIMARY KEY,
    document_id TEXT,
    provisional_code TEXT,
    entry_kind TEXT NOT NULL,
    entry_date TEXT NOT NULL,
    amount TEXT NOT NULL,
    person_id TEXT,
    person_name TEXT,
    source_kind TEXT,
    source_id TEXT,
    source_name TEXT,
    target_kind TEXT,
    target_id TEXT,
    target_name TEXT,
    category TEXT,
    reference_no TEXT,
    description TEXT,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_treasury_date ON treasury_entries(entry_date DESC, created_at DESC);

CREATE TABLE IF NOT EXISTS checks (
    id TEXT PRIMARY KEY,
    direction TEXT NOT NULL,
    check_number TEXT NOT NULL,
    sayad_code TEXT,
    bank_name TEXT,
    person_id TEXT,
    person_name TEXT,
    bank_account_id TEXT,
    bank_account_name TEXT,
    issue_date TEXT NOT NULL,
    due_date TEXT NOT NULL,
    amount TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'in_hand',
    notes TEXT,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_checks_due ON checks(due_date ASC, status);

CREATE TABLE IF NOT EXISTS warehouse_documents (
    id TEXT PRIMARY KEY,
    provisional_code TEXT,
    doc_type TEXT NOT NULL,
    document_date TEXT NOT NULL,
    warehouse_from_id TEXT,
    warehouse_to_id TEXT,
    product_id TEXT NOT NULL,
    product_name TEXT NOT NULL,
    quantity TEXT NOT NULL,
    unit_cost TEXT NOT NULL DEFAULT '0',
    notes TEXT,
    sync_state TEXT NOT NULL DEFAULT 'pending_sync',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_wh_docs_date ON warehouse_documents(document_date DESC, created_at DESC);

CREATE TABLE IF NOT EXISTS journal_lines (
    id TEXT PRIMARY KEY,
    document_id TEXT NOT NULL,
    account_code TEXT NOT NULL,
    account_name TEXT NOT NULL,
    account_type TEXT NOT NULL,
    person_id TEXT,
    debit TEXT NOT NULL DEFAULT '0',
    credit TEXT NOT NULL DEFAULT '0',
    description TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_jlines_doc ON journal_lines(document_id);
CREATE INDEX IF NOT EXISTS ix_jlines_acct ON journal_lines(account_code);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
