//! End-to-end HTTP integration tests covering auth, accounting, sync protocol,
//! provisional code remapping, idempotency, clock-skew clamping, and cross-tenant isolation.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::NaiveDate;
use hesabix_auth::JwtKeyRing;
use hesabix_auth::firewall::FirewallState;
use hesabix_core::entities::{AccountType, BusinessField, BusinessType, PersonType};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{DeviceId, DocumentId, DocumentLineId, IdempotencyKey, OpId, PersonId};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money};
use hesabix_db_pg::pool::{create_pg_pool, run_migrations};
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx;
use hesabix_proto::accounting::PersonDto;
use hesabix_proto::sync::{
    ConflictReason, OpOutcome, OutboxOpDto, SYNC_PROTOCOL_VERSION, SyncOpKind, SyncPushRequest,
    SyncTier,
};
use hesabix_server::{AppState, build_router};
use http_body_util::BodyExt;
use std::sync::Arc;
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

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    biz: Option<&str>,
    body: Option<serde_json::Value>,
) -> Result<(StatusCode, serde_json::Value), Box<dyn std::error::Error>> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    if let Some(b) = biz {
        builder = builder.header("x-business-id", b);
    }
    let req = if let Some(b) = body {
        builder
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&b)?))?
    } else {
        builder.body(Body::empty())?
    };
    let resp = app.clone().oneshot(req).await?;
    let status = resp.status();
    let bytes = resp.into_body().collect().await?.to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes)?;
    Ok((status, json))
}

