//! Real PostgreSQL 16 RLS isolation, concurrency numbering, balance trigger, and idempotency tests.

use chrono::NaiveDate;
use hesabix_core::entities::{
    AccountType, BusinessField, BusinessType, InventoryNegativePolicy, InventoryValuationMethod,
    PersonType,
};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{
    AccountId, CurrencyId, DocumentId, DocumentLineId, FiscalYearId, IdempotencyKey, OpId,
    PersonId, UserId,
};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money};
use hesabix_db_pg::idempotency;
use hesabix_db_pg::numbering::allocate_next_code;
use hesabix_db_pg::pool::{create_pg_pool, run_migrations};
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx;
use hesabix_db_pg::sqlx::Row;
use hesabix_db_pg::tenant_tx::TenantTx;
use hesabix_proto::accounting::PersonDto;

async fn setup_app_pool() -> Result<Option<(sqlx::PgPool, sqlx::PgPool)>, Box<dyn std::error::Error>>
{
    let owner_url = match std::env::var("TEST_OWNER_DATABASE_URL") {
        Ok(u) => u,
        Err(_) => return Ok(None),
    };
    let owner_pool = create_pg_pool(&owner_url, 5).await?;
    run_migrations(&owner_pool).await?;

    // Ensure NOBYPASSRLS runtime role exists for authentic RLS testing.
    sqlx::query(
        "DO $$
         BEGIN
             IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'hesabix_app') THEN
                 CREATE ROLE hesabix_app LOGIN PASSWORD 'dev_app_pw' NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE;
             END IF;
         END $$;",
    )
    .execute(&owner_pool)
    .await?;
    sqlx::query("GRANT USAGE ON SCHEMA public TO hesabix_app")
        .execute(&owner_pool)
        .await?;
    sqlx::query(
        "GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO hesabix_app",
    )
    .execute(&owner_pool)
    .await?;
    sqlx::query("GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO hesabix_app")
        .execute(&owner_pool)
        .await?;

    let app_url = owner_url.replace("hesabix_owner:dev_owner_pw", "hesabix_app:dev_app_pw");
    let app_pool = create_pg_pool(&app_url, 10).await?;
    Ok(Some((owner_pool, app_pool)))
}

