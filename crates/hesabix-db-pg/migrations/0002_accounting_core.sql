-- Hesabix v2 — 0002: Chart of Accounts, Projects, Journal Documents & Code Mappings

CREATE TABLE IF NOT EXISTS accounts (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    parent_id UUID,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    account_type VARCHAR(32) NOT NULL
        CHECK (account_type IN ('asset', 'liability', 'equity', 'revenue', 'expense')),
    version BIGINT NOT NULL DEFAULT 1,
    hlc_ms BIGINT NOT NULL DEFAULT 0,
    hlc_logical INT NOT NULL DEFAULT 0,
    hlc_node BIGINT NOT NULL DEFAULT 0,
    field_clocks JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, parent_id) REFERENCES accounts(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS projects (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS documents (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    fiscal_year_id UUID NOT NULL,
    currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    created_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    project_id UUID,
    code VARCHAR(64) NOT NULL,
    provisional_code VARCHAR(64),
    document_date DATE NOT NULL,
    registered_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    document_type VARCHAR(64) NOT NULL,
    status VARCHAR(16) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'posted', 'reversed')),
    is_proforma BOOLEAN NOT NULL DEFAULT FALSE,
    description TEXT,
    extra_info JSONB NOT NULL DEFAULT '{}'::jsonb,
    version BIGINT NOT NULL DEFAULT 1,
    hlc_ms BIGINT NOT NULL DEFAULT 0,
    hlc_logical INT NOT NULL DEFAULT 0,
    hlc_node BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, fiscal_year_id) REFERENCES fiscal_years(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, project_id) REFERENCES projects(business_id, id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS ix_documents_biz_fy_date ON documents(business_id, fiscal_year_id, document_date);
CREATE INDEX IF NOT EXISTS ix_documents_provisional ON documents(business_id, provisional_code) WHERE provisional_code IS NOT NULL;

CREATE TABLE IF NOT EXISTS document_code_mappings (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_id UUID NOT NULL,
    provisional_code VARCHAR(64) NOT NULL,
    canonical_code VARCHAR(64) NOT NULL,
    mapped_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, document_id),
    UNIQUE (business_id, provisional_code),
    FOREIGN KEY (business_id, document_id) REFERENCES documents(business_id, id) ON DELETE CASCADE
);
