//! Multi-tenant authorization handle (`TenantContext`, `R-10`, `R-11`).

use crate::error::AuthError;
use chrono::Utc;
use hesabix_core::ids::{BusinessId, UserId};
use hesabix_core::rbac::{PermissionFlag, PermissionSet, membership_is_active};
use hesabix_db_pg::sqlx::PgPool;
use hesabix_db_pg::{TenantTx, repos};

/// Authenticated caller identity (either JWT session or API/MCP key).
#[derive(Debug, Clone)]
pub struct AuthPrincipal {
    /// Authenticated user ID.
    pub user_id: UserId,
    /// When authenticated via an MCP key, strictly pinned to this single business.
    pub mcp_pinned_business_id: Option<BusinessId>,
}

/// Verified tenant security handle required before calling any business repository.
#[derive(Debug, Clone)]
pub struct TenantContext {
    /// Authenticated user ID.
    pub user_id: UserId,
    /// Verified active, non-deleted business ID.
    pub business_id: BusinessId,
    /// Effective resolved permissions.
    pub permissions: PermissionSet,
    /// Whether caller is the business owner.
    pub is_owner: bool,
}

impl TenantContext {
    /// Ensures `flag` is granted on this context.
    pub fn require(&self, flag: PermissionFlag) -> Result<(), AuthError> {
        if self.is_owner || self.permissions.has(flag) {
            Ok(())
        } else {
            Err(AuthError::Forbidden(format!("missing permission {flag:?}")))
        }
    }

    /// Opens an RLS-scoped transaction bound strictly to this verified `business_id`.
    pub async fn begin_tx<'a>(&self, pool: &'a PgPool) -> Result<TenantTx<'a>, AuthError> {
        Ok(TenantTx::begin(pool, self.business_id).await?)
    }
}

/// Resolves and verifies tenant access, enforcing soft-delete check, MCP pinning,
/// `join == true`, and `membership_expires_at`.
pub async fn resolve_tenant_context(
    pool: &PgPool,
    principal: &AuthPrincipal,
    requested_business_id: Option<BusinessId>,
    required_flag: Option<PermissionFlag>,
) -> Result<TenantContext, AuthError> {
    let business_id = match (principal.mcp_pinned_business_id, requested_business_id) {
        (Some(pinned), Some(req)) if pinned != req => return Err(AuthError::McpTenantMismatch),
        (Some(pinned), _) => pinned,
        (None, Some(req)) => req,
        (None, None) => {
            return Err(AuthError::Forbidden(
                "missing X-Business-ID header".to_owned(),
            ));
        }
    };

    let access = repos::find_business_access(pool, business_id)
        .await?
        .ok_or(AuthError::BusinessUnavailable)?;
    if access.deleted_at.is_some() {
        return Err(AuthError::BusinessUnavailable);
    }

    let (permissions, is_owner) = if access.owner_id == principal.user_id {
        (PermissionSet::owner(), true)
    } else {
        let mut tx = TenantTx::begin(pool, business_id).await?;
        let perm_opt = repos::fetch_member_permission(&mut tx, principal.user_id).await?;
        tx.commit().await?;
        let (perms, expires_at) =
            perm_opt.ok_or_else(|| AuthError::Forbidden("not a member of business".to_owned()))?;
        if !perms.can_join() {
            return Err(AuthError::Forbidden("join permission revoked".to_owned()));
        }
        if !membership_is_active(expires_at, Utc::now()) {
            return Err(AuthError::Forbidden("membership expired".to_owned()));
        }
        (perms, false)
    };

    let ctx = TenantContext {
        user_id: principal.user_id,
        business_id,
        permissions,
        is_owner,
    };
    if let Some(flag) = required_flag {
        ctx.require(flag)?;
    }
    Ok(ctx)
}
