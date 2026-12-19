-- Hesabix v2 — 0009: Add IranDargah IPG v2 to payment provider CHECK constraints

DO $$
DECLARE
    tbl TEXT;
    con_name TEXT;
    target_tables TEXT[] := ARRAY[
        'payment_gateways',
        'payment_intents',
        'payment_callback_routes'
    ];
BEGIN
    FOREACH tbl IN ARRAY target_tables LOOP
        FOR con_name IN
            SELECT c.conname
            FROM pg_constraint c
            JOIN pg_class t ON t.oid = c.conrelid
            JOIN pg_namespace n ON n.oid = t.relnamespace
            WHERE n.nspname = current_schema()
              AND t.relname = tbl
              AND c.contype = 'c'
              AND pg_get_constraintdef(c.oid) ILIKE '%provider%'
        LOOP
            EXECUTE format('ALTER TABLE %I DROP CONSTRAINT %I', tbl, con_name);
        END LOOP;

        EXECUTE format(
            'ALTER TABLE %I ADD CONSTRAINT %I CHECK (provider IN (''zarinpal'', ''zibal'', ''idpay'', ''digipay'', ''irandargah''))',
            tbl,
            tbl || '_provider_check'
        );
    END LOOP;
END $$;
