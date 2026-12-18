-- Hesabix v2 — 0005: Force Row-Level Security (RLS) & Deferred Double-Entry Trigger

DO $$
DECLARE
    tbl TEXT;
    tenant_tables TEXT[] := ARRAY[
        'business_currencies',
        'business_permissions',
        'fiscal_years',
        'business_document_numbering_settings',
        'document_number_counters',
        'audit_logs',
        'accounts',
        'projects',
        'documents',
        'document_code_mappings',
        'person_groups',
        'persons',
        'categories',
        'products',
        'warehouses',
        'warehouse_documents',
        'warehouse_document_lines',
        'inventory_lots',
        'bank_accounts',
        'cash_registers',
        'petty_cash',
        'checks',
        'document_lines',
        'invoice_item_lines',
        'business_sync_sequences',
        'sync_changelog',
        'sync_idempotency',
        'sync_conflicts'
    ];
BEGIN
    FOREACH tbl IN ARRAY tenant_tables LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY;', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I;', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid) WITH CHECK (business_id = NULLIF(current_setting(''app.current_business_id'', true), '''')::uuid);',
            tbl
        );
    END LOOP;
END $$;

-- Deferred double-entry zero-sum invariant enforced at COMMIT inside PostgreSQL (G4).
CREATE OR REPLACE FUNCTION check_document_balanced() RETURNS TRIGGER AS $$
DECLARE
    v_doc_id UUID;
    v_status VARCHAR(16);
    v_sum_dr NUMERIC(24, 2);
    v_sum_cr NUMERIC(24, 2);
    v_sum_dr_base NUMERIC(30, 6);
    v_sum_cr_base NUMERIC(30, 6);
    v_count INT;
BEGIN
    IF TG_TABLE_NAME = 'documents' THEN
        v_doc_id := NEW.id;
    ELSE
        v_doc_id := COALESCE(NEW.document_id, OLD.document_id);
    END IF;

    SELECT status INTO v_status FROM documents WHERE id = v_doc_id;
    IF v_status IS DISTINCT FROM 'posted' THEN
        RETURN NULL;
    END IF;

    SELECT
        COUNT(*),
        COALESCE(SUM(debit), 0),
        COALESCE(SUM(credit), 0),
        COALESCE(SUM(debit_base), 0),
        COALESCE(SUM(credit_base), 0)
    INTO v_count, v_sum_dr, v_sum_cr, v_sum_dr_base, v_sum_cr_base
    FROM document_lines
    WHERE document_id = v_doc_id;

    IF v_count = 0 THEN
        RAISE EXCEPTION 'posted document % must have at least one line', v_doc_id;
    END IF;
    IF v_sum_dr <> v_sum_cr THEN
        RAISE EXCEPTION 'posted document % unbalanced: debit=% credit=%', v_doc_id, v_sum_dr, v_sum_cr;
    END IF;
    IF v_sum_dr_base <> v_sum_cr_base THEN
        RAISE EXCEPTION 'posted document % base currency unbalanced: debit_base=% credit_base=%', v_doc_id, v_sum_dr_base, v_sum_cr_base;
    END IF;

    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS trg_documents_check_balanced ON documents;
CREATE CONSTRAINT TRIGGER trg_documents_check_balanced
    AFTER INSERT OR UPDATE OF status ON documents
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION check_document_balanced();

DROP TRIGGER IF EXISTS trg_document_lines_check_balanced ON document_lines;
CREATE CONSTRAINT TRIGGER trg_document_lines_check_balanced
    AFTER INSERT OR UPDATE OR DELETE ON document_lines
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION check_document_balanced();
