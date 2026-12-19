-- Hesabix v2 — 0013: Wave 4 (CRM, Commerce, Procurement, Fixed Assets, Payroll, Classified OA, Marketplace)

CREATE TABLE IF NOT EXISTS crm_leads (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    full_name VARCHAR(255) NOT NULL,
    phone VARCHAR(64),
    email VARCHAR(255),
    source VARCHAR(64),
    stage VARCHAR(32) NOT NULL DEFAULT 'new'
        CHECK (stage IN ('new', 'contacted', 'qualified', 'proposal', 'won', 'lost')),
    estimated_value NUMERIC(24, 2) NOT NULL DEFAULT 0,
    notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS crm_activities (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    lead_id UUID,
    person_id UUID,
    activity_type VARCHAR(32) NOT NULL,
    summary TEXT NOT NULL,
    due_at TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, lead_id) REFERENCES crm_leads(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS crm_pipelines (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    name VARCHAR(255) NOT NULL,
    stages JSONB NOT NULL DEFAULT '["lead","qualified","proposal","won","lost"]'::jsonb,
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS crm_deals (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    pipeline_id UUID NOT NULL,
    person_id UUID,
    title VARCHAR(255) NOT NULL,
    stage VARCHAR(64) NOT NULL,
    amount NUMERIC(24, 2) NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, pipeline_id) REFERENCES crm_pipelines(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS customer_club_tiers (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    name VARCHAR(128) NOT NULL,
    min_points BIGINT NOT NULL DEFAULT 0,
    discount_percent NUMERIC(6, 3) NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS customer_club_points (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    person_id UUID NOT NULL,
    points_delta BIGINT NOT NULL,
    reason VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS warranties (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    product_id UUID NOT NULL,
    person_id UUID,
    serial_number VARCHAR(191) NOT NULL,
    starts_on DATE NOT NULL,
    expires_on DATE NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'claimed', 'expired', 'void')),
    FOREIGN KEY (business_id, product_id) REFERENCES products(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS distribution_routes (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    region VARCHAR(128),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS distribution_visits (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    route_id UUID,
    person_id UUID,
    visited_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    outcome VARCHAR(64) NOT NULL DEFAULT 'visited',
    notes TEXT,
    FOREIGN KEY (business_id, route_id) REFERENCES distribution_routes(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS repair_tickets (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    person_id UUID,
    device_name VARCHAR(255) NOT NULL,
    serial_number VARCHAR(191),
    issue_description TEXT NOT NULL,
    estimated_cost NUMERIC(24, 2) NOT NULL DEFAULT 0,
    status VARCHAR(24) NOT NULL DEFAULT 'received'
        CHECK (status IN ('received', 'diagnosing', 'waiting_parts', 'repaired', 'delivered', 'cancelled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS procurement_rfqs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    title VARCHAR(255) NOT NULL,
    public_token_sha256 CHAR(64) NOT NULL UNIQUE,
    items_json JSONB NOT NULL DEFAULT '[]'::jsonb,
    status VARCHAR(24) NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'awarded', 'closed')),
    deadline DATE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS procurement_orders (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    supplier_person_id UUID,
    rfq_id UUID,
    order_code VARCHAR(64) NOT NULL,
    total_amount NUMERIC(24, 2) NOT NULL DEFAULT 0,
    status VARCHAR(24) NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'approved', 'received', 'cancelled')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, order_code),
    FOREIGN KEY (business_id, supplier_person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS fixed_assets (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    acquisition_date DATE NOT NULL,
    cost NUMERIC(24, 2) NOT NULL CHECK (cost > 0),
    salvage_value NUMERIC(24, 2) NOT NULL DEFAULT 0 CHECK (salvage_value >= 0),
    accumulated_depreciation NUMERIC(24, 2) NOT NULL DEFAULT 0 CHECK (accumulated_depreciation >= 0),
    method VARCHAR(32) NOT NULL DEFAULT 'straight_line' CHECK (method IN ('straight_line', 'declining_balance')),
    useful_months INT NOT NULL DEFAULT 60,
    annual_rate_percent NUMERIC(6, 3) NOT NULL DEFAULT 0,
    UNIQUE (business_id, code)
);

CREATE TABLE IF NOT EXISTS work_centers (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    hourly_cost NUMERIC(24, 2) NOT NULL DEFAULT 0,
    UNIQUE (business_id, code)
);

CREATE TABLE IF NOT EXISTS production_routings (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    bom_id UUID NOT NULL,
    work_center_id UUID,
    step_order INT NOT NULL DEFAULT 1,
    operation_name VARCHAR(255) NOT NULL,
    estimated_minutes INT NOT NULL DEFAULT 0,
    FOREIGN KEY (business_id, bom_id) REFERENCES boms(business_id, id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS payroll_employees (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    employee_code VARCHAR(64) NOT NULL,
    full_name VARCHAR(255) NOT NULL,
    national_id VARCHAR(32),
    insurance_number VARCHAR(64),
    base_salary_rial NUMERIC(24, 2) NOT NULL CHECK (base_salary_rial >= 0),
    housing_allowance_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    grocery_allowance_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    child_allowance_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, employee_code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS payroll_runs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    period_label VARCHAR(32) NOT NULL,
    total_gross_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    total_net_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    total_sso_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    total_tax_rial NUMERIC(24, 2) NOT NULL DEFAULT 0,
    status VARCHAR(24) NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted')),
    voucher_document_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS payroll_slips (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    run_id UUID NOT NULL,
    employee_id UUID NOT NULL,
    gross_rial NUMERIC(24, 2) NOT NULL,
    employee_sso_rial NUMERIC(24, 2) NOT NULL,
    employer_sso_rial NUMERIC(24, 2) NOT NULL,
    unemployment_insurance_rial NUMERIC(24, 2) NOT NULL,
    income_tax_rial NUMERIC(24, 2) NOT NULL,
    net_payable_rial NUMERIC(24, 2) NOT NULL,
    FOREIGN KEY (business_id, run_id) REFERENCES payroll_runs(business_id, id) ON DELETE CASCADE,
    FOREIGN KEY (business_id, employee_id) REFERENCES payroll_employees(business_id, id) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS oa_letters (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    letter_no VARCHAR(64) NOT NULL,
    subject VARCHAR(255) NOT NULL,
    body TEXT NOT NULL,
    direction VARCHAR(16) NOT NULL DEFAULT 'internal' CHECK (direction IN ('incoming', 'outgoing', 'internal')),
    classification_level VARCHAR(24) NOT NULL DEFAULT 'internal'
        CHECK (classification_level IN ('public', 'internal', 'confidential', 'secret')),
    status VARCHAR(24) NOT NULL DEFAULT 'draft',
    created_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, letter_no),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS oa_letter_routes (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    letter_id UUID NOT NULL,
    to_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    instruction TEXT,
    routed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, letter_id) REFERENCES oa_letters(business_id, id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS marketplace_installs (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    listing_slug VARCHAR(128) NOT NULL,
    installed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, listing_slug)
);

DO $$
DECLARE
    tbl TEXT;
    wave4_tables TEXT[] := ARRAY[
        'crm_leads', 'crm_activities', 'crm_pipelines', 'crm_deals',
        'customer_club_tiers', 'customer_club_points', 'warranties',
        'distribution_routes', 'distribution_visits', 'repair_tickets',
        'procurement_rfqs', 'procurement_orders', 'fixed_assets',
        'work_centers', 'production_routings', 'payroll_employees',
        'payroll_runs', 'payroll_slips', 'oa_letters', 'oa_letter_routes',
        'marketplace_installs'
    ];
BEGIN
    FOREACH tbl IN ARRAY wave4_tables LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;
