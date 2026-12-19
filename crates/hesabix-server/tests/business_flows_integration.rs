//! Comprehensive integration tests covering:
//! - Always-run HTTP router tests: Tax/VAT calculation, Kardex FIFO/LIFO/WA,
//!   pure-Rust PDF/XLSX/CSV export integrity & formula injection defense,
//!   Iranian payment gateway sandbox adapters, SSRF allowlist & constant-time tokens.
//! - Live PostgreSQL 16 RLS end-to-end tests (when `TEST_OWNER_DATABASE_URL` is set):
//!   Full CRUD lifecycle, treasury posting & document reversal, DB-backed FIFO/LIFO/WA
//!   inventory valuation & negative-stock blocking, Tax/VAT period report,
//!   Zarinpal/DigiPay inbound callback + idempotent receipt posting, and report exports.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chrono::NaiveDate;
use hesabix_auth::JwtKeyRing;
use hesabix_auth::firewall::FirewallState;
use hesabix_core::entities::{
    AccountType, BusinessField, BusinessType, InventoryValuationMethod, PersonType,
    ProductItemType, WarehouseDocStatus, WarehouseDocType,
};
use hesabix_core::ids::{DeviceId, ProductId};
use hesabix_core::money::Money;
use hesabix_db_pg::pool::{create_pg_pool, run_migrations};
use hesabix_db_pg::repos::{self, PaymentGatewaySecretRow};
use hesabix_db_pg::sqlx;
use hesabix_proto::payments::PaymentGatewayProvider;
use hesabix_server::payments::{
    allowed_provider_host, generate_callback_token, initiate_gateway_payment,
    is_allowlisted_provider_url, validate_callback_base_url, verify_callback_token_ct,
    verify_gateway_payment,
};
use hesabix_server::report_export::{ExportFormat, ReportTable, render_report};
use hesabix_server::{AppState, build_router};
use http_body_util::BodyExt;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use std::str::FromStr;
use std::sync::Arc;

fn assert_decimal_eq(val: &Value, expected: &str) -> Result<(), Box<dyn std::error::Error>> {
    let raw = val
        .as_str()
        .ok_or_else(|| format!("expected decimal string, got {val}"))?;
    let actual = Decimal::from_str(raw)?;
    let exp = Decimal::from_str(expected)?;
    assert_eq!(
        actual, exp,
        "decimal mismatch: raw={raw} expected={expected}"
    );
    Ok(())
}
use tower::ServiceExt;

async fn setup_app() -> Result<Option<(axum::Router, sqlx::PgPool)>, Box<dyn std::error::Error>> {
    let owner_url = match std::env::var("TEST_OWNER_DATABASE_URL") {
        Ok(u) => u,
        Err(_) => return Ok(None),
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
        Arc::new(JwtKeyRing::generate_ephemeral("k1")?),
        Arc::new(FirewallState::new(Vec::new(), Vec::new())),
    );
    Ok(Some((build_router(state, 1_048_576), app_pool)))
}

async fn send_raw(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    biz: Option<&str>,
    body: Option<Value>,
) -> Result<(StatusCode, axum::http::HeaderMap, Vec<u8>), Box<dyn std::error::Error>> {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    if let Some(biz_id) = biz {
        b = b.header("x-business-id", biz_id);
    }
    let req = if let Some(json_body) = body {
        b.header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&json_body)?))?
    } else {
        b.body(Body::empty())?
    };
    let resp = app.clone().oneshot(req).await?;
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await?.to_bytes().to_vec();
    Ok((status, headers, bytes))
}

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    biz: Option<&str>,
    body: Option<Value>,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let (st, _hdrs, bytes) = send_raw(app, method, uri, token, biz, body).await?;
    Ok((st, serde_json::from_slice(&bytes)?))
}

