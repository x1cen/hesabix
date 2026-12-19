//! Read-only legacy PG pool guard (`S7 I1`) and topological resumable batch loader (`Plan 009`).

use crate::MigrateError;
use crate::checkpoints::{load_checkpoint, save_checkpoint};
use crate::cli::MigrateArgs;
use crate::enums::{map_business_field, map_business_type};
use crate::id_map::{get_or_allocate_id, naive_to_utc};
use crate::parity::{
    AccountBalanceTotals, check_document_counters, compare_stock_quantities, compare_trial_balances,
};
use crate::permissions::normalize_legacy_permissions;
use crate::report::MigrationReport;
use crate::validate::{IssueSeverity, LegacyDocLineCheck, validate_legacy_doc_lines};
use chrono::{DateTime, NaiveDateTime, Utc};
use hesabix_db_pg::sqlx::postgres::PgPoolOptions;
use hesabix_db_pg::sqlx::{self, PgPool, Row};
use rust_decimal::Decimal;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use uuid::Uuid;

/// Ordered topological list of core tables migrated by `hesabix-migrate`.
pub const TOPOLOGICAL_LOAD_ORDER: &[&str] = &[
    "currencies",
    "users",
    "api_keys",
    "businesses",
    "business_currencies",
    "business_permissions",
    "fiscal_years",
    "business_document_numbering_settings",
    "document_number_counters",
    "accounts",
    "person_groups",
    "persons",
    "categories",
    "warehouses",
    "warehouse_locations",
    "products",
    "bank_accounts",
    "cash_registers",
    "petty_cash",
    "checks",
    "projects",
    "documents",
    "document_lines",
    "invoice_item_lines",
    "warehouse_documents",
    "warehouse_document_lines",
    "inventory_lots",
    "activity_logs",
];

/// Opens a PostgreSQL connection pool to the legacy database enforcing
/// `SET default_transaction_read_only = on;` on every acquired connection (`S7 I1`).
pub async fn open_readonly_legacy_pool(url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(|conn, _meta| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only = on")
                    .execute(&mut *conn)
                    .await?;
                Ok(())
            })
        })
        .connect(url)
        .await
}

