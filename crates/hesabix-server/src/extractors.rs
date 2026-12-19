//! Axum request extractors for `RequestMeta`, `AuthUser`, and `Tenant(TenantContext)`.

use crate::error::AppError;
use crate::state::AppState;
use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;
use hesabix_auth::api_key::verify_api_key;
use hesabix_auth::{AuthError, AuthPrincipal, TenantContext, resolve_tenant_context};
use hesabix_core::ids::{BusinessId, DeviceId, SessionFamilyId};
use hesabix_proto::i18n::Locale;
use std::str::FromStr;
use uuid::Uuid;

/// Per-request correlation ID and negotiated locale.
#[derive(Debug, Clone)]
pub struct RequestMeta {
    /// Correlation request ID.
    pub request_id: String,
    /// Negotiated locale (`fa` or `en`).
    pub locale: Locale,
}

impl RequestMeta {
    /// Extracts correlation ID and locale from request headers.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let request_id = headers
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
            .map_or_else(|| Uuid::now_v7().to_string(), str::to_owned);
        let accept = headers.get("accept-language").and_then(|v| v.to_str().ok());
        Self {
            request_id,
            locale: Locale::from_accept_language(accept),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for RequestMeta {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::from_headers(&parts.headers))
    }
}

/// Authenticated caller extracted from `Authorization: Bearer <jwt>` or `X-API-Key: ak_...`.
#[derive(Debug, Clone)]
pub struct AuthUser {
    /// Verified principal identity.
    pub principal: AuthPrincipal,
    /// Session family ID when authenticated via JWT (used by `/auth/logout`).
    pub session_family_id: Option<SessionFamilyId>,
    /// Bound client device ID when authenticated via JWT.
    pub device_id: Option<DeviceId>,
    /// Request metadata.
    pub meta: RequestMeta,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let meta = RequestMeta::from_headers(&parts.headers);
        if let Some(api_key) = parts
            .headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let verified = verify_api_key(&state.db, api_key)
                .await
                .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
            return Ok(Self {
                principal: AuthPrincipal {
                    user_id: verified.user_id,
                    mcp_pinned_business_id: verified.pinned_business_id,
                },
                session_family_id: None,
                device_id: None,
                meta,
            });
        }

        let auth_hdr = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                AppError::from_auth(AuthError::InvalidToken, &meta.request_id, meta.locale)
            })?;
        let token = auth_hdr.strip_prefix("Bearer ").ok_or_else(|| {
            AppError::from_auth(AuthError::InvalidToken, &meta.request_id, meta.locale)
        })?;
        let claims = state
            .jwt
            .verify_access_token(token.trim())
            .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;

        Ok(Self {
            principal: AuthPrincipal {
                user_id: claims.sub,
                mcp_pinned_business_id: None,
            },
            session_family_id: Some(claims.sid),
            device_id: Some(claims.dev),
            meta,
        })
    }
}

fn sanitize_client_header(headers: &HeaderMap, name: &str, max_len: usize) -> Option<String> {
    let raw = headers.get(name)?.to_str().ok()?;
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max_len)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Verified multi-tenant authorization extractor binding `X-Business-ID` (or MCP pin).
#[derive(Debug, Clone)]
pub struct Tenant {
    /// Verified tenant context.
    pub ctx: TenantContext,
    /// Client device ID from `X-Device-Id` header or JWT `dev` claim.
    pub device_id: Option<DeviceId>,
    /// Optional human-readable client name from `X-Client-Name`.
    pub client_name: Option<String>,
    /// Optional platform identifier from `X-Client-Platform`.
    pub client_platform: Option<String>,
    /// Request metadata.
    pub meta: RequestMeta,
}

impl FromRequestParts<AppState> for Tenant {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth = AuthUser::from_request_parts(parts, state).await?;
        let device_id = parts
            .headers
            .get("x-device-id")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .and_then(|s| DeviceId::from_str(s).ok())
            .or(auth.device_id);
        let client_name = sanitize_client_header(&parts.headers, "x-client-name", 120);
        let client_platform = sanitize_client_header(&parts.headers, "x-client-platform", 32);
        let requested_biz = match parts
            .headers
            .get("x-business-id")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => Some(BusinessId::from_str(raw).map_err(|_| {
                AppError::from_auth(
                    AuthError::Forbidden("invalid X-Business-ID UUID".to_owned()),
                    &auth.meta.request_id,
                    auth.meta.locale,
                )
            })?),
            None => None,
        };
        let ctx = resolve_tenant_context(&state.db, &auth.principal, requested_biz, None)
            .await
            .map_err(|e| AppError::from_auth(e, &auth.meta.request_id, auth.meta.locale))?;
        Ok(Self {
            ctx,
            device_id,
            client_name,
            client_platform,
            meta: auth.meta,
        })
    }
}

/// Verified global superadmin caller (`users.is_superadmin = TRUE`, `0015`).
#[derive(Debug, Clone)]
pub struct AdminUser {
    /// Authenticated caller details.
    pub auth: AuthUser,
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth = AuthUser::from_request_parts(parts, state).await?;
        let is_super: Option<bool> =
            hesabix_db_pg::sqlx::query_scalar("SELECT is_superadmin FROM users WHERE id = $1")
                .bind(auth.principal.user_id.as_uuid())
                .fetch_optional(&state.db)
                .await
                .map_err(|e| {
                    AppError::from_db(e.into(), &auth.meta.request_id, auth.meta.locale)
                })?;
        if is_super != Some(true) {
            return Err(AppError::from_auth(
                AuthError::Forbidden("superadmin privilege required".to_owned()),
                &auth.meta.request_id,
                auth.meta.locale,
            ));
        }
        Ok(Self { auth })
    }
}