#[tokio::test]
async fn end_to_end_auth_sync_idempotency_and_tenant_isolation()
-> Result<(), Box<dyn std::error::Error>> {
    let Some((app, pool)) = setup_app().await? else {
        return Ok(());
    };
    let dev = DeviceId::new_v7();

    // 1. Register User A & User B.
    let (st, reg_a) = send_json(
        &app,
        "POST",
        "/api/v2/auth/register",
        None,
        None,
        Some(serde_json::json!({
            "email": format!("a-{}@example.com", uuid::Uuid::now_v7()),
            "password": "StrongPassword123!",
            "device_id": dev,
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let tok_a = reg_a["data"]["access_token"]
        .as_str()
        .ok_or("no tok_a")?
        .to_owned();
    let uid_a: hesabix_core::ids::UserId =
        serde_json::from_value(reg_a["data"]["user"]["id"].clone())?;

    let (st, reg_b) = send_json(
        &app,
        "POST",
        "/api/v2/auth/register",
        None,
        None,
        Some(serde_json::json!({
            "email": format!("b-{}@example.com", uuid::Uuid::now_v7()),
            "password": "StrongPassword123!",
            "device_id": dev,
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let tok_b = reg_b["data"]["access_token"]
        .as_str()
        .ok_or("no tok_b")?
        .to_owned();

    // 2. Fetch IRR currency & create Business A.
    let (_, cur_resp) = send_json(&app, "GET", "/api/v2/currencies", None, None, None).await?;
    let irr_id = cur_resp["data"][0]["id"]
        .as_str()
        .ok_or("no cur")?
        .to_owned();
    let cur_uuid: hesabix_core::ids::CurrencyId = irr_id.parse()?;

    let (st, biz_resp) = send_json(
        &app,
        "POST",
        "/api/v2/businesses",
        Some(&tok_a),
        None,
        Some(serde_json::json!({
            "name": "Company A",
            "business_type": BusinessType::Company,
            "business_field": BusinessField::Trading,
            "default_currency_id": irr_id,
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let biz_a_str = biz_resp["data"]["id"]
        .as_str()
        .ok_or("no biz_a")?
        .to_owned();
    let biz_a_id: hesabix_core::ids::BusinessId = biz_a_str.parse()?;

    // 3. Cross-tenant isolation: User B MUST receive 403 accessing Business A!
    let (st_x, _) = send_json(
        &app,
        "GET",
        "/api/v2/accounts",
        Some(&tok_b),
        Some(&biz_a_str),
        None,
    )
    .await?;
    assert_eq!(st_x, StatusCode::FORBIDDEN);

    // 4. Create fiscal year + 2 accounts inside Business A.
    let (st, fy_resp) = send_json(
        &app,
        "POST",
        "/api/v2/fiscal-years",
        Some(&tok_a),
        Some(&biz_a_str),
        Some(serde_json::json!({
            "title": "1405",
            "start_date": "2026-03-21",
            "end_date": "2027-03-20",
        })),
    )
    .await?;
    assert_eq!(st, StatusCode::CREATED);
    let fy_id: hesabix_core::ids::FiscalYearId =
        serde_json::from_value(fy_resp["data"]["id"].clone())?;

    let (_, a1) = send_json(
        &app,
        "POST",
        "/api/v2/accounts",
        Some(&tok_a),
        Some(&biz_a_str),
        Some(serde_json::json!({"code": "10401", "name": "Receivables", "account_type": AccountType::Asset})),
    )
    .await?;
    let (_, a2) = send_json(
        &app,
        "POST",
        "/api/v2/accounts",
        Some(&tok_a),
        Some(&biz_a_str),
        Some(serde_json::json!({"code": "50001", "name": "Revenue", "account_type": AccountType::Revenue})),
    )
    .await?;
    let acc_ar: hesabix_core::ids::AccountId = serde_json::from_value(a1["data"]["id"].clone())?;
    let acc_rev: hesabix_core::ids::AccountId = serde_json::from_value(a2["data"]["id"].clone())?;

    // 5. Offline sync push: Person + balanced Invoice with provisional code & far-future HLC!
    let person_id = PersonId::new_v7();
    let doc_id = DocumentId::new_v7();
    let p_op_id = OpId::new_v7();
    let p_idem = IdempotencyKey::new_v7();
    let d_op_id = OpId::new_v7();
    let d_idem = IdempotencyKey::new_v7();
    let far_future_hlc = Hlc::new(9_000_000_000_000, 0, 1);

    let person_dto = PersonDto {
        id: person_id,
        person_group_id: None,
        code: "OFFP-1".to_owned(),
        alias_name: "مشتری آفلاین".to_owned(),
        person_types: vec![PersonType::Customer],
        phone: None,
        email: None,
        address: None,
        national_id: None,
        version: 1,
    };
    let doc = JournalDocument {
        id: doc_id,
        business_id: biz_a_id,
        fiscal_year_id: fy_id,
        currency_id: cur_uuid,
        created_by_user_id: uid_a,
        code: None,
        provisional_code: Some("OFF-DEV1-000001".to_owned()),
        document_date: NaiveDate::from_ymd_opt(2026, 12, 18).ok_or("bad date")?,
        registered_at: chrono::Utc::now(),
        document_type: DocumentType::InvoiceSales,
        status: DocumentStatus::Posted,
        is_proforma: false,
        project_id: None,
        description: Some("offline sale".to_owned()),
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
                debit: Money::parse_localized("50000")?,
                credit: Money::ZERO,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::parse_localized("50000")?,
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
                credit: Money::parse_localized("50000")?,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::parse_localized("50000")?,
                description: None,
            },
        ],
    };

    let push_req = SyncPushRequest {
        protocol_version: SYNC_PROTOCOL_VERSION,
        device_id: dev,
        ops: vec![
            OutboxOpDto {
                op_id: p_op_id,
                idempotency_key: p_idem,
                entity_type: "person".to_owned(),
                entity_id: person_id.as_uuid(),
                op_kind: SyncOpKind::Create,
                tier: SyncTier::MasterMerge,
                base_version: 0,
                hlc: far_future_hlc,
                depends_on_op_id: None,
                provisional_code: None,
                payload_json: serde_json::to_value(&person_dto)?,
            },
            OutboxOpDto {
                op_id: d_op_id,
                idempotency_key: d_idem,
                entity_type: "invoice".to_owned(),
                entity_id: doc_id.as_uuid(),
                op_kind: SyncOpKind::Post,
                tier: SyncTier::AppendOnlyFinancial,
                base_version: 0,
                hlc: far_future_hlc,
                depends_on_op_id: Some(p_op_id),
                provisional_code: Some("OFF-DEV1-000001".to_owned()),
                payload_json: serde_json::to_value(&doc)?,
            },
        ],
    };

    let (st, push1) = send_json(
        &app,
        "POST",
        "/api/v2/sync/push",
        Some(&tok_a),
        Some(&biz_a_str),
        Some(serde_json::to_value(&push_req)?),
    )
    .await?;
    assert_eq!(st, StatusCode::OK);
    let outcomes1: Vec<OpOutcome> = serde_json::from_value(push1["data"]["outcomes"].clone())?;
    assert!(matches!(outcomes1[0], OpOutcome::Acked { .. }));
    let canonical = match &outcomes1[1] {
        OpOutcome::Acked {
            canonical_code: Some(c),
            ..
        } => c.clone(),
        other => {
            return Err(
                format!("expected acked invoice with canonical code, got {other:?}").into(),
            );
        }
    };
    assert!(
        canonical.starts_with("INV-14050927-"),
        "unexpected canonical code: {canonical}"
    );

    // 6. Retry exact same batch -> MUST return Duplicate with zero double posting!
    let (st, push2) = send_json(
        &app,
        "POST",
        "/api/v2/sync/push",
        Some(&tok_a),
        Some(&biz_a_str),
        Some(serde_json::to_value(&push_req)?),
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "push2 failed: {push2}");
    let outcomes2: Vec<OpOutcome> = serde_json::from_value(push2["data"]["outcomes"].clone())?;
    assert!(matches!(outcomes2[0], OpOutcome::Duplicate { .. }));
    assert!(matches!(outcomes2[1], OpOutcome::Duplicate { .. }));

    // 7. Verify provisional code mapping stayed searchable on server!
    let mut tx = hesabix_db_pg::TenantTx::begin(&pool, biz_a_id).await?;
    let found = repos::find_document_code_by_provisional(&mut tx, "OFF-DEV1-000001").await?;
    assert_eq!(found, Some((doc_id, canonical)));
    tx.commit().await?;

    // 8. Unique code collision quarantined cleanly into Conflict Review Queue!
    let dup_person = OutboxOpDto {
        op_id: OpId::new_v7(),
        idempotency_key: IdempotencyKey::new_v7(),
        entity_type: "person".to_owned(),
        entity_id: PersonId::new_v7().as_uuid(),
        op_kind: SyncOpKind::Create,
        tier: SyncTier::MasterMerge,
        base_version: 0,
        hlc: Hlc::new(1_700_000_000_000, 1, 2),
        depends_on_op_id: None,
        provisional_code: None,
        payload_json: serde_json::to_value(&PersonDto {
            code: "OFFP-1".to_owned(),
            ..person_dto
        })?,
    };
    let (st, col_resp) = send_json(
        &app,
        "POST",
        "/api/v2/sync/push",
        Some(&tok_a),
        Some(&biz_a_str),
        Some(serde_json::to_value(SyncPushRequest {
            protocol_version: SYNC_PROTOCOL_VERSION,
            device_id: dev,
            ops: vec![dup_person],
        })?),
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "col_resp failed: {col_resp}");
    let col_outcomes: Vec<OpOutcome> =
        serde_json::from_value(col_resp["data"]["outcomes"].clone())?;
    assert!(matches!(
        col_outcomes[0],
        OpOutcome::Conflicted {
            reason: ConflictReason::UniqueKeyCollision,
            ..
        }
    ));

    // 9. Pull events & verify trial balance sums to zero!
    let (st, pull) = send_json(
        &app,
        "GET",
        "/api/v2/sync/pull?after_seq=0&limit=50",
        Some(&tok_a),
        Some(&biz_a_str),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "pull failed: {pull}");
    assert!(
        pull["data"]["events"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0)
            >= 2
    );
    let (st, tb) = send_json(
        &app,
        "GET",
        "/api/v2/reports/trial-balance",
        Some(&tok_a),
        Some(&biz_a_str),
        None,
    )
    .await?;
    assert_eq!(st, StatusCode::OK, "tb failed: {tb}");
    let rows: Vec<hesabix_proto::accounting::TrialBalanceRowDto> =
        serde_json::from_value(tb["data"].clone())?;
    let net_sum: rust_decimal::Decimal = rows.iter().map(|r| r.net_balance_base.value()).sum();
    assert_eq!(net_sum, rust_decimal::Decimal::ZERO);

    // 10. Plugin registry returns all 16 compiled Wave 3-6 manifests.
    let (st, plugins) = send_json(&app, "GET", "/api/v2/plugins", None, None, None).await?;
    assert_eq!(st, StatusCode::OK, "plugins failed: {plugins}");
    assert_eq!(plugins["data"].as_array().map(Vec::len), Some(16));

    Ok(())
}
