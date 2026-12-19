-- Hesabix v2 — 0012: Wave 3 (Tax/Moadian, FX Revaluation, BOM/Production, Jobs)

CREATE TABLE IF NOT EXISTS tax_units (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(32) NOT NULL,
    title VARCHAR(128) NOT NULL,
    UNIQUE (business_id, code)
);

CREATE TABLE IF NOT EXISTS tax_types (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(32) NOT NULL,
    title VARCHAR(128) NOT NULL,
    UNIQUE (business_id, code)
);

CREATE TABLE IF NOT EXISTS tax_product_codes (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    product_id UUID,
    sstid VARCHAR(32) NOT NULL,
    description VARCHAR(255) NOT NULL,
    vat_rate_percent NUMERIC(6, 3) NOT NULL DEFAULT 10,
    is_taxable BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, sstid),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS moadian_settings (
    business_id UUID PRIMARY KEY REFERENCES businesses(id) ON DELETE CASCADE,
    fiscal_memory_id VARCHAR(16) NOT NULL,
    seller_tin VARCHAR(32) NOT NULL,
    private_key_pem TEXT,
    is_sandbox BOOLEAN NOT NULL DEFAULT TRUE,
    is_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS moadian_invoices (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_id UUID,
    tax_id VARCHAR(32) NOT NULL,
    internal_serial BIGINT NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'pending', 'accepted', 'rejected')),
    reference_id VARCHAR(128),
    payload_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    response_json JSONB,
    submitted_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, tax_id),
    FOREIGN KEY (business_id, document_id) REFERENCES documents(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS business_currency_rates (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    rate NUMERIC(24, 8) NOT NULL CHECK (rate > 0),
    effective_date DATE NOT NULL,
    source VARCHAR(32) NOT NULL DEFAULT 'manual',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, currency_id, effective_date)
);

CREATE TABLE IF NOT EXISTS global_fx_rates (
    id UUID PRIMARY KEY,
    currency_code VARCHAR(16) NOT NULL,
    rate_to_irr NUMERIC(24, 6) NOT NULL CHECK (rate_to_irr > 0),
    provider VARCHAR(64) NOT NULL DEFAULT 'manual',
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS fx_auto_sync_settings (
    business_id UUID PRIMARY KEY REFERENCES businesses(id) ON DELETE CASCADE,
    is_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    provider VARCHAR(64) NOT NULL DEFAULT 'cb_iran',
    interval_minutes INT NOT NULL DEFAULT 60 CHECK (interval_minutes BETWEEN 15 AND 1440),
    last_synced_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS boms (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    finished_product_id UUID NOT NULL,
    overhead_cost NUMERIC(24, 2) NOT NULL DEFAULT 0 CHECK (overhead_cost >= 0),
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, finished_product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS bom_components (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    bom_id UUID NOT NULL,
    component_product_id UUID NOT NULL,
    qty_per_unit NUMERIC(18, 6) NOT NULL CHECK (qty_per_unit > 0),
    waste_percent NUMERIC(6, 3) NOT NULL DEFAULT 0 CHECK (waste_percent >= 0 AND waste_percent <= 100),
    FOREIGN KEY (business_id, bom_id) REFERENCES boms(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, component_product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS production_orders (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    bom_id UUID NOT NULL,
    warehouse_id UUID NOT NULL,
    order_code VARCHAR(64) NOT NULL,
    output_qty NUMERIC(18, 6) NOT NULL CHECK (output_qty > 0),
    status VARCHAR(24) NOT NULL DEFAULT 'planned'
        CHECK (status IN ('planned', 'in_progress', 'completed', 'cancelled')),
    total_cost NUMERIC(24, 2) NOT NULL DEFAULT 0,
    unit_cost NUMERIC(24, 4) NOT NULL DEFAULT 0,
    completed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, order_code),
    FOREIGN KEY (business_id, bom_id) REFERENCES boms(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, warehouse_id) REFERENCES warehouses(business_id, id) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS background_jobs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    job_type VARCHAR(64) NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'completed', 'failed')),
    payload_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    result_json JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ
);

DO $$
DECLARE
    tbl TEXT;
    wave3_tables TEXT[] := ARRAY[
        'tax_units',
        'tax_types',
        'tax_product_codes',
        'moadian_settings',
        'moadian_invoices',
        'business_currency_rates',
        'fx_auto_sync_settings',
        'boms',
        'bom_components',
        'production_orders',
        'background_jobs'
    ];
BEGIN
    FOREACH tbl IN ARRAY wave3_tables LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;
