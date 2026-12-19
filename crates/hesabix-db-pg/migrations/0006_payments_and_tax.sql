-- Hesabix v2 — 0006: Tax/VAT Rates, Iranian Payment Gateways & Callback Routing

CREATE TABLE IF NOT EXISTS tax_rates (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    code VARCHAR(64) NOT NULL,
    name VARCHAR(255) NOT NULL,
    rate_percent NUMERIC(6, 3) NOT NULL CHECK (rate_percent >= 0 AND rate_percent <= 100),
    mode VARCHAR(24) NOT NULL DEFAULT 'exclusive'
        CHECK (mode IN ('exclusive', 'inclusive', 'exempt', 'zero_rated')),
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, code),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS payment_gateways (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    provider VARCHAR(32) NOT NULL
        CHECK (provider IN ('zarinpal', 'zibal', 'idpay', 'digipay')),
    display_name VARCHAR(255) NOT NULL,
    merchant_id VARCHAR(255) NOT NULL,
    api_secret TEXT,
    callback_base_url TEXT NOT NULL,
    webhook_secret TEXT,
    is_sandbox BOOLEAN NOT NULL DEFAULT TRUE,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    settlement_account_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, settlement_account_id) REFERENCES accounts(business_id, id) ON DELETE SET NULL
);

CREATE TABLE IF NOT EXISTS payment_intents (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    gateway_id UUID NOT NULL,
    provider VARCHAR(32) NOT NULL
        CHECK (provider IN ('zarinpal', 'zibal', 'idpay', 'digipay')),
    amount_rial NUMERIC(24, 2) NOT NULL CHECK (amount_rial > 0),
    authority VARCHAR(191) NOT NULL,
    callback_token_sha256 CHAR(64) NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'verified', 'failed', 'cancelled', 'expired')),
    ref_id VARCHAR(191),
    card_pan_masked VARCHAR(64),
    payment_url TEXT NOT NULL,
    callback_url TEXT NOT NULL,
    description TEXT NOT NULL,
    document_id UUID,
    person_id UUID,
    fiscal_year_id UUID,
    currency_id UUID REFERENCES currencies(id) ON DELETE RESTRICT,
    counterparty_account_id UUID,
    settled_document_id UUID,
    created_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    verified_at TIMESTAMPTZ,
    UNIQUE (business_id, provider, authority),
    UNIQUE (business_id, id),
    FOREIGN KEY (business_id, gateway_id) REFERENCES payment_gateways(business_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (business_id, document_id) REFERENCES documents(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, person_id) REFERENCES persons(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, fiscal_year_id) REFERENCES fiscal_years(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, counterparty_account_id) REFERENCES accounts(business_id, id) ON DELETE SET NULL,
    FOREIGN KEY (business_id, settled_document_id) REFERENCES documents(business_id, id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS ix_payment_intents_biz_created ON payment_intents(business_id, created_at DESC);

-- Global non-PII callback routing index used ONLY to resolve business_id + verify token hash
-- before entering a FORCE RLS TenantTx on inbound gateway callbacks/webhooks.
CREATE TABLE IF NOT EXISTS payment_callback_routes (
    provider VARCHAR(32) NOT NULL
        CHECK (provider IN ('zarinpal', 'zibal', 'idpay', 'digipay')),
    authority VARCHAR(191) NOT NULL,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    intent_id UUID NOT NULL,
    callback_token_sha256 CHAR(64) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (provider, authority)
);

-- Enable FORCE RLS on all new tenant-scoped tables.
DO $$
DECLARE
    tbl TEXT;
    new_tenant_tables TEXT[] := ARRAY[
        'tax_rates',
        'payment_gateways',
        'payment_intents'
    ];
BEGIN
    FOREACH tbl IN ARRAY new_tenant_tables LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;
