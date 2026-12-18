-- Hesabix v2 Pure Greenfield Schema — 0001: Identity, Tenants & Security Controls
-- Runtime role `hesabix_app` MUST be NOSUPERUSER NOBYPASSRLS.

CREATE TABLE IF NOT EXISTS currencies (
    id UUID PRIMARY KEY,
    code VARCHAR(16) NOT NULL UNIQUE,
    title VARCHAR(100) NOT NULL,
    symbol VARCHAR(16) NOT NULL,
    decimal_places SMALLINT NOT NULL DEFAULT 2 CHECK (decimal_places BETWEEN 0 AND 6),
    round_monetary_amounts BOOLEAN NOT NULL DEFAULT TRUE,
    rounding_strategy VARCHAR(32) NOT NULL DEFAULT 'half_away_from_zero',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY,
    email VARCHAR(255) UNIQUE,
    mobile VARCHAR(32) UNIQUE,
    first_name VARCHAR(100),
    last_name VARCHAR(100),
    password_hash TEXT NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    email_verified BOOLEAN NOT NULL DEFAULT FALSE,
    mobile_verified BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (email IS NOT NULL OR mobile IS NOT NULL)
);

CREATE TABLE IF NOT EXISTS refresh_sessions (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    family_id UUID NOT NULL,
    device_id UUID NOT NULL,
    token_hash VARCHAR(64) NOT NULL UNIQUE,
    rotated_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_refresh_sessions_family ON refresh_sessions(family_id);
CREATE INDEX IF NOT EXISTS ix_refresh_sessions_user ON refresh_sessions(user_id);

CREATE TABLE IF NOT EXISTS businesses (
    id UUID PRIMARY KEY,
    owner_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    name VARCHAR(255) NOT NULL,
    business_type VARCHAR(32) NOT NULL,
    business_field VARCHAR(32) NOT NULL,
    default_currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    national_id VARCHAR(32),
    economic_id VARCHAR(64),
    inventory_negative_policy VARCHAR(16) NOT NULL DEFAULT 'block'
        CHECK (inventory_negative_policy IN ('block', 'warn', 'allow')),
    deleted_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_businesses_owner ON businesses(owner_id);

CREATE TABLE IF NOT EXISTS api_keys (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key_hash VARCHAR(64) NOT NULL UNIQUE,
    key_type VARCHAR(16) NOT NULL CHECK (key_type IN ('personal', 'mcp')),
    business_id UUID REFERENCES businesses(id) ON DELETE CASCADE,
    name VARCHAR(100) NOT NULL,
    scopes TEXT[] NOT NULL DEFAULT '{}',
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    -- MCP credentials MUST be pinned to exactly one business (R-11).
    CHECK (key_type <> 'mcp' OR business_id IS NOT NULL)
);

CREATE TABLE IF NOT EXISTS business_currencies (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    currency_id UUID NOT NULL REFERENCES currencies(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, currency_id)
);

CREATE TABLE IF NOT EXISTS business_permissions (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    permissions JSONB NOT NULL DEFAULT '[]'::jsonb,
    membership_expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, user_id)
);

CREATE TABLE IF NOT EXISTS fiscal_years (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    title VARCHAR(255) NOT NULL,
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    is_closed BOOLEAN NOT NULL DEFAULT FALSE,
    is_last BOOLEAN NOT NULL DEFAULT FALSE,
    inventory_valuation_method VARCHAR(32) NOT NULL DEFAULT 'fifo'
        CHECK (inventory_valuation_method IN ('fifo', 'lifo', 'weighted_average')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (end_date >= start_date),
    UNIQUE (business_id, id)
);
CREATE INDEX IF NOT EXISTS ix_fiscal_years_business ON fiscal_years(business_id);

CREATE TABLE IF NOT EXISTS business_document_numbering_settings (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_type VARCHAR(64) NOT NULL,
    prefix VARCHAR(20),
    include_date BOOLEAN NOT NULL DEFAULT TRUE,
    calendar_type VARCHAR(16) NOT NULL DEFAULT 'jalali'
        CHECK (calendar_type IN ('gregorian', 'jalali')),
    separator VARCHAR(8) NOT NULL DEFAULT '-',
    start_number BIGINT NOT NULL DEFAULT 1 CHECK (start_number >= 1),
    number_padding INT NOT NULL DEFAULT 4 CHECK (number_padding BETWEEN 1 AND 12),
    reset_period VARCHAR(16) NOT NULL DEFAULT 'yearly'
        CHECK (reset_period IN ('never', 'yearly', 'monthly', 'daily')),
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, document_type)
);

CREATE TABLE IF NOT EXISTS document_number_counters (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    document_type VARCHAR(64) NOT NULL,
    bucket_key VARCHAR(32) NOT NULL,
    next_seq BIGINT NOT NULL DEFAULT 1 CHECK (next_seq >= 1),
    PRIMARY KEY (business_id, document_type, bucket_key)
);

CREATE TABLE IF NOT EXISTS firewall_rules (
    id UUID PRIMARY KEY,
    cidr TEXT NOT NULL,
    path_prefix TEXT NOT NULL DEFAULT '/',
    method VARCHAR(16) NOT NULL DEFAULT '*',
    action VARCHAR(16) NOT NULL CHECK (action IN ('deny', 'allow')),
    note TEXT,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id UUID PRIMARY KEY,
    business_id UUID REFERENCES businesses(id) ON DELETE CASCADE,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    event_type VARCHAR(64) NOT NULL,
    entity_type VARCHAR(64),
    entity_id UUID,
    details JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_audit_logs_biz_time ON audit_logs(business_id, created_at DESC);
