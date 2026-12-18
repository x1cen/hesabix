-- Hesabix v2 — 0003: Persons, Catalog, Warehouses, Treasury, Document Lines & Invoices

CREATE TABLE IF NOT EXISTS person_groups (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    name VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS persons (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    person_group_id UUID,
    code VARCHAR(64) NOT NULL,
    alias_name VARCHAR(255) NOT NULL,
    person_types TEXT[] NOT NULL DEFAULT '{}',
    phone VARCHAR(64),
    email VARCHAR(255),
    address TEXT,
    national_id VARCHAR(32),
    version BIGINT NOT NULL DEFAULT 1,
    hlc_ms BIGINT NOT NULL DEFAULT 0,
    hlc_logical INT NOT NULL DEFAULT 0,
    hlc_node BIGINT NOT NULL DEFAULT 0,
    field_clocks JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, person_group_id) REFERENCES person_groups(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS categories (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    parent_id UUID,
    name VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, parent_id) REFERENCES categories(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS products (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    category_id UUID,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    item_type VARCHAR(16) NOT NULL DEFAULT 'product' CHECK (item_type IN ('product', 'service')),
    sale_price NUMERIC(18, 2) NOT NULL DEFAULT 0 CHECK (sale_price >= 0),
    purchase_price NUMERIC(18, 2) NOT NULL DEFAULT 0 CHECK (purchase_price >= 0),
    barcode VARCHAR(128),
    unit VARCHAR(32) NOT NULL DEFAULT 'unit',
    version BIGINT NOT NULL DEFAULT 1,
    hlc_ms BIGINT NOT NULL DEFAULT 0,
    hlc_logical INT NOT NULL DEFAULT 0,
    hlc_node BIGINT NOT NULL DEFAULT 0,
    field_clocks JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, category_id) REFERENCES categories(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS warehouses (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    version BIGINT NOT NULL DEFAULT 1,
    hlc_ms BIGINT NOT NULL DEFAULT 0,
    hlc_logical INT NOT NULL DEFAULT 0,
    hlc_node BIGINT NOT NULL DEFAULT 0,
    field_clocks JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS warehouse_documents (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    fiscal_year_id UUID NOT NULL,
    code VARCHAR(64) NOT NULL,
    provisional_code VARCHAR(64),
    document_date DATE NOT NULL,
    status VARCHAR(16) NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    doc_type VARCHAR(32) NOT NULL
        CHECK (doc_type IN ('receipt', 'issue', 'transfer', 'production_in', 'production_out', 'adjustment')),
    warehouse_id_from UUID,
    warehouse_id_to UUID,
    source_document_id UUID,
    created_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, fiscal_year_id) REFERENCES fiscal_years(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, warehouse_id_from) REFERENCES warehouses(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, warehouse_id_to) REFERENCES warehouses(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, source_document_id) REFERENCES documents(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS warehouse_document_lines (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    warehouse_document_id UUID NOT NULL,
    product_id UUID NOT NULL,
    quantity NUMERIC(18, 6) NOT NULL CHECK (quantity > 0),
    unit_cost_base NUMERIC(18, 6),
    FOREIGN KEY (business_id, warehouse_document_id) REFERENCES warehouse_documents(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS inventory_lots (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    warehouse_id UUID NOT NULL,
    product_id UUID NOT NULL,
    acquired_date DATE NOT NULL,
    initial_qty NUMERIC(18, 6) NOT NULL CHECK (initial_qty > 0),
    remaining_qty NUMERIC(18, 6) NOT NULL CHECK (remaining_qty >= 0),
    unit_cost_base NUMERIC(18, 6) NOT NULL CHECK (unit_cost_base >= 0),
    source_doc_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, warehouse_id) REFERENCES warehouses(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT
);
CREATE INDEX IF NOT EXISTS ix_inventory_lots_lookup ON inventory_lots(business_id, warehouse_id, product_id, acquired_date);

CREATE TABLE IF NOT EXISTS bank_accounts (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    account_number VARCHAR(64),
    sheba_number VARCHAR(32),
    card_number VARCHAR(32),
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    version BIGINT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS cash_registers (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    version BIGINT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS petty_cash (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    version BIGINT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS checks (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    direction VARCHAR(16) NOT NULL CHECK (direction IN ('receivable', 'payable')),
    check_number VARCHAR(64) NOT NULL,
    sayad_code VARCHAR(16),
    person_id UUID,
    bank_account_id UUID,
    issue_date DATE NOT NULL,
    due_date DATE NOT NULL,
    amount NUMERIC(18, 2) NOT NULL CHECK (amount > 0),
    status VARCHAR(16) NOT NULL DEFAULT 'in_hand'
        CHECK (status IN ('in_hand', 'deposited', 'cleared', 'bounced', 'endorsed', 'cancelled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, check_number),
    UNIQUE (business_id, sayad_code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, bank_account_id) REFERENCES bank_accounts(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS document_lines (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_id UUID NOT NULL,
    account_id UUID NOT NULL,
    person_id UUID,
    product_id UUID,
    bank_account_id UUID,
    cash_register_id UUID,
    petty_cash_id UUID,
    check_id UUID,
    quantity NUMERIC(18, 6),
    debit NUMERIC(18, 2) NOT NULL DEFAULT 0 CHECK (debit >= 0),
    credit NUMERIC(18, 2) NOT NULL DEFAULT 0 CHECK (credit >= 0),
    exchange_rate NUMERIC(24, 10) NOT NULL DEFAULT 1 CHECK (exchange_rate > 0),
    debit_base NUMERIC(24, 6) NOT NULL DEFAULT 0 CHECK (debit_base >= 0),
    credit_base NUMERIC(24, 6) NOT NULL DEFAULT 0 CHECK (credit_base >= 0),
    description TEXT,
    CHECK (NOT (debit > 0 AND credit > 0)),
    FOREIGN KEY (business_id, document_id) REFERENCES documents(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, account_id) REFERENCES accounts(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, bank_account_id) REFERENCES bank_accounts(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, cash_register_id) REFERENCES cash_registers(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, petty_cash_id) REFERENCES petty_cash(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, check_id) REFERENCES checks(business_id, id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS ix_document_lines_doc ON document_lines(business_id, document_id);
CREATE INDEX IF NOT EXISTS ix_document_lines_account ON document_lines(business_id, account_id);

CREATE TABLE IF NOT EXISTS invoice_item_lines (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_id UUID NOT NULL,
    product_id UUID NOT NULL,
    quantity NUMERIC(18, 6) NOT NULL CHECK (quantity > 0),
    unit_price NUMERIC(18, 2) NOT NULL CHECK (unit_price >= 0),
    discount NUMERIC(18, 2) NOT NULL DEFAULT 0 CHECK (discount >= 0),
    tax NUMERIC(18, 2) NOT NULL DEFAULT 0 CHECK (tax >= 0),
    ledger_unit_cogs NUMERIC(18, 6),
    ledger_line_cogs NUMERIC(18, 2),
    ledger_line_gross_profit NUMERIC(18, 2),
    ledger_recognition_event VARCHAR(40),
    description TEXT,
    FOREIGN KEY (business_id, document_id) REFERENCES documents(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT
);
CREATE INDEX IF NOT EXISTS ix_invoice_items_doc ON invoice_item_lines(business_id, document_id);