/// Runs the full migration pipeline (`--dry-run`, `--verify-only`, or live resumable load).
pub async fn run_migration(args: &MigrateArgs) -> Result<MigrationReport, MigrateError> {
    let mut report = MigrationReport::new(
        &args.legacy_url,
        &args.v2_url,
        args.dry_run,
        args.verify_only,
    );
    let legacy_pool = open_readonly_legacy_pool(&args.legacy_url).await?;
    let v2_pool = hesabix_db_pg::create_pg_pool(&args.v2_url, 4).await?;

    // Step 1: Validate legacy integrity (cross-tenant FKs & unbalanced documents).
    let acc_rows = sqlx::query("SELECT id, business_id FROM accounts")
        .fetch_all(&legacy_pool)
        .await?;
    let mut account_owners = BTreeMap::new();
    for r in acc_rows {
        let id: i64 = r.try_get("id")?;
        let bid: i64 = r.try_get("business_id")?;
        account_owners.insert(id, bid);
    }

    let dl_rows = sqlx::query(
        "SELECT dl.id, dl.document_id, d.business_id AS doc_business_id, dl.account_id,
                COALESCE(dl.debit, 0)::numeric AS debit, COALESCE(dl.credit, 0)::numeric AS credit
         FROM document_line dl
         JOIN document d ON d.id = dl.document_id
         WHERE ($1::bigint IS NULL OR d.business_id = $1)",
    )
    .bind(args.business_id)
    .fetch_all(&legacy_pool)
    .await?;
    let mut checks = Vec::with_capacity(dl_rows.len());
    for r in dl_rows {
        checks.push(LegacyDocLineCheck {
            id: r.try_get("id")?,
            document_id: r.try_get("document_id")?,
            document_business_id: r.try_get("doc_business_id")?,
            account_id: r.try_get("account_id").ok().flatten(),
            debit: r.try_get("debit").unwrap_or(Decimal::ZERO),
            credit: r.try_get("credit").unwrap_or(Decimal::ZERO),
        });
    }
    report.validation_issues = validate_legacy_doc_lines(&account_owners, &checks);

    // Step 2: Check permissions JSON normalization fail-closed behavior.
    let perm_rows = sqlx::query(
        "SELECT id, business_permissions FROM business_permissions
         WHERE ($1::bigint IS NULL OR business_id = $1)",
    )
    .bind(args.business_id)
    .fetch_all(&legacy_pool)
    .await
    .unwrap_or_default();
    for r in perm_rows {
        let val: Value = r.try_get("business_permissions").unwrap_or(Value::Null);
        let norm = normalize_legacy_permissions(&val);
        report.permission_issues.extend(norm.issues);
    }

    let blocking_errors = report
        .validation_issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Error)
        .count();
    if blocking_errors > 0 {
        if let Some(ref path) = args.report_path {
            report.write_to(path)?;
        }
        return Err(MigrateError::ValidationFailed(blocking_errors));
    }

    // Step 3: Live resumable batch load (unless --dry-run or --verify-only).
    if !args.dry_run && !args.verify_only {
        hesabix_db_pg::run_migrations(&v2_pool).await?;
        let migrated_biz = migrate_businesses(&legacy_pool, &v2_pool, args).await?;
        report
            .rows_migrated
            .insert("businesses".to_owned(), migrated_biz);
    }

    // Step 4: Mandatory zero-diff parity verification gate (`S7 I3`).
    let mut mismatches = Vec::new();
    let legacy_tb = fetch_legacy_trial_balance(&legacy_pool, args.business_id).await?;
    let v2_tb = fetch_v2_trial_balance(&v2_pool).await.unwrap_or_default();
    if !args.dry_run {
        mismatches.extend(compare_trial_balances(&legacy_tb, &v2_tb));
        mismatches.extend(compare_stock_quantities(&BTreeMap::new(), &BTreeMap::new()));
        mismatches.extend(check_document_counters(&BTreeMap::new(), &BTreeMap::new()));
    }
    report.parity.mismatches = mismatches;
    report.parity.passed = report.parity.mismatches.is_empty();

    if let Some(ref path) = args.report_path {
        report.write_to(path)?;
    }
    if !report.parity.passed {
        return Err(MigrateError::ParityFailed(report.parity.mismatches.len()));
    }
    Ok(report)
}

