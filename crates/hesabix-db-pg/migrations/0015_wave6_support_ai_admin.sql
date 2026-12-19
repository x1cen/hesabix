-- Hesabix v2 — 0015: Wave 6 (Support, AI/MCP/Voice, Admin Console, Superadmin & Legacy Migration Tables)

ALTER TABLE users ADD COLUMN IF NOT EXISTS is_superadmin BOOLEAN NOT NULL DEFAULT FALSE;

-- Global migration tracking tables used by `hesabix-migrate` (Plan 009)
CREATE TABLE IF NOT EXISTS legacy_id_map (
    entity_table VARCHAR(64) NOT NULL,
    legacy_id BIGINT NOT NULL,
    v2_uuid UUID NOT NULL,
    migrated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (entity_table, legacy_id)
);

CREATE TABLE IF NOT EXISTS migration_checkpoints (
    table_name VARCHAR(64) PRIMARY KEY,
    last_legacy_id BIGINT NOT NULL DEFAULT 0,
    rows_migrated BIGINT NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Support Ticketing
CREATE TABLE IF NOT EXISTS support_tickets (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    created_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    category VARCHAR(64) NOT NULL DEFAULT 'general',
    priority VARCHAR(24) NOT NULL DEFAULT 'normal',
    status VARCHAR(24) NOT NULL DEFAULT 'open'
        CHECK (status IN ('open', 'in_progress', 'waiting_user', 'resolved', 'closed')),
    subject VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (business_id, id)
);

CREATE TABLE IF NOT EXISTS support_messages (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    ticket_id UUID NOT NULL,
    author_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    is_operator BOOLEAN NOT NULL DEFAULT FALSE,
    body TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    FOREIGN KEY (business_id, ticket_id) REFERENCES support_tickets(business_id, id) ON DELETE CASCADE
);

-- AI / MCP / Voice
CREATE TABLE IF NOT EXISTS ai_conversations (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    model_id VARCHAR(128) NOT NULL DEFAULT 'hesabix-local-v1',
    title VARCHAR(255) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ai_usage_logs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    model_id VARCHAR(128) NOT NULL,
    tokens_in INT NOT NULL DEFAULT 0,
    tokens_out INT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ai_provider_configs (
    business_id UUID PRIMARY KEY REFERENCES businesses(id) ON DELETE CASCADE,
    provider VARCHAR(64) NOT NULL DEFAULT 'local',
    endpoint_url TEXT,
    model_id VARCHAR(128) NOT NULL DEFAULT 'hesabix-local-v1',
    secret_ref TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ai_voice_logs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    transcript TEXT NOT NULL,
    rating SMALLINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Global Admin Settings & Governance
CREATE TABLE IF NOT EXISTS system_settings (
    setting_key VARCHAR(128) PRIMARY KEY,
    value_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS admin_notification_templates (
    id UUID PRIMARY KEY,
    event_type VARCHAR(64) NOT NULL UNIQUE,
    channel VARCHAR(24) NOT NULL DEFAULT 'email',
    subject VARCHAR(255) NOT NULL,
    body TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS admin_storage_plans (
    id UUID PRIMARY KEY,
    code VARCHAR(64) NOT NULL UNIQUE,
    title VARCHAR(128) NOT NULL,
    quota_mb INT NOT NULL CHECK (quota_mb > 0),
    price_rial NUMERIC(24, 2) NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS admin_scripts (
    id UUID PRIMARY KEY,
    name VARCHAR(128) NOT NULL UNIQUE,
    script_type VARCHAR(32) NOT NULL DEFAULT 'hscript_json',
    body_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    is_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS admin_pay_page_abuse_reports (
    id UUID PRIMARY KEY,
    slug VARCHAR(128) NOT NULL,
    reason TEXT NOT NULL,
    status VARCHAR(24) NOT NULL DEFAULT 'open',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

DO $$
DECLARE
    tbl TEXT;
    wave6_tables TEXT[] := ARRAY[
        'support_tickets', 'support_messages',
        'ai_conversations', 'ai_usage_logs', 'ai_provider_configs', 'ai_voice_logs'
    ];
BEGIN
    FOREACH tbl IN ARRAY wave6_tables LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;
