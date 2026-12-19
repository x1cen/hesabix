-- Hesabix v2 — 0008: Server-Side Per-Client Sync Status & Last-Sync Timestamp Tracking
-- Tracks authoritative server UTC last_sync_at, last_push_at, last_pull_at, and synced cursor
-- per (business_id, device_id), strictly isolated by FORCE ROW LEVEL SECURITY.

CREATE TABLE IF NOT EXISTS sync_clients (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    device_id UUID NOT NULL,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    client_name VARCHAR(120),
    platform VARCHAR(32),
    last_sync_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_push_at TIMESTAMPTZ,
    last_pull_at TIMESTAMPTZ,
    last_server_seq BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, device_id)
);

CREATE INDEX IF NOT EXISTS ix_sync_clients_biz_last_sync
    ON sync_clients(business_id, last_sync_at DESC);

ALTER TABLE sync_clients ENABLE ROW LEVEL SECURITY;
ALTER TABLE sync_clients FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS tenant_isolation ON sync_clients;
CREATE POLICY tenant_isolation ON sync_clients
    USING (business_id = NULLIF(current_setting('app.current_business_id', true), '')::uuid)
    WITH CHECK (business_id = NULLIF(current_setting('app.current_business_id', true), '')::uuid);
