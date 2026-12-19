-- Hesabix v2 — 0010: Complete All 18 Wave-1 Partial Routers (FORCE RLS)

CREATE TABLE IF NOT EXISTS business_data_table_settings (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    table_key VARCHAR(128) NOT NULL,
    settings_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, user_id, table_key)
);

CREATE TABLE IF NOT EXISTS business_invitations (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    invitee_identifier VARCHAR(255) NOT NULL,
    token_sha256 CHAR(64) NOT NULL UNIQUE,
    permissions JSONB NOT NULL DEFAULT '[]'::jsonb,
    invited_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    expires_at TIMESTAMPTZ NOT NULL,
    accepted_at TIMESTAMPTZ,
    accepted_by_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_biz_invites_biz ON business_invitations(business_id, created_at DESC);

CREATE TABLE IF NOT EXISTS report_templates (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    slug VARCHAR(128) NOT NULL,
    name VARCHAR(255) NOT NULL,
    template_kind VARCHAR(64) NOT NULL,
    html_body TEXT NOT NULL,
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, slug)
);

CREATE TABLE IF NOT EXISTS frequent_descriptions (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    scope VARCHAR(32) NOT NULL DEFAULT 'all'
        CHECK (scope IN ('invoice', 'treasury', 'journal', 'warehouse', 'all')),
    label VARCHAR(128) NOT NULL,
    text TEXT NOT NULL,
    usage_count BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS document_code_reservations (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_type VARCHAR(64) NOT NULL,
    bucket_key VARCHAR(32) NOT NULL,
    device_id UUID NOT NULL,
    start_seq BIGINT NOT NULL CHECK (start_seq >= 1),
    end_seq BIGINT NOT NULL CHECK (end_seq >= start_seq),
    used_count BIGINT NOT NULL DEFAULT 0 CHECK (used_count >= 0),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_code_res_biz_dev ON document_code_reservations(business_id, device_id);

CREATE TABLE IF NOT EXISTS product_attributes (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    allowed_values JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code)
);

CREATE TABLE IF NOT EXISTS catalog_spec_fields (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    category_id UUID,
    field_code VARCHAR(64) NOT NULL,
    label VARCHAR(255) NOT NULL,
    data_type VARCHAR(24) NOT NULL DEFAULT 'text'
        CHECK (data_type IN ('text', 'number', 'select', 'bool')),
    is_required BOOLEAN NOT NULL DEFAULT FALSE,
    options JSONB NOT NULL DEFAULT '[]'::jsonb,
    UNIQUE (business_id, field_code),
    FOREIGN KEY (business_id, category_id) REFERENCES categories(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS product_variants (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    product_id UUID NOT NULL,
    sku VARCHAR(128) NOT NULL,
    barcode VARCHAR(128),
    attributes_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    price_override NUMERIC(24, 2) CHECK (price_override IS NULL OR price_override >= 0),
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, sku),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS product_bundles (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    bundle_product_id UUID NOT NULL,
    component_product_id UUID NOT NULL,
    quantity NUMERIC(18, 6) NOT NULL CHECK (quantity > 0),
    UNIQUE (business_id, bundle_product_id, component_product_id),
    CHECK (bundle_product_id <> component_product_id),
    FOREIGN KEY (business_id, bundle_product_id) REFERENCES products(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, component_product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS product_instances (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    product_id UUID NOT NULL,
    warehouse_id UUID,
    serial_number VARCHAR(191) NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'in_stock'
        CHECK (status IN ('in_stock', 'reserved', 'sold', 'returned', 'defective')),
    warranty_until DATE,
    notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, serial_number),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, warehouse_id) REFERENCES warehouses(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS warehouse_locations (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    warehouse_id UUID NOT NULL,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    UNIQUE (business_id, warehouse_id, code),
    FOREIGN KEY (business_id, warehouse_id) REFERENCES warehouses(business_id, id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS price_lists (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    person_group_id UUID,
    valid_from DATE,
    valid_until DATE,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, person_group_id) REFERENCES person_groups(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS price_list_items (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    price_list_id UUID NOT NULL,
    product_id UUID NOT NULL,
    min_qty NUMERIC(18, 6) NOT NULL DEFAULT 1 CHECK (min_qty >= 0),
    unit_price NUMERIC(24, 2) NOT NULL CHECK (unit_price >= 0),
    PRIMARY KEY (business_id, price_list_id, product_id, min_qty),
    FOREIGN KEY (business_id, price_list_id) REFERENCES price_lists(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS loan_facilities (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    bank_account_id UUID,
    liability_account_id UUID NOT NULL,
    interest_account_id UUID,
    title VARCHAR(255) NOT NULL,
    principal_amount NUMERIC(24, 2) NOT NULL CHECK (principal_amount > 0),
    annual_interest_percent NUMERIC(8, 4) NOT NULL DEFAULT 0 CHECK (annual_interest_percent >= 0),
    installment_count INT NOT NULL CHECK (installment_count BETWEEN 1 AND 240),
    first_due_date DATE NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'settled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, bank_account_id) REFERENCES bank_accounts(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, liability_account_id) REFERENCES accounts(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, interest_account_id) REFERENCES accounts(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS loan_installments (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    loan_id UUID NOT NULL,
    installment_no INT NOT NULL CHECK (installment_no >= 1),
    due_date DATE NOT NULL,
    principal_due NUMERIC(24, 2) NOT NULL CHECK (principal_due >= 0),
    interest_due NUMERIC(24, 2) NOT NULL CHECK (interest_due >= 0),
    total_due NUMERIC(24, 2) NOT NULL CHECK (total_due >= 0),
    paid_at TIMESTAMPTZ,
    payment_document_id UUID,
    UNIQUE (business_id, loan_id, installment_no),
    FOREIGN KEY (business_id, loan_id) REFERENCES loan_facilities(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, payment_document_id) REFERENCES documents(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS goods_expense_income (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    kind VARCHAR(16) NOT NULL CHECK (kind IN ('expense', 'income')),
    product_id UUID NOT NULL,
    quantity NUMERIC(18, 6) NOT NULL DEFAULT 0 CHECK (quantity >= 0),
    amount NUMERIC(24, 2) NOT NULL CHECK (amount > 0),
    document_id UUID,
    description TEXT,
    entry_date DATE NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, document_id) REFERENCES documents(business_id, id) ON DELETE SET NULL
);

DO $$
DECLARE
    tbl TEXT;
    wave1_tables TEXT[] := ARRAY[
        'business_data_table_settings',
        'business_invitations',
        'report_templates',
        'frequent_descriptions',
        'document_code_reservations',
        'product_attributes',
        'catalog_spec_fields',
        'product_variants',
        'product_bundles',
        'product_instances',
        'warehouse_locations',
        'price_lists',
        'price_list_items',
        'loan_facilities',
        'loan_installments',
        'goods_expense_income'
    ];
BEGIN
    FOREACH tbl IN ARRAY wave1_tables LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;
