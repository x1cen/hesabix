//! Real PostgreSQL 16 integration tests for refresh-token reuse revocation,
//! MCP tenant pinning, expired membership, and soft-deleted businesses.

use chrono::{Duration, Utc};
use hesabix_auth::api_key::{create_api_key, verify_api_key};
use hesabix_auth::error::AuthError;
use hesabix_auth::password::{hash_password, verify_password};
use hesabix_auth::session::{create_session, rotate_session};
use hesabix_auth::tenant::{AuthPrincipal, resolve_tenant_context};
use hesabix_core::entities::{BusinessField, BusinessType, InventoryNegativePolicy};
use hesabix_core::ids::{DeviceId, UserId};
use hesabix_core::rbac::{PermissionFlag, PermissionSet};
use hesabix_db_pg::pool::{create_pg_pool, run_migrations};
use hesabix_db_pg::{TenantTx, repos, sqlx};
use secrecy::SecretString;

async fn setup_pool() -> Result<Option<(sqlx::PgPool, sqlx::PgPool)>, Box<dyn std::error::Error>> {
    let owner_url = match std::env::var("TEST_OWNER_DATABASE_URL") {
        Ok(u) => u,
        Err(_) => return Ok(None),
    };
    let owner_pool = create_pg_pool(&owner_url, 4).await?;
    run_migrations(&owner_pool).await?;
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
    let app_pool = create_pg_pool(&app_url, 6).await?;
    Ok(Some((owner_pool, app_pool)))
}

#[tokio::test]
async fn refresh_reuse_revokes_family_and_mcp_key_stays_pinned()
-> Result<(), Box<dyn std::error::Error>> {
    let Some((owner_pool, app_pool)) = setup_pool().await? else {
        return Ok(());
    };
    repos::seed_default_currencies(&owner_pool).await?;
    let cur = repos::list_currencies(&owner_pool).await?;
    let irr = cur[0].id;

    let pw = SecretString::from("S3cure-Test-Pw!");
    let hash = hash_password(&pw)?;
    assert!(verify_password(&pw, &hash)?);

    let owner = repos::create_user(
        &app_pool,
        UserId::new_v7(),
        Some(&format!("o-{}@example.com", UserId::new_v7())),
        None,
        Some("Owner"),
        None,
        &hash,
    )
    .await?;
    let member = repos::create_user(
        &app_pool,
        UserId::new_v7(),
        Some(&format!("m-{}@example.com", UserId::new_v7())),
        None,
        Some("Member"),
        None,
        &hash,
    )
    .await?;

    let dev = DeviceId::new_v7();
    let (_fam, rt1) = create_session(&app_pool, owner.id, dev).await?;
    let (_uid, _fam2, rt2) = rotate_session(&app_pool, &rt1, dev).await?;
    // Presenting already-rotated `rt1` MUST detect reuse and revoke the whole family!
    assert!(matches!(
        rotate_session(&app_pool, &rt1, dev).await,
        Err(AuthError::TokenReuseDetected)
    ));
    // Even the newer `rt2` in the same family MUST now fail!
    assert!(rotate_session(&app_pool, &rt2, dev).await.is_err());

    let biz_a = repos::create_business(
        &app_pool,
        repos::NewBusiness {
            owner_id: owner.id,
            name: "Auth Biz A",
            business_type: BusinessType::Company,
            business_field: BusinessField::Trading,
            default_currency_id: irr,
            national_id: None,
            economic_id: None,
            negative_policy: InventoryNegativePolicy::Block,
        },
    )
    .await?;
    let biz_b = repos::create_business(
        &app_pool,
        repos::NewBusiness {
            owner_id: owner.id,
            name: "Auth Biz B",
            business_type: BusinessType::Shop,
            business_field: BusinessField::Service,
            default_currency_id: irr,
            national_id: None,
            economic_id: None,
            negative_policy: InventoryNegativePolicy::Block,
        },
    )
    .await?;

    // MCP key pinned to biz_a MUST reject X-Business-ID = biz_b!
    let (_kid, raw_mcp) =
        create_api_key(&app_pool, owner.id, "mcp-a", "mcp", Some(biz_a.id), None).await?;
    let verified = verify_api_key(&app_pool, &raw_mcp).await?;
    let mcp_principal = AuthPrincipal {
        user_id: verified.user_id,
        mcp_pinned_business_id: verified.pinned_business_id,
    };
    assert!(matches!(
        resolve_tenant_context(&app_pool, &mcp_principal, Some(biz_b.id), None).await,
        Err(AuthError::McpTenantMismatch)
    ));
    let ctx_ok = resolve_tenant_context(
        &app_pool,
        &mcp_principal,
        None,
        Some(PermissionFlag::ReadAccounting),
    )
    .await?;
    assert_eq!(ctx_ok.business_id, biz_a.id);

    // Expired membership rejected cleanly.
    let mut tx = TenantTx::begin(&app_pool, biz_a.id).await?;
    repos::upsert_member_permission(
        &mut tx,
        member.id,
        &PermissionSet::from_flags([PermissionFlag::Join, PermissionFlag::ReadAccounting]),
        Some(Utc::now() - Duration::seconds(10)),
    )
    .await?;
    tx.commit().await?;
    let member_p = AuthPrincipal {
        user_id: member.id,
        mcp_pinned_business_id: None,
    };
    assert!(matches!(
        resolve_tenant_context(&app_pool, &member_p, Some(biz_a.id), None).await,
        Err(AuthError::Forbidden(_))
    ));

    // Soft-deleted business rejected even for owner!
    sqlx::query("UPDATE businesses SET deleted_at = NOW() WHERE id = $1")
        .bind(biz_b.id.as_uuid())
        .execute(&owner_pool)
        .await?;
    let owner_p = AuthPrincipal {
        user_id: owner.id,
        mcp_pinned_business_id: None,
    };
    assert!(matches!(
        resolve_tenant_context(&app_pool, &owner_p, Some(biz_b.id), None).await,
        Err(AuthError::BusinessUnavailable)
    ));

    Ok(())
}
