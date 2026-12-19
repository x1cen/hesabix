-- Hesabix v2 — 0007: Instance & Per-Business White-Label Branding (Name + Raster Logo)
-- Only validated PNG/JPEG/WebP raster bytes (<= 256 KiB) are stored; SVG is rejected at API layer.

CREATE TABLE IF NOT EXISTS instance_branding (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    brand_name VARCHAR(80) NOT NULL DEFAULT 'Hesabix',
    logo_mime VARCHAR(32),
    logo_bytes BYTEA,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS business_branding (
    business_id UUID PRIMARY KEY REFERENCES businesses(id) ON DELETE CASCADE,
    brand_name VARCHAR(80) NOT NULL,
    logo_mime VARCHAR(32),
    logo_bytes BYTEA,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

ALTER TABLE business_branding ENABLE ROW LEVEL SECURITY;
ALTER TABLE business_branding FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS tenant_isolation ON business_branding;
CREATE POLICY tenant_isolation ON business_branding
    USING (business_id = NULLIF(current_setting('app.current_business_id', true), '')::uuid)
    WITH CHECK (business_id = NULLIF(current_setting('app.current_business_id', true), '')::uuid);
