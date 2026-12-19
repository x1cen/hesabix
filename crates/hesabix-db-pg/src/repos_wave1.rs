//! PostgreSQL repositories for all 18 Wave-1 completion routers (`0010_wave1_complete.sql`).

use crate::error::DbError;
use crate::numbering::get_setting_or_default;
use crate::repos::insert_posted_document;
use crate::sqlx;
use crate::sqlx::{PgPool, Row};
use crate::sync_changelog::append_event;
use crate::tenant_tx::TenantTx;
use chrono::{DateTime, Duration, Months, NaiveDate, Utc};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{
    AccountId, BankAccountId, BusinessId, CategoryId, CurrencyId, DeviceId, DocumentId,
    DocumentLineId, FiscalYearId, PersonGroupId, ProductId, ProjectId, UserId, WarehouseId,
};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money, Quantity};
use hesabix_core::rbac::PermissionFlag;
use hesabix_proto::extended::{
    ActivityLogDto, BusinessInviteDto, BusinessMemberDto, CatalogSpecFieldDto, CodeReservationDto,
    FrequentDescriptionDto, GoodsAdjustmentDto, LoanDetailDto, LoanFacilityDto, LoanInstallmentDto,
    PriceListDto, PriceListItemDto, ProductAttributeDto, ProductBundleItemDto, ProductInstanceDto,
    ProductVariantDto, ProfileBusinessSummaryDto, ProfileDashboardDto, ProjectDto,
    ProjectSummaryDto, ReportTemplateDto, ResolvedPriceDto, TablePresetDto, WarehouseLocationDto,
};
use hesabix_proto::sync::SyncOpKind;
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

fn map_write_err(entity: &str, e: sqlx::Error) -> DbError {
    if DbError::is_unique_violation(&e) {
        DbError::Conflict(format!("{entity} unique constraint conflict"))
    } else if DbError::is_fk_violation(&e) {
        DbError::InvalidQuery(format!(
            "{entity} references missing or cross-tenant record"
        ))
    } else {
        DbError::Sqlx(e)
    }
}

fn parse_perms(val: Value) -> Vec<PermissionFlag> {
    serde_json::from_value(val).unwrap_or_default()
}

/// Inserts an immutable tenant audit/activity log entry.
pub async fn record_audit_log(
    tx: &mut TenantTx<'_>,
    user_id: Option<UserId>,
    event_type: &str,
    entity_type: Option<&str>,
    entity_id: Option<Uuid>,
    details: &Value,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO audit_logs (id, business_id, user_id, event_type, entity_type, entity_id, details)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(Uuid::now_v7())
    .bind(tx.business_id().as_uuid())
    .bind(user_id.map(|u| u.as_uuid()))
    .bind(event_type)
    .bind(entity_type)
    .bind(entity_id)
    .bind(details)
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Lists tenant activity/audit timeline entries newest-first.
pub async fn list_activity_logs(
    tx: &mut TenantTx<'_>,
    event_type: Option<&str>,
    entity_type: Option<&str>,
    limit: i64,
) -> Result<Vec<ActivityLogDto>, DbError> {
    let lim = limit.clamp(1, 200);
    let rows = sqlx::query(
        "SELECT id, user_id, event_type, entity_type, entity_id, details, created_at
         FROM audit_logs
         WHERE business_id = $1
           AND ($2::text IS NULL OR event_type = $2)
           AND ($3::text IS NULL OR entity_type = $3)
         ORDER BY created_at DESC
         LIMIT $4",
    )
    .bind(tx.business_id().as_uuid())
    .bind(event_type)
    .bind(entity_type)
    .bind(lim)
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let uid: Option<Uuid> = r.try_get("user_id")?;
            Ok(ActivityLogDto {
                id: r.try_get("id")?,
                user_id: uid.map(UserId::from_uuid),
                event_type: r.try_get("event_type")?,
                entity_type: r.try_get("entity_type")?,
                entity_id: r.try_get("entity_id")?,
                details: r.try_get("details")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 1. Table Presets
// ---------------------------------------------------------------------------

/// Lists saved UI table presets for the given user inside the active business.
pub async fn list_table_presets(
    tx: &mut TenantTx<'_>,
    user_id: UserId,
) -> Result<Vec<TablePresetDto>, DbError> {
    let rows = sqlx::query(
        "SELECT table_key, settings_json, updated_at
         FROM business_data_table_settings
         WHERE business_id = $1 AND user_id = $2
         ORDER BY table_key ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(user_id.as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(TablePresetDto {
                table_key: r.try_get("table_key")?,
                settings_json: r.try_get("settings_json")?,
                updated_at: r.try_get("updated_at")?,
            })
        })
        .collect()
}

/// Inserts or updates a user's table preset and emits a sync changelog event.
pub async fn upsert_table_preset(
    tx: &mut TenantTx<'_>,
    user_id: UserId,
    table_key: &str,
    settings_json: &Value,
    hlc: Hlc,
) -> Result<TablePresetDto, DbError> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO business_data_table_settings (business_id, user_id, table_key, settings_json, updated_at)
         VALUES ($1,$2,$3,$4,$5)
         ON CONFLICT (business_id, user_id, table_key)
         DO UPDATE SET settings_json = EXCLUDED.settings_json, updated_at = EXCLUDED.updated_at",
    )
    .bind(tx.business_id().as_uuid())
    .bind(user_id.as_uuid())
    .bind(table_key.trim())
    .bind(settings_json)
    .bind(now)
    .execute(tx.conn())
    .await?;
    let dto = TablePresetDto {
        table_key: table_key.trim().to_owned(),
        settings_json: settings_json.clone(),
        updated_at: now,
    };
    let payload = serde_json::to_value(&dto)?;
    let _ = append_event(
        tx,
        "table_setting",
        Uuid::now_v7(),
        SyncOpKind::UpdateFields,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok(dto)
}

// ---------------------------------------------------------------------------
// 2. Profile Dashboard (cross-business safe aggregates)
// ---------------------------------------------------------------------------

/// Builds cross-business hub aggregates for `user_id` without bypassing tenant RLS.
pub async fn profile_dashboard(
    pool: &PgPool,
    user_id: UserId,
) -> Result<ProfileDashboardDto, DbError> {
    let active_api_keys: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM api_keys
         WHERE user_id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > NOW())",
    )
    .bind(user_id.as_uuid())
    .fetch_one(pool)
    .await?;

    let biz_rows = sqlx::query(
        "SELECT b.id, b.name, bp.permissions
         FROM businesses b
         JOIN business_permissions bp ON bp.business_id = b.id AND bp.user_id = $1
         WHERE b.deleted_at IS NULL
           AND (bp.membership_expires_at IS NULL OR bp.membership_expires_at > NOW())
         ORDER BY b.created_at DESC",
    )
    .bind(user_id.as_uuid())
    .fetch_all(pool)
    .await?;

    let user_row = sqlx::query("SELECT email, mobile FROM users WHERE id = $1")
        .bind(user_id.as_uuid())
        .fetch_optional(pool)
        .await?;
    let mut identifiers: Vec<String> = Vec::new();
    if let Some(u) = user_row {
        if let Ok(Some(e)) = u.try_get::<Option<String>, _>("email") {
            identifiers.push(e.to_ascii_lowercase());
        }
        if let Ok(Some(m)) = u.try_get::<Option<String>, _>("mobile") {
            identifiers.push(m);
        }
    }

    let mut businesses = Vec::with_capacity(biz_rows.len());
    let mut total_open_conflicts = 0i64;
    let mut pending_invites = 0i64;

    for row in biz_rows {
        let biz_id = BusinessId::from_uuid(row.try_get("id")?);
        let name: String = row.try_get("name")?;
        let perms = parse_perms(row.try_get("permissions")?);
        let mut tx = TenantTx::begin(pool, biz_id).await?;
        let doc_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM documents WHERE business_id = $1 AND status = 'posted'",
        )
        .bind(biz_id.as_uuid())
        .fetch_one(tx.conn())
        .await?;
        let open_conflicts: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sync_conflicts WHERE business_id = $1 AND resolved_at IS NULL",
        )
        .bind(biz_id.as_uuid())
        .fetch_one(tx.conn())
        .await?;
        let last_sync_at: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT MAX(last_sync_at) FROM sync_clients WHERE business_id = $1 AND user_id = $2",
        )
        .bind(biz_id.as_uuid())
        .bind(user_id.as_uuid())
        .fetch_optional(tx.conn())
        .await?
        .flatten();
        if !identifiers.is_empty() {
            let inv_cnt: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM business_invitations
                 WHERE business_id = $1 AND accepted_at IS NULL AND expires_at > NOW()
                   AND LOWER(invitee_identifier) = ANY($2)",
            )
            .bind(biz_id.as_uuid())
            .bind(&identifiers)
            .fetch_one(tx.conn())
            .await?;
            pending_invites = pending_invites.saturating_add(inv_cnt);
        }
        tx.commit().await?;
        total_open_conflicts = total_open_conflicts.saturating_add(open_conflicts);
        businesses.push(ProfileBusinessSummaryDto {
            business_id: biz_id,
            name,
            permission_count: perms.len(),
            document_count: doc_count,
            open_conflicts,
            last_sync_at,
        });
    }

    Ok(ProfileDashboardDto {
        user_id,
        business_count: businesses.len(),
        total_open_conflicts,
        active_api_keys,
        pending_invites,
        businesses,
    })
}