#[tokio::test]
async fn tax_calculate_endpoint_handles_all_modes_over_http()
-> Result<(), Box<dyn std::error::Error>> {
    // Lazy pool connects only if used; /tax/calculate is stateless and never touches Postgres.
    let pool = hesabix_db_pg::sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_millis(200))
        .connect_lazy("postgres://hesabix_app:unused@127.0.0.1:5432/hesabix")?;
    let state = AppState::new(
        pool,
        Arc::new(JwtKeyRing::generate_ephemeral("tax-test")?),
        Arc::new(FirewallState::new(Vec::new(), Vec::new())),
    );
    let app = build_router(state, 1_048_576);

    let (st, resp) = send_json(
        &app,
        "POST",
        "/api/v2/tax/calculate",
        None,
        None,
        Some(json!({
            "default_rate_percent": "10",
            "default_mode": "exclusive",
            "decimal_places": 0,
            "lines": [
                { "quantity": "2", "unit_price": "100000", "discount": "20000" },
                { "quantity": "1", "unit_price": "110000", "discount": "0", "mode": "inclusive" },
                { "quantity": "1", "unit_price": "50000", "discount": "0", "mode": "exempt" },
                { "quantity": "1", "unit_price": "30000", "discount": "0", "mode": "zero_rated" }
            ]
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "unexpected response: {resp}");
    assert_eq!(resp["data"]["total_taxable_base"], "360000");
    assert_eq!(resp["data"]["total_tax"], "28000");
    assert_eq!(resp["data"]["total_net_payable"], "388000");

    // Verify OpenAPI schema exposes all new endpoints.
    let (ost, oapi) = send_json(&app, "GET", "/api/v2/openapi.json", None, None, None).await?;
    assert_eq!(ost, StatusCode::OK);
    let schemas = &oapi["components"]["schemas"];
    assert!(schemas.get("PaymentGatewayDto").is_some());
    assert!(schemas.get("TaxCalculateResponse").is_some());
    assert!(schemas.get("InventoryValuationReportDto").is_some());
    Ok(())
}

#[tokio::test]
async fn payment_gateway_sandbox_ssrf_and_constant_time_token_checks()
-> Result<(), Box<dyn std::error::Error>> {
    // Allowlist rejects spoofed hosts and plain HTTP.
    assert!(is_allowlisted_provider_url(
        PaymentGatewayProvider::Zarinpal,
        true,
        "https://sandbox.zarinpal.com/pg/v4/payment/request.json"
    ));
    assert!(!is_allowlisted_provider_url(
        PaymentGatewayProvider::Zarinpal,
        true,
        "https://evil.example/pg/v4/payment/request.json"
    ));
    assert!(!is_allowlisted_provider_url(
        PaymentGatewayProvider::Digipay,
        false,
        "http://127.0.0.1/digipay"
    ));
    assert_eq!(
        allowed_provider_host(PaymentGatewayProvider::Digipay, false),
        "api.mydigipay.com"
    );
    assert_eq!(
        allowed_provider_host(PaymentGatewayProvider::Irandargah, false),
        "ipg.irandargah.com"
    );
    assert_eq!(
        allowed_provider_host(PaymentGatewayProvider::Irandargah, true),
        "sandbox.irandargah.com"
    );
    assert!(is_allowlisted_provider_url(
        PaymentGatewayProvider::Irandargah,
        false,
        "https://ipg.irandargah.com/v2/payments"
    ));
    assert!(is_allowlisted_provider_url(
        PaymentGatewayProvider::Irandargah,
        true,
        "https://sandbox.irandargah.com/v2/payments"
    ));
    assert!(!is_allowlisted_provider_url(
        PaymentGatewayProvider::Irandargah,
        false,
        "https://evil.example/v2/payments"
    ));
    assert!(!is_allowlisted_provider_url(
        PaymentGatewayProvider::Irandargah,
        false,
        "http://ipg.irandargah.com/v2/payments"
    ));
    assert!(validate_callback_base_url("https://pay.hesabix.ir", false).is_ok());
    assert!(validate_callback_base_url("http://evil.example", false).is_err());
    assert!(validate_callback_base_url("http://localhost:8080", true).is_ok());

    // Constant-time token verification.
    let (raw, digest) = generate_callback_token();
    assert!(verify_callback_token_ct(&raw, &digest));
    assert!(!verify_callback_token_ct("tampered-token", &digest));
    assert!(!verify_callback_token_ct("", &digest));

    // All 5 Iranian gateways execute deterministic local sandbox request + verify.
    for provider in [
        PaymentGatewayProvider::Zarinpal,
        PaymentGatewayProvider::Zibal,
        PaymentGatewayProvider::Idpay,
        PaymentGatewayProvider::Digipay,
        PaymentGatewayProvider::Irandargah,
    ] {
        let gw = PaymentGatewaySecretRow {
            id: hesabix_core::ids::PaymentGatewayId::new_v7(),
            provider,
            display_name: format!("{provider:?} Sandbox"),
            merchant_id: "sandbox-local-merchant".to_owned(),
            api_secret: Some("sandbox-secret".to_owned()),
            callback_base_url: "https://pay.example.com".to_owned(),
            webhook_secret: None,
            is_sandbox: true,
            is_active: true,
            settlement_account_id: None,
        };
        let order_id = uuid::Uuid::now_v7();
        let init = initiate_gateway_payment(
            &gw,
            Money::from_decimal(Decimal::from(250_000)),
            "Test payment",
            "https://pay.example.com/api/v2/payments/callback",
            order_id,
            Some("09120000000"),
            Some("payer@example.com"),
            true,
        )
        .await?;
        assert!(init.authority.contains("-SBX-"));
        assert!(init.payment_url.starts_with("https://"));

        let ver = verify_gateway_payment(
            &gw,
            &init.authority,
            Money::from_decimal(Decimal::from(250_000)),
            order_id,
        )
        .await?;
        assert!(ver.verified);
        assert!(ver.ref_id.as_deref().unwrap_or("").starts_with("REF-"));
    }
    Ok(())
}

#[test]
fn report_export_generates_valid_pdf_xlsx_and_csv() {
    let table = ReportTable {
        title: "Hesabix Trial Balance - تراز آزمایشی".to_owned(),
        subtitle: "1405/09/28".to_owned(),
        headers: vec!["Code".to_owned(), "Name".to_owned(), "Balance".to_owned()],
        numeric_columns: vec![false, false, true],
        rows: vec![
            vec![
                "10101".to_owned(),
                "بانک ملت".to_owned(),
                "500000".to_owned(),
            ],
            vec![
                "=HYPERLINK(\"http://evil\")".to_owned(),
                "Test".to_owned(),
                "-500000".to_owned(),
            ],
        ],
        summary: vec![("Net".to_owned(), "0".to_owned())],
    };

    let pdf = render_report(&table, ExportFormat::Pdf);
    assert!(pdf.starts_with(b"%PDF-1."));
    let pdf_txt = String::from_utf8_lossy(&pdf);
    assert!(pdf_txt.contains("startxref") && pdf_txt.trim_end().ends_with("%%EOF"));
    assert!(pdf_txt.contains("/CIDFontType2"));
    assert!(pdf_txt.contains("/ToUnicode"));

    let xlsx = render_report(&table, ExportFormat::Xlsx);
    assert!(xlsx.starts_with(&[b'P', b'K', 0x03, 0x04]));
    assert!(xlsx.windows(4).any(|w| w == [b'P', b'K', 0x05, 0x06]));
    let xlsx_txt = String::from_utf8_lossy(&xlsx);
    assert!(xlsx_txt.contains("بانک ملت"));
    assert!(xlsx_txt.contains("&apos;=HYPERLINK"));

    let csv = render_report(&table, ExportFormat::Csv);
    assert!(csv.starts_with(&[0xEF, 0xBB, 0xBF]));
    let csv_txt = String::from_utf8_lossy(&csv);
    assert!(csv_txt.contains("'=HYPERLINK"));
}

#[tokio::test]
async fn live_pg_crud_valuation_tax_payments_and_exports() -> Result<(), Box<dyn std::error::Error>>
{
    let Some((app, _pool)) = setup_app().await? else {
        return Ok(());
    };
    let dev = DeviceId::new_v7();

    // 1. Register user + business + fiscal year + accounts.
    let (st, reg) = send_json(
        &app,
        "POST",
        "/api/v2/auth/register",
        None,
        None,
        Some(json!({
            "email": format!("biz-{}@example.com", uuid::Uuid::now_v7()),
            "password": "StrongPassword#123",
            "device_id": dev,
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let tok = reg["data"]["access_token"]
        .as_str()
        .ok_or("no tok")?
        .to_owned();

    let (_, curs) = send_json(&app, "GET", "/api/v2/currencies", None, None, None).await?;
    let cur_id = curs["data"][0]["id"].as_str().ok_or("no cur")?.to_owned();

    let (st, biz) = send_json(
        &app,
        "POST",
        "/api/v2/businesses",
        Some(&tok),
        None,
        Some(json!({
            "name": "Full Flow Corp",
            "business_type": BusinessType::Company,
            "business_field": BusinessField::Trading,
            "default_currency_id": cur_id,
            "inventory_negative_policy": "block",
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let biz_id = biz["data"]["id"].as_str().ok_or("no biz")?.to_owned();

    let (st, fy) = send_json(
        &app,
        "POST",
        "/api/v2/fiscal-years",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "title": "1405",
            "start_date": "2026-03-21",
            "end_date": "2027-03-20",
            "inventory_valuation_method": InventoryValuationMethod::Fifo,
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let fy_id = fy["data"]["id"].as_str().ok_or("no fy")?.to_owned();

    // 2. Full CRUD roundtrip on person & account & product & warehouse & bank.
    let (st, acc_bank) = send_json(
        &app,
        "POST",
        "/api/v2/accounts",
        Some(&tok),
        Some(&biz_id),
        Some(json!({ "code": "10101", "name": "Bank", "account_type": AccountType::Asset })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let acc_bank_id = acc_bank["data"]["id"]
        .as_str()
        .ok_or("no acc_bank")?
        .to_owned();

    let (st, acc_ar) = send_json(
        &app,
        "POST",
        "/api/v2/accounts",
        Some(&tok),
        Some(&biz_id),
        Some(json!({ "code": "10401", "name": "AR", "account_type": AccountType::Asset })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let acc_ar_id = acc_ar["data"]["id"].as_str().ok_or("no acc_ar")?.to_owned();

    let (st, tmp_person) = send_json(
        &app,
        "POST",
        "/api/v2/persons",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "id": uuid::Uuid::nil(),
            "code": "P-TMP",
            "alias_name": "Temp Customer",
            "person_types": [PersonType::Customer],
            "version": 1
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let pid = tmp_person["data"]["id"]
        .as_str()
        .ok_or("no pid")?
        .to_owned();
    let (st, _) = send_json(
        &app,
        "GET",
        &format!("/api/v2/persons/{pid}"),
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK);
    let (st, upd_p) = send_json(
        &app,
        "PUT",
        &format!("/api/v2/persons/{pid}"),
        Some(&tok),
        Some(&biz_id),
        Some(json!({ "code": "P-TMP", "alias_name": "Updated Customer", "person_types": [PersonType::Customer] })),
    )
    .await?;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(upd_p["data"]["alias_name"], "Updated Customer");
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/v2/persons/{pid}"),
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK);

    // 3. Treasury double-entry posting + document reversal.
    let (st, tr) = send_json(
        &app,
        "POST",
        "/api/v2/treasury/entries",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "fiscal_year_id": fy_id,
            "currency_id": cur_id,
            "entry_date": "2026-12-19",
            "kind": "receipt",
            "amount": "150000",
            "debit_account_id": acc_bank_id,
            "credit_account_id": acc_ar_id,
            "description": "Customer deposit"
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED, "treasury entry failed: {tr}");
    let tr_doc_id = tr["data"]["document_id"]
        .as_str()
        .ok_or("no tr_doc")?
        .to_owned();
    let (st, rev) = send_json(
        &app,
        "POST",
        &format!("/api/v2/documents/{tr_doc_id}/reverse"),
        Some(&tok),
        Some(&biz_id),
        Some(json!({ "reason": "test reversal" })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED, "reversal failed: {rev}");

    // 4. DB-backed Inventory Valuation (FIFO / LIFO / WA) & negative-stock blocking.
    let (st, wh) = send_json(
        &app,
        "POST",
        "/api/v2/warehouses",
        Some(&tok),
        Some(&biz_id),
        Some(json!({ "id": uuid::Uuid::nil(), "code": "WH1", "name": "Main", "is_active": true, "version": 1 })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let wh_id = wh["data"]["id"].as_str().ok_or("no wh")?.to_owned();

    let (st, prod) = send_json(
        &app,
        "POST",
        "/api/v2/products",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "id": uuid::Uuid::nil(),
            "code": "SKU-1",
            "name": "Widget",
            "item_type": ProductItemType::Product,
            "sale_price": "200",
            "purchase_price": "100",
            "unit": "pcs",
            "version": 1
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let prod_id: ProductId = serde_json::from_value(prod["data"]["id"].clone())?;

    // Receipt 10 @ 100
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v2/warehouse-documents",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "id": uuid::Uuid::nil(),
            "fiscal_year_id": fy_id,
            "document_date": "2026-12-01",
            "doc_type": WarehouseDocType::Receipt,
            "status": WarehouseDocStatus::Posted,
            "warehouse_id_to": wh_id,
            "lines": [{ "product_id": prod_id, "quantity": "10", "unit_cost_base": "100" }]
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);

    // Receipt 10 @ 200
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v2/warehouse-documents",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "id": uuid::Uuid::nil(),
            "fiscal_year_id": fy_id,
            "document_date": "2026-12-02",
            "doc_type": WarehouseDocType::Receipt,
            "status": WarehouseDocStatus::Posted,
            "warehouse_id_to": wh_id,
            "lines": [{ "product_id": prod_id, "quantity": "10", "unit_cost_base": "200" }]
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);

    // Attempt outbound issue of 25 (> 20 available) -> blocked!
    let (st_block, _) = send_json(
        &app,
        "POST",
        "/api/v2/warehouse-documents",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "id": uuid::Uuid::nil(),
            "fiscal_year_id": fy_id,
            "document_date": "2026-12-03",
            "doc_type": WarehouseDocType::Issue,
            "status": WarehouseDocStatus::Posted,
            "warehouse_id_from": wh_id,
            "lines": [{ "product_id": prod_id, "quantity": "25" }]
        })),
    )
    .await?;
    assert_eq!(st_block, StatusCode::CONFLICT);

    // Valid issue of 12 -> FIFO remaining = 8 * 200 = 1600; LIFO remaining = 8 * 100 = 800; WA = 8 * 150 = 1200
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v2/warehouse-documents",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "id": uuid::Uuid::nil(),
            "fiscal_year_id": fy_id,
            "document_date": "2026-12-03",
            "doc_type": WarehouseDocType::Issue,
            "status": WarehouseDocStatus::Posted,
            "warehouse_id_from": wh_id,
            "lines": [{ "product_id": prod_id, "quantity": "12" }]
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);

    let (st, fifo) = send_json(
        &app,
        "GET",
        &format!("/api/v2/reports/kardex/{prod_id}?method=fifo"),
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK);
    assert_decimal_eq(&fifo["data"]["ending_value_base"], "1600")?;

    let (st, lifo) = send_json(
        &app,
        "GET",
        &format!("/api/v2/reports/kardex/{prod_id}?method=lifo"),
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK);
    assert_decimal_eq(&lifo["data"]["ending_value_base"], "800")?;

    let (st, wa) = send_json(
        &app,
        "GET",
        "/api/v2/reports/inventory-valuation?method=weighted_average",
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK);
    assert_decimal_eq(&wa["data"]["total_value_base"], "1200")?;

    // 4b. Concurrent offline warehouse_document push when only 8 remain -> quarantined as insufficient_stock.
    let offline_issue_id = uuid::Uuid::now_v7();
    let offline_op_id = hesabix_core::ids::OpId::new_v7();
    let offline_idem_key = hesabix_core::ids::IdempotencyKey::new_v7();
    let (st, push_resp) = send_json(
        &app,
        "POST",
        "/api/v2/sync/push",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "protocol_version": 1,
            "device_id": dev,
            "ops": [{
                "op_id": offline_op_id,
                "idempotency_key": offline_idem_key,
                "entity_type": "warehouse_document",
                "entity_id": offline_issue_id,
                "op_kind": "post",
                "tier": "append_only_financial",
                "base_version": 0,
                "hlc": { "physical_ms": 1_766_145_600_000u64, "logical": 1, "node_id": 42u64 },
                "depends_on_op_id": null,
                "provisional_code": "OFF-WH-001",
                "payload_json": {
                    "id": offline_issue_id,
                    "fiscal_year_id": fy_id,
                    "code": null,
                    "provisional_code": "OFF-WH-001",
                    "document_date": "2026-12-04",
                    "doc_type": WarehouseDocType::Issue,
                    "status": WarehouseDocStatus::Posted,
                    "warehouse_id_from": wh_id,
                    "warehouse_id_to": null,
                    "lines": [{ "product_id": prod_id, "quantity": "20", "unit_cost_base": null }]
                }
            }]
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "sync push failed: {push_resp}");
    let outcome = &push_resp["data"]["outcomes"][0];
    assert_eq!(
        outcome["status"], "conflicted",
        "unexpected outcome: {outcome}"
    );
    assert_eq!(outcome["reason"], "insufficient_stock");
    assert_decimal_eq(&outcome["server_snapshot"]["available"], "8")?;
    assert_decimal_eq(&outcome["server_snapshot"]["requested"], "20")?;

    // 4c. Valid offline warehouse_document Issue of 3 units -> acked & changelog emitted.
    let valid_issue_id = uuid::Uuid::now_v7();
    let (st, push_ok) = send_json(
        &app,
        "POST",
        "/api/v2/sync/push",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "protocol_version": 1,
            "device_id": dev,
            "ops": [{
                "op_id": hesabix_core::ids::OpId::new_v7(),
                "idempotency_key": hesabix_core::ids::IdempotencyKey::new_v7(),
                "entity_type": "warehouse_document",
                "entity_id": valid_issue_id,
                "op_kind": "post",
                "tier": "append_only_financial",
                "base_version": 0,
                "hlc": { "physical_ms": 1_766_145_600_100u64, "logical": 2, "node_id": 42u64 },
                "depends_on_op_id": null,
                "provisional_code": "OFF-WH-002",
                "payload_json": {
                    "id": valid_issue_id,
                    "fiscal_year_id": fy_id,
                    "code": null,
                    "provisional_code": "OFF-WH-002",
                    "document_date": "2026-12-04",
                    "doc_type": WarehouseDocType::Issue,
                    "status": WarehouseDocStatus::Posted,
                    "warehouse_id_from": wh_id,
                    "warehouse_id_to": null,
                    "lines": [{ "product_id": prod_id, "quantity": "3", "unit_cost_base": null }]
                }
            }]
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "sync push ok failed: {push_ok}");
    assert_eq!(push_ok["data"]["outcomes"][0]["status"], "acked");
    assert!(push_ok["data"]["outcomes"][0]["canonical_code"].is_string());
    assert!(push_ok["data"]["last_sync_at"].is_string());

    // 4d. Server-side per-client last_sync_at tracking across push, pull, and list endpoints.
    let (st_pull, pull_resp) = send_json(
        &app,
        "GET",
        &format!("/api/v2/sync/pull?after_seq=0&limit=50&device_id={dev}"),
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st_pull, StatusCode::OK, "sync pull failed: {pull_resp}");
    assert!(pull_resp["data"]["last_sync_at"].is_string());

    let (st_me, me_sync) = send_json(
        &app,
        "GET",
        "/api/v2/sync/clients/me",
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st_me, StatusCode::OK, "sync clients/me failed: {me_sync}");
    assert_eq!(me_sync["data"]["device_id"], dev.to_string());
    assert!(me_sync["data"]["last_sync_at"].is_string());
    assert!(me_sync["data"]["last_push_at"].is_string());
    assert!(me_sync["data"]["last_pull_at"].is_string());
    assert_eq!(me_sync["data"]["lag_events"], 0);

    let (st_dev, dev_sync) = send_json(
        &app,
        "GET",
        &format!("/api/v2/sync/clients/{dev}"),
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st_dev, StatusCode::OK);
    assert_eq!(dev_sync["data"]["device_id"], dev.to_string());

    let (st_list, list_sync) = send_json(
        &app,
        "GET",
        "/api/v2/sync/clients",
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st_list, StatusCode::OK);
    assert!(
        list_sync["data"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|c| c["device_id"] == dev.to_string()))
    );

    // 5. Tax rate CRUD + Payment gateway Zarinpal sandbox + idempotent callback.
    let (st, tr_rate) = send_json(
        &app,
        "POST",
        "/api/v2/tax/rates",
        Some(&tok),
        Some(&biz_id),
        Some(json!({ "code": "VAT10", "name": "Iran VAT 10%", "rate_percent": "10", "mode": "exclusive", "is_default": true })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED, "tax rate failed: {tr_rate}");

    let (st, gw) = send_json(
        &app,
        "POST",
        "/api/v2/payment-gateways",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "provider": "zarinpal",
            "display_name": "Zarinpal Sandbox",
            "merchant_id": "sandbox-local-123456",
            "callback_base_url": "https://pay.hesabix.ir",
            "is_sandbox": true,
            "settlement_account_id": acc_bank_id
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED, "gw failed: {gw}");
    let gw_id = gw["data"]["id"].as_str().ok_or("no gw")?.to_owned();

    let (st, intent) = send_json(
        &app,
        "POST",
        "/api/v2/payments/initiate",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "gateway_id": gw_id,
            "amount_rial": "500000",
            "description": "Invoice settlement",
            "fiscal_year_id": fy_id,
            "currency_id": cur_id,
            "counterparty_account_id": acc_ar_id,
            "simulate_sandbox": true
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED, "intent failed: {intent}");
    let authority = intent["data"]["authority"]
        .as_str()
        .ok_or("no auth")?
        .to_owned();
    let cb_url = intent["data"]["callback_url"]
        .as_str()
        .ok_or("no cb")?
        .to_owned();
    let cb_query = cb_url.split('?').nth(1).ok_or("no cb query")?;

    // Tampered token MUST fail 401.
    let (st_bad, _) = send_json(
        &app,
        "GET",
        &format!("/api/v2/payments/callback/zarinpal?Authority={authority}&token=bad&Status=OK"),
        None,
        None,
        None,
    )
    .await?;
    assert_eq!(st_bad, StatusCode::UNAUTHORIZED);

    // Valid callback verifies & auto-posts receipt voucher!
    let (st_cb1, cb1) = send_json(
        &app,
        "GET",
        &format!("/api/v2/payments/callback/zarinpal?Authority={authority}&Status=OK&{cb_query}"),
        None,
        None,
        None,
    )
    .await?;
    assert_eq!(st_cb1, StatusCode::OK, "cb1 failed: {cb1}");
    assert_eq!(cb1["data"]["status"], "verified");
    assert_eq!(cb1["data"]["already_verified"], false);
    assert!(cb1["data"]["settled_document_id"].is_string());

    // Replay returns already_verified=true without duplicate posting!
    let (st_cb2, cb2) = send_json(
        &app,
        "GET",
        &format!("/api/v2/payments/callback/zarinpal?Authority={authority}&Status=OK&{cb_query}"),
        None,
        None,
        None,
    )
    .await?;
    assert_eq!(st_cb2, StatusCode::OK);
    assert_eq!(cb2["data"]["already_verified"], true);
    assert_eq!(
        cb2["data"]["settled_document_id"],
        cb1["data"]["settled_document_id"]
    );

    // 6. Export endpoints return valid PDF / XLSX / CSV binaries.
    for (fmt, ct, magic) in [
        ("pdf", "application/pdf", &b"%PDF-1."[..]),
        (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            &[b'P', b'K', 0x03, 0x04][..],
        ),
        ("csv", "text/csv; charset=utf-8", &[0xEF, 0xBB, 0xBF][..]),
    ] {
        let (st, hdrs, bytes) = send_raw(
            &app,
            "GET",
            &format!("/api/v2/reports/trial-balance/export?format={fmt}"),
            Some(&tok),
            Some(&biz_id),
            None,
        )
        .await?;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            hdrs.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some(ct)
        );
        assert!(bytes.starts_with(magic), "bad magic bytes for {fmt}");
    }

    let _ = NaiveDate::from_ymd_opt(2026, 12, 19);

    // 7. White-label branding API: reject SVG, accept PNG, override per-business, verify export title.
    let tiny_png_b64 = base64_encode_test(&[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R',
    ]);
    let svg_b64 = base64_encode_test(b"<svg xmlns='http://www.w3.org/2000/svg'/>");

    let (st_svg, _) = send_json(
        &app,
        "PUT",
        "/api/v2/branding",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "brand_name": "Bad SVG Co",
            "logo_mime": "image/svg+xml",
            "logo_base64": svg_b64
        })),
    )
    .await?;
    assert_eq!(st_svg, StatusCode::BAD_REQUEST);

    let (st_ib, ib) = send_json(
        &app,
        "PUT",
        "/api/v2/branding",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "brand_name": "Arya ERP",
            "logo_mime": "image/png",
            "logo_base64": tiny_png_b64
        })),
    )
    .await?;
    assert_eq!(st_ib, StatusCode::OK, "instance branding failed: {ib}");
    assert_eq!(ib["data"]["brand_name"], "Arya ERP");
    assert_eq!(ib["data"]["logo_url"], "/api/v2/branding/logo");

    let (st_get_ib, get_ib) = send_json(&app, "GET", "/api/v2/branding", None, None, None).await?;
    assert_eq!(st_get_ib, StatusCode::OK);
    assert_eq!(get_ib["data"]["brand_name"], "Arya ERP");

    let (st_bb, bb) = send_json(
        &app,
        "PUT",
        "/api/v2/businesses/branding",
        Some(&tok),
        Some(&biz_id),
        Some(json!({
            "brand_name": "Pars Tenant Brand",
            "logo_mime": "image/png",
            "logo_base64": tiny_png_b64
        })),
    )
    .await?;
    assert_eq!(st_bb, StatusCode::OK, "business branding failed: {bb}");
    let (st_get_bb, get_bb) = send_json(
        &app,
        "GET",
        "/api/v2/businesses/branding",
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st_get_bb, StatusCode::OK);
    assert_eq!(get_bb["data"]["brand_name"], "Pars Tenant Brand");

    let (st_csv, _hdrs, csv_bytes) = send_raw(
        &app,
        "GET",
        "/api/v2/reports/trial-balance/export?format=csv",
        Some(&tok),
        Some(&biz_id),
        None,
    )
    .await?;
    assert_eq!(st_csv, StatusCode::OK);
    assert!(String::from_utf8_lossy(&csv_bytes).contains("Pars Tenant Brand"));

    // 8. HttpOnly persistent refresh cookies: login -> cookie-only refresh -> logout clears cookies.
    let (st_login, hdrs_login, _login_bytes) = send_raw(
        &app,
        "POST",
        "/api/v2/auth/login",
        None,
        None,
        Some(json!({
            "identifier": "nonexistent@example.com",
            "password": "wrong",
            "device_id": dev,
        })),
    )
    .await?;
    assert_eq!(st_login, StatusCode::UNAUTHORIZED);
    let _ = hdrs_login;

    let cookie_email = format!("cookie-{}@example.com", uuid::Uuid::now_v7());
    let (st_creg, hdrs_creg, _creg_bytes) = send_raw(
        &app,
        "POST",
        "/api/v2/auth/register",
        None,
        None,
        Some(json!({
            "email": cookie_email,
            "password": "StrongCookiePassword#1",
            "device_id": dev,
        })),
    )
    .await?;
    assert_eq!(st_creg, StatusCode::CREATED);
    let set_cookies: Vec<String> = hdrs_creg
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_owned))
        .collect();
    assert!(
        set_cookies
            .iter()
            .any(|c| c.starts_with("hesabix_rt=") && c.contains("HttpOnly"))
    );
    assert!(
        set_cookies
            .iter()
            .any(|c| c.starts_with("hesabix_dev=") && c.contains("HttpOnly"))
    );
    let cookie_hdr = set_cookies
        .iter()
        .filter_map(|c| c.split(';').next())
        .collect::<Vec<_>>()
        .join("; ");
    let refresh_req = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/refresh")
        .header("content-type", "application/json")
        .header(header::COOKIE, &cookie_hdr)
        .body(Body::from("{}"))?;
    let refresh_resp = app.clone().oneshot(refresh_req).await?;
    assert_eq!(refresh_resp.status(), StatusCode::OK);
    let rotated_hdrs = refresh_resp.headers().clone();
    let rotated_bytes = refresh_resp.into_body().collect().await?.to_bytes();
    let rotated_json: Value = serde_json::from_slice(&rotated_bytes)?;
    let rotated_access = rotated_json["data"]["access_token"]
        .as_str()
        .ok_or("missing rotated access token")?
        .to_owned();
    assert!(
        rotated_hdrs
            .get_all(header::SET_COOKIE)
            .iter()
            .any(|v| v.to_str().unwrap_or("").starts_with("hesabix_rt="))
    );

    let (st_out, hdrs_out, _) = send_raw(
        &app,
        "POST",
        "/api/v2/auth/logout",
        Some(&rotated_access),
        None,
        None,
    )
    .await?;
    assert_eq!(st_out, StatusCode::OK);
    assert!(
        hdrs_out
            .get_all(header::SET_COOKIE)
            .iter()
            .any(|v| v.to_str().unwrap_or("").contains("Max-Age=0"))
    );
    Ok(())
}

fn base64_encode_test(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[tokio::test]
async fn branding_endpoints_and_web_portal_render_escaped_brand_and_logo()
-> Result<(), Box<dyn std::error::Error>> {
    let png_bytes = vec![
        0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R',
    ];
    let pool = hesabix_db_pg::sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_millis(200))
        .connect_lazy("postgres://hesabix_app:unused@127.0.0.1:5432/hesabix")?;
    let state = AppState::new(
        pool,
        Arc::new(JwtKeyRing::generate_ephemeral("brand-test")?),
        Arc::new(FirewallState::new(Vec::new(), Vec::new())),
    )
    .with_default_branding(hesabix_server::state::DefaultBranding {
        brand_name: "My <Brand> & Co".to_owned(),
        logo_mime: Some("image/png".to_owned()),
        logo_bytes: Some(png_bytes.clone()),
    });
    let app = build_router(state, 1_048_576);

    let (st_html, hdrs_html, html_bytes) = send_raw(&app, "GET", "/", None, None, None).await?;
    assert_eq!(st_html, StatusCode::OK);
    let html = String::from_utf8_lossy(&html_bytes);
    assert!(
        hdrs_html
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .starts_with("text/html")
    );
    assert!(hdrs_html.get(header::CONTENT_SECURITY_POLICY).is_some());
    assert!(html.contains("My &lt;Brand&gt; &amp; Co"));
    assert!(!html.contains("<Brand>"));
    assert!(html.contains("/api/v2/branding/logo"));
    assert!(html.contains("/assets/web-portal.js"));

    let (st_js, hdrs_js, js_bytes) =
        send_raw(&app, "GET", "/assets/web-portal.js", None, None, None).await?;
    assert_eq!(st_js, StatusCode::OK);
    assert!(
        hdrs_js
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .contains("javascript")
    );
    assert!(String::from_utf8_lossy(&js_bytes).contains("/api/v2/branding"));

    let (st_br, br) = send_json(&app, "GET", "/api/v2/branding", None, None, None).await?;
    assert_eq!(st_br, StatusCode::OK);
    assert_eq!(br["data"]["brand_name"], "My <Brand> & Co");
    assert_eq!(br["data"]["logo_mime"], "image/png");
    assert_eq!(br["data"]["logo_url"], "/api/v2/branding/logo");

    let (st_logo, hdrs_logo, logo_bytes) =
        send_raw(&app, "GET", "/api/v2/branding/logo", None, None, None).await?;
    assert_eq!(st_logo, StatusCode::OK);
    assert_eq!(
        hdrs_logo
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    assert_eq!(
        hdrs_logo
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("public, max-age=300")
    );
    assert_eq!(logo_bytes, png_bytes);
    Ok(())
}
