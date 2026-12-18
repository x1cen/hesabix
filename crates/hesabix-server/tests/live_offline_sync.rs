//! Live TCP end-to-end offline-first sync test:
//! Encrypted SQLCipher `LocalVault` -> `hesabix-sync` (`HttpSyncClient`) -> real TCP Axum server -> PG16 (`NOBYPASSRLS`).

use chrono::NaiveDate;
use hesabix_auth::JwtKeyRing;
use hesabix_auth::firewall::FirewallState;
use hesabix_core::entities::{AccountType, BusinessField, BusinessType, PersonType};
use hesabix_core::ids::{
    AccountId, BusinessId, CurrencyId, DeviceId, DocumentId, DocumentLineId, FiscalYearId,
    PersonId, UserId,
};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money};
use hesabix_db_pg::pool::{create_pg_pool, run_migrations};
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx;
use hesabix_local_db::key_store::VaultDek;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo as local_repo;
use hesabix_proto::accounting::PersonDto;
use hesabix_server::{AppState, build_router};
use hesabix_sync::client::HttpSyncClient;
use hesabix_sync::engine::run_sync_cycle;
use secrecy::SecretString;
use std::sync::Arc;

#[tokio::test]
async fn live_tcp_offline_sync_remaps_provisional_code_and_encrypts_at_rest()
-> Result<(), Box<dyn std::error::Error>> {
    let owner_url = match std::env::var("TEST_OWNER_DATABASE_URL") {
        Ok(u) => u,
        Err(_) => return Ok(()),
    };

    let owner_pool = create_pg_pool(&owner_url, 4).await?;
    run_migrations(&owner_pool).await?;
    repos::seed_default_currencies(&owner_pool).await?;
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
    let app_pool = create_pg_pool(&app_url, 8).await?;
    let state = AppState::new(
        app_pool.clone(),
        Arc::new(JwtKeyRing::generate_ephemeral("live-k1")?),
        Arc::new(FirewallState::new(Vec::new(), Vec::new())),
    );
    let router = build_router(state, 1_048_576);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let base_url = format!("http://{addr}");
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    // Bootstrap user, business, fiscal year, and ledger accounts via real HTTP.
    let http = reqwest::Client::new();
    let dev = DeviceId::new_v7();
    let reg: serde_json::Value = http
        .post(format!("{base_url}/api/v2/auth/register"))
        .json(&serde_json::json!({
            "email": format!("live-{}@example.com", uuid::Uuid::now_v7()),
            "password": "StrongLivePassword123!",
            "device_id": dev,
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let token = reg["data"]["access_token"]
        .as_str()
        .ok_or("missing access_token")?
        .to_owned();
    let user_id: UserId = serde_json::from_value(reg["data"]["user"]["id"].clone())?;

    let curs: serde_json::Value = http
        .get(format!("{base_url}/api/v2/currencies"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let cur_id: CurrencyId = serde_json::from_value(curs["data"][0]["id"].clone())?;

    let biz: serde_json::Value = http
        .post(format!("{base_url}/api/v2/businesses"))
        .bearer_auth(&token)
        .json(&serde_json::json!({
            "name": "Live Sync Trading",
            "business_type": BusinessType::Company,
            "business_field": BusinessField::Trading,
            "default_currency_id": cur_id,
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let biz_id: BusinessId = serde_json::from_value(biz["data"]["id"].clone())?;
    let biz_hdr = biz_id.to_string();

    let fy: serde_json::Value = http
        .post(format!("{base_url}/api/v2/fiscal-years"))
        .bearer_auth(&token)
        .header("x-business-id", &biz_hdr)
        .json(&serde_json::json!({
            "title": "1405",
            "start_date": "2026-03-21",
            "end_date": "2027-03-20",
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let fy_id: FiscalYearId = serde_json::from_value(fy["data"]["id"].clone())?;

    let a1: serde_json::Value = http
        .post(format!("{base_url}/api/v2/accounts"))
        .bearer_auth(&token)
        .header("x-business-id", &biz_hdr)
        .json(&serde_json::json!({
            "code": "10401",
            "name": "Accounts Receivable",
            "account_type": AccountType::Asset,
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let a2: serde_json::Value = http
        .post(format!("{base_url}/api/v2/accounts"))
        .bearer_auth(&token)
        .header("x-business-id", &biz_hdr)
        .json(&serde_json::json!({
            "code": "50001",
            "name": "Sales Revenue",
            "account_type": AccountType::Revenue,
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let acc_ar: AccountId = serde_json::from_value(a1["data"]["id"].clone())?;
    let acc_rev: AccountId = serde_json::from_value(a2["data"]["id"].clone())?;

    // Open encrypted SQLCipher vault and queue offline Person + balanced Sales Invoice.
    let dir = std::env::temp_dir().join(format!("hbx-live-sync-{}", uuid::Uuid::now_v7()));
    let db_path = dir.join("vault.db");
    let vault = LocalVault::open(&db_path, &VaultDek::generate())?;
    local_repo::init_sync_meta(&vault, biz_id, dev, "LIVE1")?;

    let sentinel = "SECRET_LIVE_OFFLINE_CLIENT_9911";
    let person_id = PersonId::new_v7();
    let p_op = local_repo::create_person_local(
        &vault,
        &PersonDto {
            id: person_id,
            person_group_id: None,
            code: "LIVE-P1".to_owned(),
            alias_name: sentinel.to_owned(),
            person_types: vec![PersonType::Customer],
            phone: None,
            email: None,
            address: None,
            national_id: None,
            version: 0,
        },
        None,
    )?;

    let doc_id = DocumentId::new_v7();
    let doc = JournalDocument {
        id: doc_id,
        business_id: biz_id,
        fiscal_year_id: fy_id,
        currency_id: cur_id,
        created_by_user_id: user_id,
        code: None,
        provisional_code: None,
        document_date: NaiveDate::from_ymd_opt(2026, 12, 18).ok_or("bad date")?,
        registered_at: chrono::Utc::now(),
        document_type: DocumentType::InvoiceSales,
        status: DocumentStatus::Posted,
        is_proforma: false,
        project_id: None,
        description: Some("live offline invoice".to_owned()),
        lines: vec![
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: acc_ar,
                person_id: Some(person_id),
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::parse_localized("125000")?,
                credit: Money::ZERO,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::parse_localized("125000")?,
                credit_base: BaseMoney::ZERO,
                description: None,
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: acc_rev,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::ZERO,
                credit: Money::parse_localized("125000")?,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::parse_localized("125000")?,
                description: None,
            },
        ],
    };

    let (_d_op, prov) = local_repo::create_document_offline(
        &vault,
        local_repo::NewOfflineDocument {
            doc_id,
            fiscal_year_id: &fy_id.to_string(),
            currency_id: &cur_id.to_string(),
            document_date: "2026-12-18",
            document_type: "invoice_sales",
            description: Some("live offline invoice"),
            payload: serde_json::to_value(&doc)?,
            depends_on: Some(p_op),
        },
    )?;
    assert_eq!(prov, "OFF-LIVE1-000001");
    assert_eq!(local_repo::pending_outbox_count(&vault)?, 2);
    vault.checkpoint_passive()?;

    // Verify zero plaintext leak in encrypted `.db` and `.db-wal` before sync.
    let needle = sentinel.as_bytes();
    for suffix in ["", "-wal"] {
        let mut p = db_path.as_os_str().to_os_string();
        p.push(suffix);
        let fp = std::path::Path::new(&p);
        if fp.exists() {
            let raw = std::fs::read(fp)?;
            assert!(
                !raw.windows(needle.len()).any(|w| w == needle),
                "PLAINTEXT LEAK detected in {fp:?}"
            );
        }
    }

    // Reconnect and sync over real TCP using HttpSyncClient.
    let client = HttpSyncClient::new(&base_url, SecretString::from(token))?;
    let report = run_sync_cycle(&vault, &client).await?;
    assert_eq!(report.pushed_ok, 2);
    assert_eq!(report.conflicted, 0);
    assert_eq!(local_repo::pending_outbox_count(&vault)?, 0);

    // Local SQLCipher DB holds both canonical and provisional codes.
    let found_local = local_repo::find_local_document_by_any_code(&vault, "OFF-LIVE1-000001")?;
    let (local_doc_id, canon_opt, kept_prov, state) =
        found_local.ok_or("missing local document by provisional code")?;
    let canonical = canon_opt.ok_or("missing canonical code")?;
    assert_eq!(local_doc_id, doc_id.to_string());
    assert!(
        canonical.starts_with("INV-14050927-"),
        "unexpected canonical code: {canonical}"
    );
    assert_eq!(kept_prov.as_deref(), Some("OFF-LIVE1-000001"));
    assert_eq!(state, "synced");

    // Server PostgreSQL DB maps provisional code to the exact same canonical code.
    let mut tx = hesabix_db_pg::TenantTx::begin(&app_pool, biz_id).await?;
    let found_pg = repos::find_document_code_by_provisional(&mut tx, "OFF-LIVE1-000001").await?;
    assert_eq!(found_pg, Some((doc_id, canonical.clone())));
    tx.commit().await?;

    // Re-check zero plaintext leak in encrypted vault after pull/checkpoint.
    vault.checkpoint_passive()?;
    for suffix in ["", "-wal"] {
        let mut p = db_path.as_os_str().to_os_string();
        p.push(suffix);
        let fp = std::path::Path::new(&p);
        if fp.exists() {
            let raw = std::fs::read(fp)?;
            assert!(
                !raw.windows(needle.len()).any(|w| w == needle),
                "PLAINTEXT LEAK detected in {fp:?} after sync"
            );
        }
    }

    // Exercise additional v2 REST APIs + two-device encrypted sync!
    let me: serde_json::Value = http
        .get(format!("{base_url}/api/v2/auth/me"))
        .bearer_auth(client_token_from(&reg))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(me["data"]["id"], serde_json::to_value(user_id)?);

    let businesses: serde_json::Value = http
        .get(format!("{base_url}/api/v2/businesses"))
        .bearer_auth(client_token_from(&reg))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert!(businesses["data"].as_array().is_some_and(|a| !a.is_empty()));

    let fys: serde_json::Value = http
        .get(format!("{base_url}/api/v2/fiscal-years"))
        .bearer_auth(client_token_from(&reg))
        .header("x-business-id", &biz_hdr)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(fys["data"].as_array().map(Vec::len), Some(1));

    let _wh: serde_json::Value = http
        .post(format!("{base_url}/api/v2/warehouses"))
        .bearer_auth(client_token_from(&reg))
        .header("x-business-id", &biz_hdr)
        .json(&serde_json::json!({
            "id": hesabix_core::ids::WarehouseId::new_v7(),
            "code": "WH-1",
            "name": "Main Warehouse",
            "is_active": true,
            "version": 0,
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let whs: serde_json::Value = http
        .get(format!("{base_url}/api/v2/warehouses"))
        .bearer_auth(client_token_from(&reg))
        .header("x-business-id", &biz_hdr)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(whs["data"].as_array().map(Vec::len), Some(1));

    let docs_by_prov: serde_json::Value = http
        .get(format!("{base_url}/api/v2/documents?code=OFF-LIVE1-000001"))
        .bearer_auth(client_token_from(&reg))
        .header("x-business-id", &biz_hdr)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(docs_by_prov["data"].as_array().map(Vec::len), Some(1));
    assert_eq!(docs_by_prov["data"][0]["code"], canonical);

    // Queue a product offline on Device A and push via HttpSyncClient.
    let prod_id = hesabix_core::ids::ProductId::new_v7();
    local_repo::upsert_product_local(
        &vault,
        &hesabix_proto::accounting::ProductDto {
            id: prod_id,
            category_id: None,
            code: "LIVE-SKU-1".to_owned(),
            name: "کالای همگام".to_owned(),
            item_type: hesabix_core::entities::ProductItemType::Product,
            sale_price: Money::parse_localized("75000")?,
            purchase_price: Money::parse_localized("50000")?,
            barcode: None,
            unit: "pcs".to_owned(),
            version: 0,
        },
        true,
    )?;
    let r_prod = run_sync_cycle(&vault, &client).await?;
    assert_eq!(r_prod.pushed_ok, 1);

    // Create additional accounts and post a balanced commercial invoice via /api/v2/invoices.
    let mut extra_accs = Vec::new();
    for (code, name, ty) in [
        ("50002", "Sales Return", AccountType::Revenue),
        ("50003", "Sales Discount", AccountType::Expense),
        ("20101", "Output Tax", AccountType::Liability),
        ("10501", "Inventory", AccountType::Asset),
        ("10502", "Input Tax", AccountType::Asset),
        ("40001", "Purchase Discount", AccountType::Revenue),
        ("60001", "Expense", AccountType::Expense),
    ] {
        let resp: serde_json::Value = http
            .post(format!("{base_url}/api/v2/accounts"))
            .bearer_auth(client_token_from(&reg))
            .header("x-business-id", &biz_hdr)
            .json(&serde_json::json!({
                "code": code,
                "name": name,
                "account_type": ty,
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let aid: AccountId = serde_json::from_value(resp["data"]["id"].clone())?;
        extra_accs.push(aid);
    }
    let inv_resp: serde_json::Value = http
        .post(format!("{base_url}/api/v2/invoices"))
        .bearer_auth(client_token_from(&reg))
        .header("x-business-id", &biz_hdr)
        .json(&serde_json::json!({
            "fiscal_year_id": fy_id,
            "currency_id": cur_id,
            "is_multi_currency": false,
            "person_id": person_id,
            "kind": "sales",
            "document_date": "2026-12-18",
            "accounts": {
                "person_account_id": acc_ar,
                "revenue_account_id": acc_rev,
                "sales_return_account_id": extra_accs[0],
                "sales_discount_account_id": extra_accs[1],
                "output_tax_account_id": extra_accs[2],
                "inventory_account_id": extra_accs[3],
                "input_tax_account_id": extra_accs[4],
                "purchase_discount_account_id": extra_accs[5],
                "expense_account_id": extra_accs[6],
            },
            "lines": [{
                "product_id": prod_id,
                "quantity": "2",
                "unit_price": "75000",
                "discount": "10000",
                "tax": "14000",
            }],
            "description": "api invoice",
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(inv_resp["data"]["totals"]["total_payable"], "154000");

    // Account ledger running balance for Receivables = 125000 + 154000 = 279000.
    let ledger: serde_json::Value = http
        .get(format!("{base_url}/api/v2/reports/account-ledger/{acc_ar}"))
        .bearer_auth(client_token_from(&reg))
        .header("x-business-id", &biz_hdr)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let ledger_rows = ledger["data"].as_array().ok_or("ledger not array")?;
    assert_eq!(ledger_rows.len(), 2);
    assert_eq!(
        ledger_rows[1]["running_balance_base"]
            .as_str()
            .and_then(|s| s.parse::<rust_decimal::Decimal>().ok()),
        Some(rust_decimal::Decimal::from(279_000))
    );

    // Live OpenAPI JSON endpoint.
    let openapi: serde_json::Value = http
        .get(format!("{base_url}/api/v2/openapi.json"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert!(openapi.get("openapi").is_some());

    // Two-device sync: Device B opens a brand-new encrypted SQLCipher vault and pulls everything!
    let db_b_path = dir.join("vault_b.db");
    let vault_b = LocalVault::open(&db_b_path, &VaultDek::generate())?;
    local_repo::init_sync_meta(&vault_b, biz_id, DeviceId::new_v7(), "DEVB2")?;
    let report_b = run_sync_cycle(&vault_b, &client).await?;
    assert!(
        report_b.pulled >= 3,
        "expected person+product+doc, got {}",
        report_b.pulled
    );
    assert_eq!(local_repo::list_persons_local(&vault_b, 10)?.len(), 1);
    assert_eq!(local_repo::list_products_local(&vault_b, 10)?.len(), 1);
    let docs_b = local_repo::list_documents_local(&vault_b, 10)?;
    assert!(
        docs_b
            .iter()
            .any(|d| d.code.as_deref() == Some(canonical.as_str()))
    );

    // Logout revokes the active refresh session family cleanly.
    let lo: serde_json::Value = http
        .post(format!("{base_url}/api/v2/auth/logout"))
        .bearer_auth(client_token_from(&reg))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(lo["data"]["logged_out"], true);
    let rt_after_logout = http
        .post(format!("{base_url}/api/v2/auth/refresh"))
        .json(&serde_json::json!({
            "refresh_token": reg["data"]["refresh_token"],
            "device_id": dev,
        }))
        .send()
        .await?;
    assert_eq!(rt_after_logout.status(), reqwest::StatusCode::UNAUTHORIZED);

    drop(vault_b);
    drop(vault);
    server_task.abort();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

fn client_token_from(reg: &serde_json::Value) -> String {
    reg["data"]["access_token"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}
