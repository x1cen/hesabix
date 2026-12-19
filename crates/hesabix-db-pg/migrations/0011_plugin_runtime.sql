-- Hesabix v2 — 0011: ADR-014 Plugin Runtime Enablement & Execution Logs (FORCE RLS)

CREATE TABLE IF NOT EXISTS tenant_plugins (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    plugin_id VARCHAR(128) NOT NULL,
    is_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    config_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    installed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, plugin_id)
);

CREATE TABLE IF NOT EXISTS plugin_execution_logs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    plugin_id VARCHAR(128) NOT NULL,
    hook_name VARCHAR(64) NOT NULL,
    status VARCHAR(32) NOT NULL,
    duration_ms INT NOT NULL DEFAULT 0,
    details JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_plugin_logs_biz ON plugin_execution_logs(business_id, created_at DESC);

DO $$
DECLARE tbl TEXT;
BEGIN
    FOREACH tbl IN ARRAY ARRAY['tenant_plugins', 'plugin_execution_logs'] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;