// ---------------------------------------------------------------------------
// 3. Business Members & SHA-256 Invitations
// ---------------------------------------------------------------------------

/// Lists all members of the active business with RBAC flags.
pub async fn list_business_members(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<BusinessMemberDto>, DbError> {
    let rows = sqlx::query(
        "SELECT bp.user_id, u.email, u.mobile, u.first_name, u.last_name,
                (b.owner_id = bp.user_id) AS is_owner, bp.permissions, bp.membership_expires_at
         FROM business_permissions bp
         JOIN users u ON u.id = bp.user_id
         JOIN businesses b ON b.id = bp.business_id
         WHERE bp.business_id = $1
         ORDER BY is_owner DESC, bp.created_at ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(BusinessMemberDto {
                user_id: UserId::from_uuid(r.try_get("user_id")?),
                email: r.try_get("email")?,
                mobile: r.try_get("mobile")?,
                first_name: r.try_get("first_name")?,
                last_name: r.try_get("last_name")?,
                is_owner: r.try_get("is_owner")?,
                permissions: parse_perms(r.try_get("permissions")?),
                membership_expires_at: r.try_get("membership_expires_at")?,
            })
        })
        .collect()
}

/// Removes a non-owner member from the active business.
pub async fn remove_business_member(
    tx: &mut TenantTx<'_>,
    target_user_id: UserId,
) -> Result<bool, DbError> {
    let owner_id: Uuid = sqlx::query_scalar("SELECT owner_id FROM businesses WHERE id = $1")
        .bind(tx.business_id().as_uuid())
        .fetch_one(tx.conn())
        .await?;
    if owner_id == target_user_id.as_uuid() {
        return Err(DbError::Conflict(
            "cannot remove business owner membership".to_owned(),
        ));
    }
    let res =
        sqlx::query("DELETE FROM business_permissions WHERE business_id = $1 AND user_id = $2")
            .bind(tx.business_id().as_uuid())
            .bind(target_user_id.as_uuid())
            .execute(tx.conn())
            .await?;
    Ok(res.rows_affected() > 0)
}

/// Inserts a hashed invitation record (never persists raw token).
pub async fn create_business_invite(
    tx: &mut TenantTx<'_>,
    id: Uuid,
    invitee_identifier: &str,
    token_sha256: &str,
    permissions: &[PermissionFlag],
    invited_by: UserId,
    expires_at: DateTime<Utc>,
) -> Result<BusinessInviteDto, DbError> {
    let perms_json = serde_json::to_value(permissions)?;
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO business_invitations (
            id, business_id, invitee_identifier, token_sha256, permissions,
            invited_by_user_id, expires_at, created_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(invitee_identifier.trim())
    .bind(token_sha256)
    .bind(&perms_json)
    .bind(invited_by.as_uuid())
    .bind(expires_at)
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("business_invitation", e))?;
    Ok(BusinessInviteDto {
        id,
        invitee_identifier: invitee_identifier.trim().to_owned(),
        permissions: permissions.to_vec(),
        expires_at,
        accepted_at: None,
        created_at: now,
    })
}