#[tokio::test]
async fn rls_isolates_tenants_and_enforces_balance_trigger()
-> Result<(), Box<dyn std::error::Error>> {
    let Some((owner_pool, app_pool)) = setup_app_pool().await? else {
        return Ok(());
    };
    repos::seed_default_currencies(&owner_pool).await?;
    let currencies = repos::list_currencies(&owner_pool).await?;
    let irr_id: CurrencyId = currencies[0].id;

    let user = repos::create_user(
        &app_pool,
        UserId::new_v7(),
        Some(&format!("u-{}@example.com", UserId::new_v7())),
        None,
        Some("Ali"),
        Some("Test"),
        "$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy",
    )
    .await?;

    let biz_a = repos::create_business(
        &app_pool,
        repos::NewBusiness {
            owner_id: user.id,
            name: "Biz A",
            business_type: BusinessType::Company,
            business_field: BusinessField::Trading,
            default_currency_id: irr_id,
            national_id: None,
            economic_id: None,
            negative_policy: InventoryNegativePolicy::Block,
        },
    )
    .await?;
    let biz_b = repos::create_business(
        &app_pool,
        repos::NewBusiness {
            owner_id: user.id,
            name: "Biz B",
            business_type: BusinessType::Shop,
            business_field: BusinessField::Service,
            default_currency_id: irr_id,
            national_id: None,
            economic_id: None,
            negative_policy: InventoryNegativePolicy::Block,
        },
    )
    .await?;

    let hlc = Hlc::new(1_700_000_000_000, 0, 1);
    let person_a = PersonDto {
        id: PersonId::new_v7(),
        person_group_id: None,
        code: "P-001".to_owned(),
        alias_name: "Secret Customer A".to_owned(),
        person_types: vec![PersonType::Customer],
        phone: None,
        email: None,
        address: None,
        national_id: None,
        version: 1,
    };

    let mut tx_a = TenantTx::begin(&app_pool, biz_a.id).await?;
    repos::create_person(&mut tx_a, &person_a, hlc).await?;
    let fy_a = repos::create_fiscal_year(
        &mut tx_a,
        FiscalYearId::new_v7(),
        "1405",
        NaiveDate::from_ymd_opt(2026, 3, 21).ok_or("bad date")?,
        NaiveDate::from_ymd_opt(2027, 3, 20).ok_or("bad date")?,
        InventoryValuationMethod::Fifo,
    )
    .await?;
    let acc1 = repos::create_account(
        &mut tx_a,
        AccountId::new_v7(),
        None,
        "101",
        "Cash",
        AccountType::Asset,
        hlc,
    )
    .await?;
    let acc2 = repos::create_account(
        &mut tx_a,
        AccountId::new_v7(),
        None,
        "401",
        "Revenue",
        AccountType::Revenue,
        hlc,
    )
    .await?;
    tx_a.commit().await?;

    // Business B CANNOT read Business A's person even when querying by exact UUID!
    let mut tx_b = TenantTx::begin(&app_pool, biz_b.id).await?;
    let leaked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM persons WHERE id = $1")
        .bind(person_a.id.as_uuid())
        .fetch_one(tx_b.conn())
        .await?;
    assert_eq!(leaked, 0, "RLS failed: Business B saw Business A person!");

    // Business B CANNOT INSERT a row pretending to belong to Business A!
    let spoof = sqlx::query(
        "INSERT INTO persons (id, business_id, code, alias_name) VALUES ($1, $2, 'SPOOF', 'Bad')",
    )
    .bind(PersonId::new_v7().as_uuid())
    .bind(biz_a.id.as_uuid())
    .execute(tx_b.conn())
    .await;
    assert!(
        spoof.is_err(),
        "RLS WITH CHECK failed to block cross-tenant insert!"
    );
    tx_b.rollback().await?;

    // Verify deferred COMMIT trigger rejects an unbalanced posted document!
    let mut tx_unbal = TenantTx::begin(&app_pool, biz_a.id).await?;
    let bad_doc = JournalDocument {
        id: DocumentId::new_v7(),
        business_id: biz_a.id,
        fiscal_year_id: fy_a.id,
        currency_id: irr_id,
        created_by_user_id: user.id,
        code: Some("BAD-001".to_owned()),
        provisional_code: None,
        document_date: fy_a.start_date,
        registered_at: chrono::Utc::now(),
        document_type: DocumentType::Journal,
        status: DocumentStatus::Posted,
        is_proforma: false,
        project_id: None,
        description: None,
        lines: vec![
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: acc1.id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::parse_localized("100")?,
                credit: Money::ZERO,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::parse_localized("100")?,
                credit_base: BaseMoney::ZERO,
                description: None,
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: acc2.id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::ZERO,
                credit: Money::parse_localized("99")?,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::parse_localized("99")?,
                description: None,
            },
        ],
    };
    repos::insert_posted_document(&mut tx_unbal, &bad_doc, hlc).await?;
    assert!(
        tx_unbal.commit().await.is_err(),
        "PostgreSQL trigger failed to reject unbalanced doc!"
    );

    // Concurrent gap-free document numbering under row lock.
    let mut handles = Vec::new();
    let doc_date = fy_a.start_date;
    for _ in 0..10 {
        let p = app_pool.clone();
        let bid = biz_a.id;
        handles.push(tokio::spawn(async move {
            let mut tx = TenantTx::begin(&p, bid).await?;
            let code = allocate_next_code(&mut tx, "invoice_sales", doc_date).await?;
            tx.commit().await?;
            Ok::<String, hesabix_db_pg::DbError>(code)
        }));
    }
    let mut codes = std::collections::BTreeSet::new();
    for h in handles {
        let c = h.await??;
        assert!(codes.insert(c), "duplicate document number allocated!");
    }
    assert_eq!(codes.len(), 10);

    // Idempotency store & lookup.
    let mut tx_idem = TenantTx::begin(&app_pool, biz_a.id).await?;
    let key = IdempotencyKey::new_v7();
    assert!(idempotency::lookup(&mut tx_idem, key).await?.is_none());
    let val = serde_json::json!({"status": "acked"});
    idempotency::store(&mut tx_idem, key, OpId::new_v7(), &val).await?;
    assert_eq!(idempotency::lookup(&mut tx_idem, key).await?, Some(val));
    tx_idem.commit().await?;

    // Verify all tenant tables have relforcerowsecurity = true.
    let forced_off = sqlx::query(
        "SELECT c.relname FROM pg_class c
         JOIN pg_namespace n ON n.oid = c.relnamespace
         JOIN pg_attribute a ON a.attrelid = c.oid
         WHERE n.nspname = 'public' AND c.relkind = 'r' AND a.attname = 'business_id'
           AND c.relname NOT IN ('api_keys', 'audit_logs', 'payment_callback_routes', 'public_token_routes')
           AND (NOT c.relrowsecurity OR NOT c.relforcerowsecurity)",
    )
    .fetch_all(&owner_pool)
    .await?;
    let names: Vec<String> = forced_off
        .into_iter()
        .filter_map(|r| r.try_get("relname").ok())
        .collect();
    assert!(names.is_empty(), "tables missing FORCE RLS: {names:?}");

    Ok(())
}
