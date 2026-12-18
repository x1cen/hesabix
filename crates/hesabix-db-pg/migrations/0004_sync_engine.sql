-- Hesabix v2 — 0004: Offline Sync Engine Changelog, Idempotency & Conflict Review Queue

CREATE TABLE IF NOT EXISTS business_sync_sequences (
    business_id UUID PRIMARY KEY REFERENCES businesses(id) ON DELETE CASCADE,
    last_seq BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sync_changelog (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    server_seq BIGINT NOT NULL,
    entity_type VARCHAR(64) NOT NULL,
    entity_id UUID NOT NULL,
    op_kind VARCHAR(32) NOT NULL,
    entity_version BIGINT NOT NULL,
    hlc_ms BIGINT NOT NULL,
    hlc_logical INT NOT NULL,
    hlc_node BIGINT NOT NULL,
    payload_json JSONB NOT NULL,
    committed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, server_seq)
);

CREATE TABLE IF NOT EXISTS sync_idempotency (
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    idempotency_key UUID NOT NULL,
    op_id UUID NOT NULL,
    outcome_json JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (business_id, idempotency_key)
);

CREATE TABLE IF NOT EXISTS sync_conflicts (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    op_id UUID NOT NULL,
    entity_type VARCHAR(64) NOT NULL,
    entity_id UUID NOT NULL,
    reason VARCHAR(64) NOT NULL,
    message TEXT NOT NULL,
    local_payload_json JSONB NOT NULL,
    server_snapshot_json JSONB,
    resolution VARCHAR(32),
    resolution_note TEXT,
    resolved_by_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    resolved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS ix_sync_conflicts_open ON sync_conflicts(business_id) WHERE resolved_at IS NULL;