/// Lists invitations in the active business.
pub async fn list_business_invites(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<BusinessInviteDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, invitee_identifier, permissions, expires_at, accepted_at, created_at
         FROM business_invitations
         WHERE business_id = $1
         ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(BusinessInviteDto {
                id: r.try_get("id")?,
                invitee_identifier: r.try_get("invitee_identifier")?,
                permissions: parse_perms(r.try_get("permissions")?),
                expires_at: r.try_get("expires_at")?,
                accepted_at: r.try_get("accepted_at")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

/// Revokes (deletes) an unaccepted invitation inside the active business.
pub async fn delete_business_invite(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query(
        "DELETE FROM business_invitations WHERE business_id = $1 AND id = $2 AND accepted_at IS NULL",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .execute(tx.conn())
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Looks up an invitation across businesses by its SHA-256 token hash.
pub async fn accept_business_invite_by_hash(
    pool: &PgPool,
    token_sha256: &str,
    user_id: UserId,
) -> Result<(BusinessId, Vec<PermissionFlag>), DbError> {
    let row = sqlx::query(
        "SELECT id, business_id, permissions, expires_at, accepted_at
         FROM business_invitations WHERE token_sha256 = $1",
    )
    .bind(token_sha256)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| DbError::NotFound("invitation not found".to_owned()))?;
    let inv_id: Uuid = row.try_get("id")?;
    let biz_id = BusinessId::from_uuid(row.try_get("business_id")?);
    let expires_at: DateTime<Utc> = row.try_get("expires_at")?;
    let accepted_at: Option<DateTime<Utc>> = row.try_get("accepted_at")?;
    if accepted_at.is_some() {
        return Err(DbError::Conflict("invitation already accepted".to_owned()));
    }
    if Utc::now() >= expires_at {
        return Err(DbError::Conflict("invitation expired".to_owned()));
    }
    let perms = parse_perms(row.try_get("permissions")?);
    let perms_json = serde_json::to_value(&perms)?;
    let mut tx = TenantTx::begin(pool, biz_id).await?;
    sqlx::query(
        "UPDATE business_invitations
         SET accepted_at = NOW(), accepted_by_user_id = $3
         WHERE business_id = $1 AND id = $2",
    )
    .bind(biz_id.as_uuid())
    .bind(inv_id)
    .bind(user_id.as_uuid())
    .execute(tx.conn())
    .await?;
    sqlx::query(
        "INSERT INTO business_permissions (business_id, user_id, permissions, updated_at)
         VALUES ($1,$2,$3,NOW())
         ON CONFLICT (business_id, user_id)
         DO UPDATE SET permissions = EXCLUDED.permissions, updated_at = NOW()",
    )
    .bind(biz_id.as_uuid())
    .bind(user_id.as_uuid())
    .bind(&perms_json)
    .execute(tx.conn())
    .await?;
    record_audit_log(
        &mut tx,
        Some(user_id),
        "member.invite_accepted",
        Some("business_invitation"),
        Some(inv_id),
        &serde_json::json!({ "user_id": user_id }),
    )
    .await?;
    tx.commit().await?;
    Ok((biz_id, perms))
}

// ---------------------------------------------------------------------------
// 4. Projects
// ---------------------------------------------------------------------------

/// Lists projects in the active business.
pub async fn list_projects(tx: &mut TenantTx<'_>) -> Result<Vec<ProjectDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, name, is_active, created_at
         FROM projects WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(ProjectDto {
                id: ProjectId::from_uuid(r.try_get("id")?),
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                is_active: r.try_get("is_active")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

/// Creates a project and emits a sync changelog event.
pub async fn create_project(
    tx: &mut TenantTx<'_>,
    id: ProjectId,
    code: &str,
    name: &str,
    hlc: Hlc,
) -> Result<(ProjectDto, i64), DbError> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO projects (id, business_id, code, name, is_active, created_at)
         VALUES ($1,$2,$3,$4,TRUE,$5)",
    )
    .bind(id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("project", e))?;
    let dto = ProjectDto {
        id,
        code: code.trim().to_owned(),
        name: name.trim().to_owned(),
        is_active: true,
        created_at: now,
    };
    let payload = serde_json::to_value(&dto)?;
    let seq = append_event(
        tx,
        "project",
        id.as_uuid(),
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok((dto, seq))
}

/// Updates a project.
pub async fn update_project(
    tx: &mut TenantTx<'_>,
    id: ProjectId,
    code: Option<&str>,
    name: Option<&str>,
    is_active: Option<bool>,
) -> Result<Option<ProjectDto>, DbError> {
    let row = sqlx::query(
        "UPDATE projects
         SET code = COALESCE($3, code),
             name = COALESCE($4, name),
             is_active = COALESCE($5, is_active)
         WHERE business_id = $1 AND id = $2
         RETURNING id, code, name, is_active, created_at",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(code.map(str::trim))
    .bind(name.map(str::trim))
    .bind(is_active)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("project", e))?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(ProjectDto {
        id: ProjectId::from_uuid(r.try_get("id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
        created_at: r.try_get("created_at")?,
    }))
}

/// Deletes a project.
pub async fn delete_project(tx: &mut TenantTx<'_>, id: ProjectId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM projects WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Computes exact base-currency totals across posted documents linked to a project.
pub async fn project_summary(
    tx: &mut TenantTx<'_>,
    id: ProjectId,
) -> Result<Option<ProjectSummaryDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, code, name, is_active, created_at FROM projects WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let project = ProjectDto {
        id: ProjectId::from_uuid(r.try_get("id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
        created_at: r.try_get("created_at")?,
    };
    let agg = sqlx::query(
        "SELECT COUNT(DISTINCT d.id) AS doc_count,
                COALESCE(SUM(dl.debit_base), 0) AS dr,
                COALESCE(SUM(dl.credit_base), 0) AS cr
         FROM documents d
         LEFT JOIN document_lines dl ON dl.business_id = d.business_id AND dl.document_id = d.id
         WHERE d.business_id = $1 AND d.project_id = $2 AND d.status = 'posted'",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_one(tx.conn())
    .await?;
    let dr: Decimal = agg.try_get("dr")?;
    let cr: Decimal = agg.try_get("cr")?;
    Ok(Some(ProjectSummaryDto {
        project,
        document_count: agg.try_get("doc_count")?,
        total_debit_base: Money::from_decimal(dr),
        total_credit_base: Money::from_decimal(cr),
        net_balance_base: Money::from_decimal(dr - cr),
    }))
}

// ---------------------------------------------------------------------------
// 5. Report Templates
// ---------------------------------------------------------------------------

/// Lists report templates inside the active business.
pub async fn list_report_templates(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<ReportTemplateDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, slug, name, template_kind, html_body, is_default, updated_at
         FROM report_templates WHERE business_id = $1 ORDER BY template_kind ASC, slug ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(ReportTemplateDto {
                id: r.try_get("id")?,
                slug: r.try_get("slug")?,
                name: r.try_get("name")?,
                template_kind: r.try_get("template_kind")?,
                html_body: r.try_get("html_body")?,
                is_default: r.try_get("is_default")?,
                updated_at: r.try_get("updated_at")?,
            })
        })
        .collect()
}

/// Fetches a single report template by ID.
pub async fn get_report_template(
    tx: &mut TenantTx<'_>,
    id: Uuid,
) -> Result<Option<ReportTemplateDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, slug, name, template_kind, html_body, is_default, updated_at
         FROM report_templates WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(ReportTemplateDto {
        id: r.try_get("id")?,
        slug: r.try_get("slug")?,
        name: r.try_get("name")?,
        template_kind: r.try_get("template_kind")?,
        html_body: r.try_get("html_body")?,
        is_default: r.try_get("is_default")?,
        updated_at: r.try_get("updated_at")?,
    }))
}

/// Inserts or updates a report template.
pub async fn upsert_report_template(
    tx: &mut TenantTx<'_>,
    id: Uuid,
    slug: &str,
    name: &str,
    template_kind: &str,
    html_body: &str,
    is_default: bool,
) -> Result<ReportTemplateDto, DbError> {
    let now = Utc::now();
    if is_default {
        sqlx::query(
            "UPDATE report_templates SET is_default = FALSE
             WHERE business_id = $1 AND template_kind = $2",
        )
        .bind(tx.business_id().as_uuid())
        .bind(template_kind.trim())
        .execute(tx.conn())
        .await?;
    }
    let row = sqlx::query(
        "INSERT INTO report_templates (id, business_id, slug, name, template_kind, html_body, is_default, updated_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
         ON CONFLICT (business_id, slug)
         DO UPDATE SET name = EXCLUDED.name, template_kind = EXCLUDED.template_kind,
                       html_body = EXCLUDED.html_body, is_default = EXCLUDED.is_default,
                       updated_at = EXCLUDED.updated_at
         RETURNING id, slug, name, template_kind, html_body, is_default, updated_at",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(slug.trim())
    .bind(name.trim())
    .bind(template_kind.trim())
    .bind(html_body)
    .bind(is_default)
    .bind(now)
    .fetch_one(tx.conn())
    .await?;
    Ok(ReportTemplateDto {
        id: row.try_get("id")?,
        slug: row.try_get("slug")?,
        name: row.try_get("name")?,
        template_kind: row.try_get("template_kind")?,
        html_body: row.try_get("html_body")?,
        is_default: row.try_get("is_default")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// Deletes a report template.
pub async fn delete_report_template(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM report_templates WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// 6. Frequent Descriptions
// ---------------------------------------------------------------------------

/// Lists frequent description presets.
pub async fn list_frequent_descriptions(
    tx: &mut TenantTx<'_>,
    scope: Option<&str>,
) -> Result<Vec<FrequentDescriptionDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, scope, label, text, usage_count, created_at
         FROM frequent_descriptions
         WHERE business_id = $1 AND ($2::text IS NULL OR scope = $2 OR scope = 'all')
         ORDER BY usage_count DESC, created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(scope)
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(FrequentDescriptionDto {
                id: r.try_get("id")?,
                scope: r.try_get("scope")?,
                label: r.try_get("label")?,
                text: r.try_get("text")?,
                usage_count: r.try_get("usage_count")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

/// Creates a frequent description preset and appends sync event.
pub async fn create_frequent_description(
    tx: &mut TenantTx<'_>,
    id: Uuid,
    scope: &str,
    label: &str,
    text: &str,
    hlc: Hlc,
) -> Result<(FrequentDescriptionDto, i64), DbError> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO frequent_descriptions (id, business_id, scope, label, text, usage_count, created_at)
         VALUES ($1,$2,$3,$4,$5,0,$6)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(scope.trim())
    .bind(label.trim())
    .bind(text.trim())
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("frequent_description", e))?;
    let dto = FrequentDescriptionDto {
        id,
        scope: scope.trim().to_owned(),
        label: label.trim().to_owned(),
        text: text.trim().to_owned(),
        usage_count: 0,
        created_at: now,
    };
    let payload = serde_json::to_value(&dto)?;
    let seq = append_event(
        tx,
        "frequent_description",
        id,
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok((dto, seq))
}

/// Deletes a frequent description preset.
pub async fn delete_frequent_description(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM frequent_descriptions WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// 7. Document Code Reservations (row-locked atomic range allocation)
// ---------------------------------------------------------------------------

/// Atomically reserves a contiguous sequential code range for an offline device.
pub async fn reserve_document_code_block(
    tx: &mut TenantTx<'_>,
    doc_type: &str,
    ref_date: NaiveDate,
    device_id: DeviceId,
    count: i64,
    expires_at: DateTime<Utc>,
) -> Result<CodeReservationDto, DbError> {
    let biz_id = tx.business_id().as_uuid();
    let batch = count.clamp(1, 500);
    let setting = get_setting_or_default(tx, doc_type).await?;
    let bucket = setting.bucket_key(ref_date)?;
    let initial = i64::try_from(setting.start_number).unwrap_or(1);

    sqlx::query(
        "INSERT INTO document_number_counters (business_id, document_type, bucket_key, next_seq)
         VALUES ($1,$2,$3,$4)
         ON CONFLICT (business_id, document_type, bucket_key) DO NOTHING",
    )
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .bind(initial)
    .execute(tx.conn())
    .await?;

    let start_seq: i64 = sqlx::query_scalar(
        "SELECT next_seq FROM document_number_counters
         WHERE business_id = $1 AND document_type = $2 AND bucket_key = $3
         FOR UPDATE",
    )
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .fetch_one(tx.conn())
    .await?;

    let new_next = start_seq
        .checked_add(batch)
        .ok_or_else(|| DbError::Conflict("document counter exhausted".to_owned()))?;
    let end_seq = new_next - 1;

    sqlx::query(
        "UPDATE document_number_counters SET next_seq = $4
         WHERE business_id = $1 AND document_type = $2 AND bucket_key = $3",
    )
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .bind(new_next)
    .execute(tx.conn())
    .await?;

    let id = Uuid::now_v7();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO document_code_reservations (
            id, business_id, document_type, bucket_key, device_id, start_seq, end_seq,
            used_count, expires_at, created_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,0,$8,$9)",
    )
    .bind(id)
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .bind(device_id.as_uuid())
    .bind(start_seq)
    .bind(end_seq)
    .bind(expires_at)
    .bind(now)
    .execute(tx.conn())
    .await?;

    Ok(CodeReservationDto {
        id,
        document_type: doc_type.to_owned(),
        bucket_key: bucket,
        device_id,
        start_seq,
        end_seq,
        used_count: 0,
        expires_at,
        created_at: now,
    })
}

/// Lists code reservations in the active business.
pub async fn list_code_reservations(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<CodeReservationDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, document_type, bucket_key, device_id, start_seq, end_seq, used_count, expires_at, created_at
         FROM document_code_reservations WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(CodeReservationDto {
                id: r.try_get("id")?,
                document_type: r.try_get("document_type")?,
                bucket_key: r.try_get("bucket_key")?,
                device_id: DeviceId::from_uuid(r.try_get("device_id")?),
                start_seq: r.try_get("start_seq")?,
                end_seq: r.try_get("end_seq")?,
                used_count: r.try_get("used_count")?,
                expires_at: r.try_get("expires_at")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

/// Deletes an unused reservation record.
pub async fn delete_code_reservation(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query(
        "DELETE FROM document_code_reservations WHERE business_id = $1 AND id = $2 AND used_count = 0",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .execute(tx.conn())
    .await?;
    Ok(res.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// 8. Catalog Attributes, Spec Fields, Variants, Bundles, Serials
// ---------------------------------------------------------------------------

/// Lists product attributes.
pub async fn list_product_attributes(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<ProductAttributeDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, name, allowed_values, created_at FROM product_attributes
         WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let av: Value = r.try_get("allowed_values")?;
            Ok(ProductAttributeDto {
                id: r.try_get("id")?,
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                allowed_values: serde_json::from_value(av).unwrap_or_default(),
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

/// Creates a product attribute.
pub async fn create_product_attribute(
    tx: &mut TenantTx<'_>,
    code: &str,
    name: &str,
    allowed_values: &[String],
) -> Result<ProductAttributeDto, DbError> {
    let id = Uuid::now_v7();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO product_attributes (id, business_id, code, name, allowed_values, created_at)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(serde_json::to_value(allowed_values)?)
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("product_attribute", e))?;
    Ok(ProductAttributeDto {
        id,
        code: code.trim().to_owned(),
        name: name.trim().to_owned(),
        allowed_values: allowed_values.to_vec(),
        created_at: now,
    })
}

/// Deletes a product attribute.
pub async fn delete_product_attribute(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM product_attributes WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Lists catalog specification fields.
pub async fn list_spec_fields(tx: &mut TenantTx<'_>) -> Result<Vec<CatalogSpecFieldDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, category_id, field_code, label, data_type, is_required, options
         FROM catalog_spec_fields WHERE business_id = $1 ORDER BY field_code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let cid: Option<Uuid> = r.try_get("category_id")?;
            let opts: Value = r.try_get("options")?;
            Ok(CatalogSpecFieldDto {
                id: r.try_get("id")?,
                category_id: cid.map(CategoryId::from_uuid),
                field_code: r.try_get("field_code")?,
                label: r.try_get("label")?,
                data_type: r.try_get("data_type")?,
                is_required: r.try_get("is_required")?,
                options: serde_json::from_value(opts).unwrap_or_default(),
            })
        })
        .collect()
}

/// Creates a catalog specification field.
pub async fn create_spec_field(
    tx: &mut TenantTx<'_>,
    category_id: Option<CategoryId>,
    field_code: &str,
    label: &str,
    data_type: &str,
    is_required: bool,
    options: &[String],
) -> Result<CatalogSpecFieldDto, DbError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog_spec_fields (id, business_id, category_id, field_code, label, data_type, is_required, options)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(category_id.map(|c| c.as_uuid()))
    .bind(field_code.trim())
    .bind(label.trim())
    .bind(data_type.trim())
    .bind(is_required)
    .bind(serde_json::to_value(options)?)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("catalog_spec_field", e))?;
    Ok(CatalogSpecFieldDto {
        id,
        category_id,
        field_code: field_code.trim().to_owned(),
        label: label.trim().to_owned(),
        data_type: data_type.trim().to_owned(),
        is_required,
        options: options.to_vec(),
    })
}

/// Deletes a catalog spec field.
pub async fn delete_spec_field(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM catalog_spec_fields WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Lists variants for a product.
pub async fn list_product_variants(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
) -> Result<Vec<ProductVariantDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, product_id, sku, barcode, attributes_json, price_override, is_active
         FROM product_variants WHERE business_id = $1 AND product_id = $2 ORDER BY sku ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(product_id.as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let po: Option<Decimal> = r.try_get("price_override")?;
            Ok(ProductVariantDto {
                id: r.try_get("id")?,
                product_id: ProductId::from_uuid(r.try_get("product_id")?),
                sku: r.try_get("sku")?,
                barcode: r.try_get("barcode")?,
                attributes_json: r.try_get("attributes_json")?,
                price_override: po.map(Money::from_decimal),
                is_active: r.try_get("is_active")?,
            })
        })
        .collect()
}

/// Inserts a product variant.
pub async fn create_product_variant(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
    sku: &str,
    barcode: Option<&str>,
    attributes_json: &Value,
    price_override: Option<Money>,
    is_active: bool,
) -> Result<ProductVariantDto, DbError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO product_variants (id, business_id, product_id, sku, barcode, attributes_json, price_override, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(product_id.as_uuid())
    .bind(sku.trim())
    .bind(barcode)
    .bind(attributes_json)
    .bind(price_override.map(Money::value))
    .bind(is_active)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("product_variant", e))?;
    Ok(ProductVariantDto {
        id,
        product_id,
        sku: sku.trim().to_owned(),
        barcode: barcode.map(str::to_owned),
        attributes_json: attributes_json.clone(),
        price_override,
        is_active,
    })
}

/// Deletes a product variant.
pub async fn delete_product_variant(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM product_variants WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Lists bundle items for a parent bundle product.
pub async fn list_product_bundle_items(
    tx: &mut TenantTx<'_>,
    bundle_product_id: ProductId,
) -> Result<Vec<ProductBundleItemDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, bundle_product_id, component_product_id, quantity
         FROM product_bundles WHERE business_id = $1 AND bundle_product_id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(bundle_product_id.as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let q: Decimal = r.try_get("quantity")?;
            Ok(ProductBundleItemDto {
                id: r.try_get("id")?,
                bundle_product_id: ProductId::from_uuid(r.try_get("bundle_product_id")?),
                component_product_id: ProductId::from_uuid(r.try_get("component_product_id")?),
                quantity: Quantity::from_decimal(q),
            })
        })
        .collect()
}

/// Adds a component to a product bundle.
pub async fn add_product_bundle_item(
    tx: &mut TenantTx<'_>,
    bundle_product_id: ProductId,
    component_product_id: ProductId,
    quantity: Quantity,
) -> Result<ProductBundleItemDto, DbError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO product_bundles (id, business_id, bundle_product_id, component_product_id, quantity)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(bundle_product_id.as_uuid())
    .bind(component_product_id.as_uuid())
    .bind(quantity.value())
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("product_bundle", e))?;
    Ok(ProductBundleItemDto {
        id,
        bundle_product_id,
        component_product_id,
        quantity,
    })
}

/// Deletes a bundle component row.
pub async fn delete_product_bundle_item(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM product_bundles WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Lists tracked serial/IMEI instances for a product.
pub async fn list_product_instances(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
) -> Result<Vec<ProductInstanceDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, product_id, warehouse_id, serial_number, status, warranty_until, notes
         FROM product_instances WHERE business_id = $1 AND product_id = $2 ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(product_id.as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let wid: Option<Uuid> = r.try_get("warehouse_id")?;
            Ok(ProductInstanceDto {
                id: r.try_get("id")?,
                product_id: ProductId::from_uuid(r.try_get("product_id")?),
                warehouse_id: wid.map(WarehouseId::from_uuid),
                serial_number: r.try_get("serial_number")?,
                status: r.try_get("status")?,
                warranty_until: r.try_get("warranty_until")?,
                notes: r.try_get("notes")?,
            })
        })
        .collect()
}

/// Inserts a serial/IMEI product instance.
#[allow(clippy::too_many_arguments)]
pub async fn create_product_instance(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
    warehouse_id: Option<WarehouseId>,
    serial_number: &str,
    status: &str,
    warranty_until: Option<NaiveDate>,
    notes: Option<&str>,
) -> Result<ProductInstanceDto, DbError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO product_instances (id, business_id, product_id, warehouse_id, serial_number, status, warranty_until, notes)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(product_id.as_uuid())
    .bind(warehouse_id.map(|w| w.as_uuid()))
    .bind(serial_number.trim())
    .bind(status.trim())
    .bind(warranty_until)
    .bind(notes)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("product_instance", e))?;
    Ok(ProductInstanceDto {
        id,
        product_id,
        warehouse_id,
        serial_number: serial_number.trim().to_owned(),
        status: status.trim().to_owned(),
        warranty_until,
        notes: notes.map(str::to_owned),
    })
}

/// Updates a serial instance status/notes.
pub async fn update_product_instance(
    tx: &mut TenantTx<'_>,
    id: Uuid,
    warehouse_id: Option<WarehouseId>,
    status: Option<&str>,
    warranty_until: Option<NaiveDate>,
    notes: Option<&str>,
) -> Result<Option<ProductInstanceDto>, DbError> {
    let row = sqlx::query(
        "UPDATE product_instances
         SET warehouse_id = COALESCE($3, warehouse_id),
             status = COALESCE($4, status),
             warranty_until = COALESCE($5, warranty_until),
             notes = COALESCE($6, notes)
         WHERE business_id = $1 AND id = $2
         RETURNING id, product_id, warehouse_id, serial_number, status, warranty_until, notes",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .bind(warehouse_id.map(|w| w.as_uuid()))
    .bind(status)
    .bind(warranty_until)
    .bind(notes)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("product_instance", e))?;
    let Some(r) = row else { return Ok(None) };
    let wid: Option<Uuid> = r.try_get("warehouse_id")?;
    Ok(Some(ProductInstanceDto {
        id: r.try_get("id")?,
        product_id: ProductId::from_uuid(r.try_get("product_id")?),
        warehouse_id: wid.map(WarehouseId::from_uuid),
        serial_number: r.try_get("serial_number")?,
        status: r.try_get("status")?,
        warranty_until: r.try_get("warranty_until")?,
        notes: r.try_get("notes")?,
    }))
}

// ---------------------------------------------------------------------------
// 9. Warehouse Locations
// ---------------------------------------------------------------------------

/// Lists bin/rack locations inside a warehouse.
pub async fn list_warehouse_locations(
    tx: &mut TenantTx<'_>,
    warehouse_id: WarehouseId,
) -> Result<Vec<WarehouseLocationDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, warehouse_id, code, name, is_active
         FROM warehouse_locations WHERE business_id = $1 AND warehouse_id = $2 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(warehouse_id.as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(WarehouseLocationDto {
                id: r.try_get("id")?,
                warehouse_id: WarehouseId::from_uuid(r.try_get("warehouse_id")?),
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                is_active: r.try_get("is_active")?,
            })
        })
        .collect()
}

/// Creates a warehouse bin/location and appends a sync changelog event.
pub async fn create_warehouse_location(
    tx: &mut TenantTx<'_>,
    id: Uuid,
    warehouse_id: WarehouseId,
    code: &str,
    name: &str,
    hlc: Hlc,
) -> Result<(WarehouseLocationDto, i64), DbError> {
    sqlx::query(
        "INSERT INTO warehouse_locations (id, business_id, warehouse_id, code, name, is_active)
         VALUES ($1,$2,$3,$4,$5,TRUE)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(warehouse_id.as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("warehouse_location", e))?;
    let dto = WarehouseLocationDto {
        id,
        warehouse_id,
        code: code.trim().to_owned(),
        name: name.trim().to_owned(),
        is_active: true,
    };
    let payload = serde_json::to_value(&dto)?;
    let seq = append_event(
        tx,
        "warehouse_location",
        id,
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok((dto, seq))
}

/// Deletes a warehouse location.
pub async fn delete_warehouse_location(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM warehouse_locations WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// 10. Price Lists & Tiered Resolution
// ---------------------------------------------------------------------------

/// Lists price lists in the active business.
pub async fn list_price_lists(tx: &mut TenantTx<'_>) -> Result<Vec<PriceListDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, name, person_group_id, valid_from, valid_until, is_active
         FROM price_lists WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let pg: Option<Uuid> = r.try_get("person_group_id")?;
            Ok(PriceListDto {
                id: r.try_get("id")?,
                code: r.try_get("code")?,
                name: r.try_get("name")?,
                person_group_id: pg.map(PersonGroupId::from_uuid),
                valid_from: r.try_get("valid_from")?,
                valid_until: r.try_get("valid_until")?,
                is_active: r.try_get("is_active")?,
            })
        })
        .collect()
}

/// Creates a price list and emits a sync changelog event.
#[allow(clippy::too_many_arguments)]
pub async fn create_price_list(
    tx: &mut TenantTx<'_>,
    id: Uuid,
    code: &str,
    name: &str,
    person_group_id: Option<PersonGroupId>,
    valid_from: Option<NaiveDate>,
    valid_until: Option<NaiveDate>,
    hlc: Hlc,
) -> Result<(PriceListDto, i64), DbError> {
    sqlx::query(
        "INSERT INTO price_lists (id, business_id, code, name, person_group_id, valid_from, valid_until, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,TRUE)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(person_group_id.map(|g| g.as_uuid()))
    .bind(valid_from)
    .bind(valid_until)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("price_list", e))?;
    let dto = PriceListDto {
        id,
        code: code.trim().to_owned(),
        name: name.trim().to_owned(),
        person_group_id,
        valid_from,
        valid_until,
        is_active: true,
    };
    let payload = serde_json::to_value(&dto)?;
    let seq = append_event(tx, "price_list", id, SyncOpKind::Create, 1, hlc, &payload).await?;
    Ok((dto, seq))
}

/// Replaces all tiered items in a price list atomically.
pub async fn set_price_list_items(
    tx: &mut TenantTx<'_>,
    price_list_id: Uuid,
    items: &[PriceListItemDto],
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM price_list_items WHERE business_id = $1 AND price_list_id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(price_list_id)
        .execute(tx.conn())
        .await?;
    for item in items {
        sqlx::query(
            "INSERT INTO price_list_items (business_id, price_list_id, product_id, min_qty, unit_price)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(tx.business_id().as_uuid())
        .bind(price_list_id)
        .bind(item.product_id.as_uuid())
        .bind(item.min_qty.value())
        .bind(item.unit_price.value())
        .execute(tx.conn())
        .await
        .map_err(|e| map_write_err("price_list_item", e))?;
    }
    Ok(())
}

/// Lists items of a price list.
pub async fn list_price_list_items(
    tx: &mut TenantTx<'_>,
    price_list_id: Uuid,
) -> Result<Vec<PriceListItemDto>, DbError> {
    let rows = sqlx::query(
        "SELECT product_id, min_qty, unit_price FROM price_list_items
         WHERE business_id = $1 AND price_list_id = $2 ORDER BY product_id, min_qty ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(price_list_id)
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(PriceListItemDto {
                product_id: ProductId::from_uuid(r.try_get("product_id")?),
                min_qty: Quantity::from_decimal(r.try_get("min_qty")?),
                unit_price: Money::from_decimal(r.try_get("unit_price")?),
            })
        })
        .collect()
}

/// Resolves the best active price for `(product_id, qty, on_date, person_group_id)`.
pub async fn resolve_price(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
    qty: Quantity,
    on_date: NaiveDate,
    person_group_id: Option<PersonGroupId>,
) -> Result<ResolvedPriceDto, DbError> {
    let matched = sqlx::query(
        "SELECT pl.id AS list_id, pli.unit_price
         FROM price_list_items pli
         JOIN price_lists pl ON pl.business_id = pli.business_id AND pl.id = pli.price_list_id
         WHERE pli.business_id = $1
           AND pli.product_id = $2
           AND pli.min_qty <= $3
           AND pl.is_active = TRUE
           AND (pl.valid_from IS NULL OR pl.valid_from <= $4)
           AND (pl.valid_until IS NULL OR pl.valid_until >= $4)
           AND ($5::uuid IS NULL OR pl.person_group_id = $5 OR pl.person_group_id IS NULL)
         ORDER BY (pl.person_group_id IS NOT NULL) DESC, pli.min_qty DESC
         LIMIT 1",
    )
    .bind(tx.business_id().as_uuid())
    .bind(product_id.as_uuid())
    .bind(qty.value())
    .bind(on_date)
    .bind(person_group_id.map(|g| g.as_uuid()))
    .fetch_optional(tx.conn())
    .await?;
    if let Some(r) = matched {
        return Ok(ResolvedPriceDto {
            product_id,
            price_list_id: Some(r.try_get("list_id")?),
            unit_price: Money::from_decimal(r.try_get("unit_price")?),
            source: "price_list".to_owned(),
        });
    }
    let fallback: Option<Decimal> =
        sqlx::query_scalar("SELECT sale_price FROM products WHERE business_id = $1 AND id = $2")
            .bind(tx.business_id().as_uuid())
            .bind(product_id.as_uuid())
            .fetch_optional(tx.conn())
            .await?;
    let price = fallback.ok_or_else(|| DbError::NotFound("product not found".to_owned()))?;
    Ok(ResolvedPriceDto {
        product_id,
        price_list_id: None,
        unit_price: Money::from_decimal(price),
        source: "product_default".to_owned(),
    })
}

/// Deletes a price list.
pub async fn delete_price_list(tx: &mut TenantTx<'_>, id: Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM price_lists WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// 11. Received Loan Facilities & Exact Decimal Installment Schedule
// ---------------------------------------------------------------------------

/// Creates a received loan facility and generates an exact flat-amortized monthly schedule.
#[allow(clippy::too_many_arguments)]
pub async fn create_loan_facility(
    tx: &mut TenantTx<'_>,
    bank_account_id: Option<BankAccountId>,
    liability_account_id: AccountId,
    interest_account_id: Option<AccountId>,
    title: &str,
    principal: Money,
    annual_interest_percent: Money,
    installment_count: i32,
    first_due_date: NaiveDate,
) -> Result<LoanDetailDto, DbError> {
    let count = installment_count.clamp(1, 240);
    let loan_id = Uuid::now_v7();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO loan_facilities (
            id, business_id, bank_account_id, liability_account_id, interest_account_id,
            title, principal_amount, annual_interest_percent, installment_count, first_due_date,
            status, created_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'active',$11)",
    )
    .bind(loan_id)
    .bind(tx.business_id().as_uuid())
    .bind(bank_account_id.map(|b| b.as_uuid()))
    .bind(liability_account_id.as_uuid())
    .bind(interest_account_id.map(|a| a.as_uuid()))
    .bind(title.trim())
    .bind(principal.value())
    .bind(annual_interest_percent.value())
    .bind(count)
    .bind(first_due_date)
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("loan_facility", e))?;

    let n = Decimal::from(count);
    let principal_per = (principal.value() / n).round_dp(2);
    let total_interest =
        (principal.value() * annual_interest_percent.value() * (n / Decimal::from(12))
            / Decimal::from(100))
        .round_dp(2);
    let interest_per = (total_interest / n).round_dp(2);

    let mut rem_principal = principal.value();
    let mut rem_interest = total_interest;
    let mut installments = Vec::with_capacity(usize::try_from(count).unwrap_or(1));

    for i in 1..=count {
        let p_due = if i == count {
            rem_principal
        } else {
            principal_per.min(rem_principal)
        };
        let i_due = if i == count {
            rem_interest
        } else {
            interest_per.min(rem_interest)
        };
        rem_principal -= p_due;
        rem_interest -= i_due;
        let total_due = p_due + i_due;
        let due_date = first_due_date
            .checked_add_months(Months::new(u32::try_from(i - 1).unwrap_or(0)))
            .unwrap_or(first_due_date);
        let inst_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO loan_installments (
                id, business_id, loan_id, installment_no, due_date, principal_due, interest_due, total_due
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(inst_id)
        .bind(tx.business_id().as_uuid())
        .bind(loan_id)
        .bind(i)
        .bind(due_date)
        .bind(p_due)
        .bind(i_due)
        .bind(total_due)
        .execute(tx.conn())
        .await?;
        installments.push(LoanInstallmentDto {
            id: inst_id,
            installment_no: i,
            due_date,
            principal_due: Money::from_decimal(p_due),
            interest_due: Money::from_decimal(i_due),
            total_due: Money::from_decimal(total_due),
            paid_at: None,
            payment_document_id: None,
        });
    }

    Ok(LoanDetailDto {
        loan: LoanFacilityDto {
            id: loan_id,
            bank_account_id,
            liability_account_id,
            interest_account_id,
            title: title.trim().to_owned(),
            principal_amount: principal,
            annual_interest_percent,
            installment_count: count,
            first_due_date,
            status: "active".to_owned(),
            created_at: now,
        },
        installments,
    })
}

/// Lists loan facilities.
pub async fn list_loans(tx: &mut TenantTx<'_>) -> Result<Vec<LoanFacilityDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, bank_account_id, liability_account_id, interest_account_id, title,
                principal_amount, annual_interest_percent, installment_count, first_due_date,
                status, created_at
         FROM loan_facilities WHERE business_id = $1 ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let ba: Option<Uuid> = r.try_get("bank_account_id")?;
            let ia: Option<Uuid> = r.try_get("interest_account_id")?;
            Ok(LoanFacilityDto {
                id: r.try_get("id")?,
                bank_account_id: ba.map(BankAccountId::from_uuid),
                liability_account_id: AccountId::from_uuid(r.try_get("liability_account_id")?),
                interest_account_id: ia.map(AccountId::from_uuid),
                title: r.try_get("title")?,
                principal_amount: Money::from_decimal(r.try_get("principal_amount")?),
                annual_interest_percent: Money::from_decimal(r.try_get("annual_interest_percent")?),
                installment_count: r.try_get("installment_count")?,
                first_due_date: r.try_get("first_due_date")?,
                status: r.try_get("status")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

/// Fetches a loan and its full installment schedule.
pub async fn get_loan_detail(
    tx: &mut TenantTx<'_>,
    loan_id: Uuid,
) -> Result<Option<LoanDetailDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, bank_account_id, liability_account_id, interest_account_id, title,
                principal_amount, annual_interest_percent, installment_count, first_due_date,
                status, created_at
         FROM loan_facilities WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(loan_id)
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let ba: Option<Uuid> = r.try_get("bank_account_id")?;
    let ia: Option<Uuid> = r.try_get("interest_account_id")?;
    let loan = LoanFacilityDto {
        id: r.try_get("id")?,
        bank_account_id: ba.map(BankAccountId::from_uuid),
        liability_account_id: AccountId::from_uuid(r.try_get("liability_account_id")?),
        interest_account_id: ia.map(AccountId::from_uuid),
        title: r.try_get("title")?,
        principal_amount: Money::from_decimal(r.try_get("principal_amount")?),
        annual_interest_percent: Money::from_decimal(r.try_get("annual_interest_percent")?),
        installment_count: r.try_get("installment_count")?,
        first_due_date: r.try_get("first_due_date")?,
        status: r.try_get("status")?,
        created_at: r.try_get("created_at")?,
    };
    let inst_rows = sqlx::query(
        "SELECT id, installment_no, due_date, principal_due, interest_due, total_due, paid_at, payment_document_id
         FROM loan_installments WHERE business_id = $1 AND loan_id = $2 ORDER BY installment_no ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(loan_id)
    .fetch_all(tx.conn())
    .await?;
    let installments = inst_rows
        .into_iter()
        .map(|ir| {
            let pd: Option<Uuid> = ir.try_get("payment_document_id")?;
            Ok(LoanInstallmentDto {
                id: ir.try_get("id")?,
                installment_no: ir.try_get("installment_no")?,
                due_date: ir.try_get("due_date")?,
                principal_due: Money::from_decimal(ir.try_get("principal_due")?),
                interest_due: Money::from_decimal(ir.try_get("interest_due")?),
                total_due: Money::from_decimal(ir.try_get("total_due")?),
                paid_at: ir.try_get("paid_at")?,
                payment_document_id: pd.map(DocumentId::from_uuid),
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;
    Ok(Some(LoanDetailDto { loan, installments }))
}

/// Pays a loan installment and atomically posts its balanced payment voucher.
#[allow(clippy::too_many_arguments)]
pub async fn pay_loan_installment(
    tx: &mut TenantTx<'_>,
    loan_id: Uuid,
    installment_id: Uuid,
    fiscal_year_id: FiscalYearId,
    currency_id: CurrencyId,
    payment_account_id: AccountId,
    bank_account_id: Option<BankAccountId>,
    payment_date: NaiveDate,
    user_id: UserId,
    description: Option<&str>,
    hlc: Hlc,
) -> Result<(DocumentId, String), DbError> {
    let detail = get_loan_detail(tx, loan_id)
        .await?
        .ok_or_else(|| DbError::NotFound("loan facility not found".to_owned()))?;
    let inst = detail
        .installments
        .iter()
        .find(|i| i.id == installment_id)
        .ok_or_else(|| DbError::NotFound("loan installment not found".to_owned()))?;
    if inst.paid_at.is_some() {
        return Err(DbError::Conflict("installment already paid".to_owned()));
    }

    let doc_id = DocumentId::new_v7();
    let unit = ExchangeRate::from_decimal(Decimal::ONE);
    let mut lines = Vec::new();
    let interest_acct = detail
        .loan
        .interest_account_id
        .unwrap_or(detail.loan.liability_account_id);
    if inst.principal_due.value() > Decimal::ZERO {
        lines.push(DocumentLine {
            id: DocumentLineId::new_v7(),
            account_id: detail.loan.liability_account_id,
            person_id: None,
            product_id: None,
            bank_account_id: None,
            cash_register_id: None,
            petty_cash_id: None,
            check_id: None,
            quantity: None,
            debit: inst.principal_due,
            credit: Money::ZERO,
            exchange_rate: unit,
            debit_base: BaseMoney::from_decimal(inst.principal_due.value()),
            credit_base: BaseMoney::ZERO,
            description: Some(format!("Loan principal #{}", inst.installment_no)),
        });
    }
    if inst.interest_due.value() > Decimal::ZERO {
        lines.push(DocumentLine {
            id: DocumentLineId::new_v7(),
            account_id: interest_acct,
            person_id: None,
            product_id: None,
            bank_account_id: None,
            cash_register_id: None,
            petty_cash_id: None,
            check_id: None,
            quantity: None,
            debit: inst.interest_due,
            credit: Money::ZERO,
            exchange_rate: unit,
            debit_base: BaseMoney::from_decimal(inst.interest_due.value()),
            credit_base: BaseMoney::ZERO,
            description: Some(format!("Loan interest #{}", inst.installment_no)),
        });
    }
    lines.push(DocumentLine {
        id: DocumentLineId::new_v7(),
        account_id: payment_account_id,
        person_id: None,
        product_id: None,
        bank_account_id,
        cash_register_id: None,
        petty_cash_id: None,
        check_id: None,
        quantity: None,
        debit: Money::ZERO,
        credit: inst.total_due,
        exchange_rate: unit,
        debit_base: BaseMoney::ZERO,
        credit_base: BaseMoney::from_decimal(inst.total_due.value()),
        description: description.map(str::to_owned),
    });

    let doc = JournalDocument {
        id: doc_id,
        business_id: tx.business_id(),
        fiscal_year_id,
        currency_id,
        created_by_user_id: user_id,
        project_id: None,
        code: None,
        provisional_code: None,
        document_date: payment_date,
        registered_at: Utc::now(),
        document_type: DocumentType::Payment,
        status: DocumentStatus::Posted,
        is_proforma: false,
        description: Some(description.map(str::to_owned).unwrap_or_else(|| {
            format!(
                "Loan installment #{} - {}",
                inst.installment_no, detail.loan.title
            )
        })),
        lines,
    };
    let (code, _seq) = insert_posted_document(tx, &doc, hlc).await?;

    sqlx::query(
        "UPDATE loan_installments SET paid_at = NOW(), payment_document_id = $3
         WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(installment_id)
    .bind(doc_id.as_uuid())
    .execute(tx.conn())
    .await?;

    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM loan_installments
         WHERE business_id = $1 AND loan_id = $2 AND paid_at IS NULL",
    )
    .bind(tx.business_id().as_uuid())
    .bind(loan_id)
    .fetch_one(tx.conn())
    .await?;
    if remaining == 0 {
        sqlx::query(
            "UPDATE loan_facilities SET status = 'settled' WHERE business_id = $1 AND id = $2",
        )
        .bind(tx.business_id().as_uuid())
        .bind(loan_id)
        .execute(tx.conn())
        .await?;
    }

    Ok((doc_id, code))
}

// ---------------------------------------------------------------------------
// 12. Goods Expense / Income Adjustments
// ---------------------------------------------------------------------------

/// Records a goods expense/income entry and posts its balanced GL voucher.
#[allow(clippy::too_many_arguments)]
pub async fn create_goods_adjustment(
    tx: &mut TenantTx<'_>,
    kind: &str,
    fiscal_year_id: FiscalYearId,
    currency_id: CurrencyId,
    product_id: ProductId,
    inventory_account_id: AccountId,
    offset_account_id: AccountId,
    quantity: Quantity,
    amount: Money,
    entry_date: NaiveDate,
    user_id: UserId,
    description: Option<&str>,
    hlc: Hlc,
) -> Result<GoodsAdjustmentDto, DbError> {
    let is_expense = match kind {
        "expense" => true,
        "income" => false,
        _ => {
            return Err(DbError::InvalidQuery(
                "kind must be 'expense' or 'income'".to_owned(),
            ));
        }
    };
    let doc_id = DocumentId::new_v7();
    let unit = ExchangeRate::from_decimal(Decimal::ONE);
    let (dr_acct, cr_acct) = if is_expense {
        (offset_account_id, inventory_account_id)
    } else {
        (inventory_account_id, offset_account_id)
    };
    let doc = JournalDocument {
        id: doc_id,
        business_id: tx.business_id(),
        fiscal_year_id,
        currency_id,
        created_by_user_id: user_id,
        project_id: None,
        code: None,
        provisional_code: None,
        document_date: entry_date,
        registered_at: Utc::now(),
        document_type: DocumentType::ExpenseIncome,
        status: DocumentStatus::Posted,
        is_proforma: false,
        description: description.map(str::to_owned),
        lines: vec![
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: dr_acct,
                person_id: None,
                product_id: Some(product_id),
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: Some(quantity),
                debit: amount,
                credit: Money::ZERO,
                exchange_rate: unit,
                debit_base: BaseMoney::from_decimal(amount.value()),
                credit_base: BaseMoney::ZERO,
                description: description.map(str::to_owned),
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: cr_acct,
                person_id: None,
                product_id: Some(product_id),
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: Some(quantity),
                debit: Money::ZERO,
                credit: amount,
                exchange_rate: unit,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::from_decimal(amount.value()),
                description: description.map(str::to_owned),
            },
        ],
    };
    let (_code, _seq) = insert_posted_document(tx, &doc, hlc).await?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO goods_expense_income (id, business_id, kind, product_id, quantity, amount, document_id, description, entry_date)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(kind)
    .bind(product_id.as_uuid())
    .bind(quantity.value())
    .bind(amount.value())
    .bind(doc_id.as_uuid())
    .bind(description)
    .bind(entry_date)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("goods_expense_income", e))?;

    Ok(GoodsAdjustmentDto {
        id,
        kind: kind.to_owned(),
        product_id,
        quantity,
        amount,
        document_id: Some(doc_id),
        description: description.map(str::to_owned),
        entry_date,
    })
}

/// Lists goods expense/income adjustments.
pub async fn list_goods_adjustments(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<GoodsAdjustmentDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, kind, product_id, quantity, amount, document_id, description, entry_date
         FROM goods_expense_income WHERE business_id = $1 ORDER BY entry_date DESC, created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            let doc_id: Option<Uuid> = r.try_get("document_id")?;
            Ok(GoodsAdjustmentDto {
                id: r.try_get("id")?,
                kind: r.try_get("kind")?,
                product_id: ProductId::from_uuid(r.try_get("product_id")?),
                quantity: Quantity::from_decimal(r.try_get("quantity")?),
                amount: Money::from_decimal(r.try_get("amount")?),
                document_id: doc_id.map(DocumentId::from_uuid),
                description: r.try_get("description")?,
                entry_date: r.try_get("entry_date")?,
            })
        })
        .collect()
}

/// Helper to build an invite expiration timestamp clamped between 1 and 720 hours.
#[must_use]
pub fn clamped_expiry_from_hours(hours: Option<i64>, default_hours: i64) -> DateTime<Utc> {
    let h = hours.unwrap_or(default_hours).clamp(1, 720);
    Utc::now() + Duration::hours(h)
}
