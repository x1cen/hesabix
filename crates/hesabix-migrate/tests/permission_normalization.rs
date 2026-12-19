//! Tests for fail-closed polymorphic legacy JSON permission normalization & URL redaction.

use hesabix_core::rbac::PermissionFlag;
use hesabix_migrate::cli::{MigrateArgs, redact_database_url};
use hesabix_migrate::permissions::{
    normalize_legacy_permissions, normalize_legacy_permissions_str,
};
use serde_json::json;

#[test]
fn parses_all_three_legacy_shapes_and_fails_closed_on_malformed() {
    // 1. Object dict
    let dict = normalize_legacy_permissions(&json!({
        "join": true,
        "sell": true,
        "accounting": true
    }));
    assert!(!dict.failed_closed);
    assert!(dict.set.can_join());
    assert!(dict.set.has(PermissionFlag::WriteInvoices));
    assert!(dict.set.has(PermissionFlag::ReadAccounting));

    // 2. Array of 2-element pairs
    let pairs = normalize_legacy_permissions(&json!([
        ["join", true],
        ["warehouse", true],
        ["reports", false]
    ]));
    assert!(!pairs.failed_closed);
    assert!(pairs.set.can_join());
    assert!(pairs.set.has(PermissionFlag::ReadInventory));
    assert!(!pairs.set.has(PermissionFlag::ReadReports));

    // 3. Array of single-key dicts
    let objs = normalize_legacy_permissions(&json!([
        {"join": true},
        {"bank": true}
    ]));
    assert!(!objs.failed_closed);
    assert!(objs.set.can_join());
    assert!(objs.set.has(PermissionFlag::WriteTreasury));

    // 4. Malformed shapes MUST fail closed (join == false!)
    for bad in [
        json!("join:true"),
        json!(42),
        json!([["join", "yes"]]),
        json!([{"join": true}, "corrupt"]),
        json!({"join": 1}),
    ] {
        let res = normalize_legacy_permissions(&bad);
        assert!(res.failed_closed, "expected fail-closed for {bad}");
        assert!(!res.set.can_join(), "join must never be granted for {bad}");
        assert!(!res.issues.is_empty());
    }

    let corrupt_json = normalize_legacy_permissions_str("{not valid json");
    assert!(corrupt_json.failed_closed);
    assert!(!corrupt_json.set.can_join());
}

#[test]
fn cli_parser_and_password_redaction() -> Result<(), Box<dyn std::error::Error>> {
    let args = MigrateArgs::parse_from([
        "--legacy-url",
        "postgres://legacy_ro:supersecret@db.internal:5432/arc",
        "--v2-url",
        "postgres://hesabix_owner:v2pass@localhost:5432/hesabix_v2",
        "--dry-run",
        "--business-id",
        "42",
        "--batch-size",
        "250",
    ])?;
    assert!(args.dry_run);
    assert_eq!(args.business_id, Some(42));
    assert_eq!(args.batch_size, 250);

    let red = redact_database_url(&args.legacy_url);
    assert!(!red.contains("supersecret"));
    assert!(red.contains("legacy_ro:***@db.internal:5432/arc"));
    Ok(())
}
