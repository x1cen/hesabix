//! Headless client workflow tests covering offline POS, provisional codes, logout guard,
//! Persian money parsing, Android manifest hardening, and CSV/URL security.

use hesabix_app::lock::{hash_local_pin, verify_local_pin};
use hesabix_app::security::{escape_csv_cell, is_allowed_external_url, sanitize_export_filename};
use hesabix_app::viewmodels::{
    AppViewState, LogoutCheck, action_create_invoice_offline, action_create_person_offline,
    check_voluntary_logout, format_offline_receipt, parse_money_field,
};
use hesabix_core::entities::PersonType;
use hesabix_core::ids::{BusinessId, DeviceId};
use hesabix_local_db::key_store::VaultDek;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use hesabix_proto::i18n::Locale;
use rust_decimal_macros::dec;
use secrecy::SecretString;

#[test]
fn offline_core_flows_pin_and_security_controls() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("hbx-app-test-{}", uuid::Uuid::now_v7()));
    let vault = LocalVault::open(&dir.join("vault.db"), &VaultDek::generate())?;
    repo::init_sync_meta(&vault, BusinessId::new_v7(), DeviceId::new_v7(), "LNX01")?;

    // Voluntary logout safe when queue empty.
    assert_eq!(check_voluntary_logout(&vault)?, LogoutCheck::SafeToWipe);

    // Offline customer + invoice creation with Persian digits.
    let (_pid, _pop) =
        action_create_person_offline(&vault, "C-1", "مشتری نمونه", vec![PersonType::Customer])?;
    let (_did, prov) =
        action_create_invoice_offline(&vault, "fy-1", "irr", "2026-12-18", "۲٬۵۰۰٬۰۰۰", 0)?;
    assert_eq!(prov, "OFF-LNX01-000001");

    // Voluntary logout MUST warn about 2 pending unsynced ops (R-19)!
    assert_eq!(
        check_voluntary_logout(&vault)?,
        LogoutCheck::WarnUnsynced { pending_ops: 2 }
    );

    let total = parse_money_field("۲٬۵۰۰٬۰۰۰", 0)?;
    assert_eq!(total.value(), dec!(2500000));
    let receipt = format_offline_receipt(Locale::Fa, &prov, false, total);
    assert!(receipt.contains("<bdi dir=\"ltr\">OFF-LNX01-000001</bdi>"));
    assert!(receipt.contains("موقت"));

    let state = AppViewState::default();
    assert_eq!(state.locale.dir(), "rtl");
    assert!(!state.is_multi_currency); // MC = OFF default

    // Local PIN lock via Argon2id.
    let pin = SecretString::from("4829");
    let h = hash_local_pin(&pin).map_err(std::io::Error::other)?;
    assert!(verify_local_pin(&pin, &h).map_err(std::io::Error::other)?);
    assert!(!verify_local_pin(&SecretString::from("0000"), &h).map_err(std::io::Error::other)?);

    // Security helpers.
    assert!(is_allowed_external_url("https://hesabix.ir"));
    assert!(!is_allowed_external_url("javascript:alert(1)"));
    assert_eq!(
        sanitize_export_filename("../x/report.csv", "csv"),
        "report.csv"
    );
    assert!(escape_csv_cell("=1+1").starts_with("\"'="));

    // Verify Android manifest hardening directly on disk (S5 I3).
    let manifest = std::fs::read_to_string("../../apps/android/app/src/main/AndroidManifest.xml")?;
    assert!(manifest.contains("android:allowBackup=\"false\""));
    assert!(manifest.contains("android:fullBackupContent=\"false\""));
    assert!(manifest.contains("android:dataExtractionRules=\"@xml/data_extraction_rules\""));
    assert!(manifest.contains("android:usesCleartextTraffic=\"false\""));
    assert!(manifest.contains("android:supportsRtl=\"true\""));
    assert!(manifest.contains("android:icon=\"@mipmap/ic_launcher\""));
    assert!(manifest.contains("android:roundIcon=\"@mipmap/ic_launcher_round\""));

    for asset in [
        "../../packaging/icons/hesabix.svg",
        "../../packaging/windows/hesabix.ico",
        "../../packaging/linux/hesabix-256.png",
        "../../packaging/macos/AppIcon.icns",
        "../../packaging/macos/Info.plist",
    ] {
        let meta = std::fs::metadata(asset)?;
        assert!(meta.len() > 0, "expected non-empty icon asset: {asset}");
    }
    let icns = std::fs::read("../../packaging/macos/AppIcon.icns")?;
    assert_eq!(icns.get(0..4), Some(b"icns".as_slice()));

    // Offline product creation, manual journal balance validation & CSV formula neutralization.
    let (_prod_id, prod_op) = hesabix_app::viewmodels::action_create_product_offline(
        &vault,
        "SKU-POS-1",
        "کالای تستی",
        "۱۵۰٬۰۰۰",
        0,
    )?;
    assert!(prod_op.is_some());

    let balanced = hesabix_app::viewmodels::validate_manual_journal_lines(&[
        ("10401".to_owned(), "۵۰۰٬۰۰۰".to_owned(), "0".to_owned()),
        ("50001".to_owned(), "0".to_owned(), "۵۰۰٬۰۰۰".to_owned()),
    ])?;
    assert_eq!(balanced.0.value(), dec!(500000));
    assert!(
        hesabix_app::viewmodels::validate_manual_journal_lines(&[
            ("10401".to_owned(), "500".to_owned(), "0".to_owned()),
            ("50001".to_owned(), "0".to_owned(), "400".to_owned()),
        ])
        .is_err()
    );

    // Insert a document whose description attempts CSV formula injection.
    repo::create_document_offline(
        &vault,
        repo::NewOfflineDocument {
            doc_id: hesabix_core::ids::DocumentId::new_v7(),
            fiscal_year_id: "fy-1",
            currency_id: "irr",
            document_date: "2026-12-18",
            document_type: "invoice_sales",
            description: Some("=SUM(A1)"),
            payload: serde_json::json!({ "total": "1000" }),
            depends_on: None,
        },
    )?;
    let (safe_name, csv) =
        hesabix_app::viewmodels::action_export_documents_csv(&vault, "../../evil_docs.csv")?;
    assert_eq!(safe_name, "evil_docs.csv");
    assert!(
        csv.contains("\"'=SUM(A1)\""),
        "expected formula-neutralized CSV cell, got:\n{csv}"
    );

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