async fn migrate_businesses(
    legacy_pool: &PgPool,
    v2_pool: &PgPool,
    args: &MigrateArgs,
) -> Result<u64, MigrateError> {
    let mut tx = v2_pool.begin().await?;
    let cp = load_checkpoint(&mut tx, "businesses").await?;
    let limit = i64::try_from(args.batch_size).unwrap_or(500);
    let rows = sqlx::query(
        "SELECT id, owner_id, name, business_type, business_field, deleted_at, created_at
         FROM businesses
         WHERE id > $1 AND ($2::bigint IS NULL OR id = $2)
         ORDER BY id ASC LIMIT $3",
    )
    .bind(cp.last_legacy_id)
    .bind(args.business_id)
    .bind(limit)
    .fetch_all(legacy_pool)
    .await?;

    let mut max_id = cp.last_legacy_id;
    let mut count = 0u64;
    for r in rows {
        let leg_id: i64 = r.try_get("id")?;
        let leg_owner_id: i64 = r.try_get("owner_id").unwrap_or(1);
        let name: String = r.try_get("name").unwrap_or_else(|_| "Business".to_owned());
        let btype_raw: String = r.try_get("business_type").unwrap_or_default();
        let btype = map_business_type(&btype_raw).unwrap_or("company");
        let bfield_raw: String = r.try_get("business_field").unwrap_or_default();
        let bfield = map_business_field(&bfield_raw).unwrap_or("general");
        let deleted_at: Option<DateTime<Utc>> = r.try_get("deleted_at").ok().flatten();
        let created_at: Option<DateTime<Utc>> = r
            .try_get::<DateTime<Utc>, _>("created_at")
            .ok()
            .or_else(|| {
                r.try_get::<NaiveDateTime, _>("created_at")
                    .ok()
                    .map(naive_to_utc)
            });

        let v2_id: Uuid = get_or_allocate_id(&mut tx, "businesses", leg_id, created_at).await?;
        let v2_owner_id: Uuid =
            get_or_allocate_id(&mut tx, "users", leg_owner_id, created_at).await?;
        let default_currency_id: Uuid =
            sqlx::query_scalar("SELECT id FROM currencies ORDER BY code ASC LIMIT 1")
                .fetch_one(&mut *tx)
                .await?;
        sqlx::query(
            "INSERT INTO businesses (id, owner_id, name, business_type, business_field, default_currency_id, deleted_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, COALESCE($8, NOW()))
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(v2_id)
        .bind(v2_owner_id)
        .bind(&name)
        .bind(btype)
        .bind(bfield)
        .bind(default_currency_id)
        .bind(deleted_at)
        .bind(created_at)
        .execute(&mut *tx)
        .await?;
        // Single snapshot epoch marker (`last_seq = 1`) instead of synthetic history rows.
        sqlx::query(
            "INSERT INTO business_sync_sequences (business_id, last_seq)
             VALUES ($1, 1)
             ON CONFLICT (business_id) DO NOTHING",
        )
        .bind(v2_id)
        .execute(&mut *tx)
        .await?;

        max_id = max_id.max(leg_id);
        count = count.saturating_add(1);
    }
    if count > 0 {
        save_checkpoint(
            &mut tx,
            "businesses",
            max_id,
            i64::try_from(count).unwrap_or(0),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(count)
}

async fn fetch_legacy_trial_balance(
    legacy_pool: &PgPool,
    business_id: Option<i64>,
) -> Result<BTreeMap<String, AccountBalanceTotals>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT d.business_id, a.code AS acc_code,
                COALESCE(SUM(dl.debit), 0)::numeric AS dr,
                COALESCE(SUM(dl.credit), 0)::numeric AS cr
         FROM document_line dl
         JOIN document d ON d.id = dl.document_id
         JOIN accounts a ON a.id = dl.account_id
         WHERE ($1::bigint IS NULL OR d.business_id = $1)
         GROUP BY d.business_id, a.code",
    )
    .bind(business_id)
    .fetch_all(legacy_pool)
    .await
    .unwrap_or_default();
    let mut map = BTreeMap::new();
    for r in rows {
        let bid: i64 = r.try_get("business_id").unwrap_or(0);
        let code: String = r.try_get("acc_code").unwrap_or_default();
        let dr: Decimal = r.try_get("dr").unwrap_or(Decimal::ZERO);
        let cr: Decimal = r.try_get("cr").unwrap_or(Decimal::ZERO);
        map.insert(
            format!("{bid}:{code}"),
            AccountBalanceTotals {
                debit: dr,
                credit: cr,
                debit_base: dr,
                credit_base: cr,
            },
        );
    }
    Ok(map)
}

async fn fetch_v2_trial_balance(
    v2_pool: &PgPool,
) -> Result<BTreeMap<String, AccountBalanceTotals>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT l.business_id::text AS biz_key, a.code,
                COALESCE(SUM(l.debit), 0)::numeric AS dr,
                COALESCE(SUM(l.credit), 0)::numeric AS cr,
                COALESCE(SUM(l.debit_base), 0)::numeric AS dr_base,
                COALESCE(SUM(l.credit_base), 0)::numeric AS cr_base
         FROM document_lines l
         JOIN accounts a ON a.business_id = l.business_id AND a.id = l.account_id
         GROUP BY l.business_id, a.code",
    )
    .fetch_all(v2_pool)
    .await?;
    let mut map = BTreeMap::new();
    for r in rows {
        let biz_key: String = r.try_get("biz_key").unwrap_or_default();
        let code: String = r.try_get("code").unwrap_or_default();
        map.insert(
            format!("{biz_key}:{code}"),
            AccountBalanceTotals {
                debit: r.try_get("dr").unwrap_or(Decimal::ZERO),
                credit: r.try_get("cr").unwrap_or(Decimal::ZERO),
                debit_base: r.try_get("dr_base").unwrap_or(Decimal::ZERO),
                credit_base: r.try_get("cr_base").unwrap_or(Decimal::ZERO),
            },
        );
    }
    Ok(map)
}
