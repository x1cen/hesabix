//! Unit tests for Persian enum mapping, deterministic UUIDv7 idempotency,
//! cross-tenant FK corruption detection, and exact zero-diff parity gates.

use chrono::{TimeZone, Utc};
use hesabix_migrate::cli::MigrateArgs;
use hesabix_migrate::enums::{
    map_business_field, map_business_type, map_document_type, map_person_type,
    map_product_item_type,
};
use hesabix_migrate::id_map::deterministic_uuid_v7;
use hesabix_migrate::loader::run_migration;
use hesabix_migrate::parity::{
    AccountBalanceTotals, check_document_counters, compare_stock_quantities, compare_trial_balances,
};
use hesabix_migrate::validate::{LegacyDocLineCheck, validate_legacy_doc_lines};
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use std::str::FromStr;

#[test]
fn persian_enums_and_deterministic_uuid_v7() {
    assert_eq!(map_business_type("حقوقی"), Some("company"));
    assert_eq!(map_business_type("فروشگاهی"), Some("retail"));
    assert_eq!(map_business_field("بازرگانی"), Some("trading"));
    assert_eq!(map_person_type("حقیقی"), Some("individual"));
    assert_eq!(map_product_item_type("کالا"), Some("goods"));
    assert_eq!(map_product_item_type("خدمات"), Some("service"));
    assert_eq!(
        map_document_type("برگشت از فروش"),
        Some("invoice_sales_return")
    );
    assert_eq!(map_business_type("unknown-label"), None);

    let dt = Utc.with_ymd_and_hms(2025, 6, 15, 12, 0, 0).single();
    let u1 = deterministic_uuid_v7(dt, "documents", 1001);
    let u2 = deterministic_uuid_v7(dt, "documents", 1001);
    let u3 = deterministic_uuid_v7(dt, "documents", 1002);
    assert_eq!(u1, u2);
    assert_ne!(u1, u3);
    assert_eq!(u1.get_version_num(), 7);
}

#[test]
fn detects_cross_tenant_fk_corruption_and_unbalanced_docs() {
    let mut owners = BTreeMap::new();
    owners.insert(10, 1); // business 1
    owners.insert(20, 2); // business 2

    let lines = vec![
        LegacyDocLineCheck {
            id: 1,
            document_id: 100,
            document_business_id: 1,
            account_id: Some(10),
            debit: Decimal::from(500),
            credit: Decimal::ZERO,
        },
        LegacyDocLineCheck {
            id: 2,
            document_id: 100,
            document_business_id: 1,
            account_id: Some(20), // Cross-tenant link to business 2!
            debit: Decimal::ZERO,
            credit: Decimal::from(499), // Also unbalanced by 1!
        },
    ];
    let issues = validate_legacy_doc_lines(&owners, &lines);
    assert!(
        issues
            .iter()
            .any(|i| i.code == "CROSS_TENANT_FK_CORRUPTION")
    );
    assert!(
        issues
            .iter()
            .any(|i| i.code == "UNBALANCED_LEGACY_DOCUMENT")
    );
}

#[test]
fn parity_gate_rejects_even_one_cent_diff() -> Result<(), Box<dyn std::error::Error>> {
    let mut legacy = BTreeMap::new();
    let mut v2 = BTreeMap::new();
    legacy.insert(
        "biz1:1101".to_owned(),
        AccountBalanceTotals {
            debit: Decimal::from_str("1000.00")?,
            credit: Decimal::ZERO,
            debit_base: Decimal::from_str("1000.00")?,
            credit_base: Decimal::ZERO,
        },
    );
    v2.insert(
        "biz1:1101".to_owned(),
        AccountBalanceTotals {
            debit: Decimal::from_str("999.99")?,
            credit: Decimal::ZERO,
            debit_base: Decimal::from_str("999.99")?,
            credit_base: Decimal::ZERO,
        },
    );
    let diffs = compare_trial_balances(&legacy, &v2);
    assert_eq!(diffs.len(), 1);
    assert_eq!(diffs[0].kind, "trial_balance");

    let mut l_stock = BTreeMap::new();
    let mut v_stock = BTreeMap::new();
    l_stock.insert("w1:p1".to_owned(), Decimal::from(10));
    v_stock.insert("w1:p1".to_owned(), Decimal::from(10));
    assert!(compare_stock_quantities(&l_stock, &v_stock).is_empty());

    let mut l_cnt = BTreeMap::new();
    let mut v_cnt = BTreeMap::new();
    l_cnt.insert("biz1:invoice".to_owned(), 42);
    v_cnt.insert("biz1:invoice".to_owned(), 42); // must be strictly > 42
    assert_eq!(check_document_counters(&l_cnt, &v_cnt).len(), 1);
    Ok(())
}

#[tokio::test]
async fn dual_pg_live_migration_e2e_when_env_configured() -> Result<(), Box<dyn std::error::Error>>
{
    let (Ok(legacy_url), Ok(v2_url)) = (
        std::env::var("TEST_LEGACY_DB_URL"),
        std::env::var("TEST_V2_DB_URL"),
    ) else {
        // Skips cleanly when dual PostgreSQL 16 test databases are not provisioned.
        return Ok(());
    };
    let args = MigrateArgs {
        legacy_url,
        v2_url,
        dry_run: true,
        verify_only: false,
        business_id: None,
        batch_size: 100,
        report_path: None,
    };
    let report = run_migration(&args).await?;
    assert!(report.parity.passed);
    Ok(())
}
