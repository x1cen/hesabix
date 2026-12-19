//! HTTPS sync transport trait and `reqwest` (`rustls`) implementation.

use crate::error::SyncError;
use hesabix_core::ids::{BusinessId, DeviceId};
use hesabix_proto::accounting::BusinessDto;
use hesabix_proto::auth::{LoginRequest, RefreshRequest, TokenPairResponse};
use hesabix_proto::branding::{BrandingDto, UpdateBrandingRequest};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::sync::{
    SyncClientStatusDto, SyncPullResponse, SyncPushRequest, SyncPushResponse,
};
use secrecy::{ExposeSecret, SecretString};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

/// Boxed async result helper for object-safe `SyncTransport`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SyncError>> + Send + 'a>>;

/// Transport abstraction allowing both live HTTPS and in-process mock/Axum router tests.
pub trait SyncTransport: Send + Sync {
    /// Pushes a batch of outbox operations.
    fn push<'a>(
        &'a self,
        business_id: BusinessId,
        req: &'a SyncPushRequest,
    ) -> BoxFuture<'a, SyncPushResponse>;

    /// Pulls delta events strictly after `after_seq`.
    fn pull<'a>(
        &'a self,
        business_id: BusinessId,
        after_seq: i64,
        limit: i64,
    ) -> BoxFuture<'a, SyncPullResponse>;
}

/// Production `reqwest` (`rustls`) transport talking to `/api/v2/sync/*`.
pub struct HttpSyncClient {
    base_url: String,
    access_token: SecretString,
    http: reqwest::Client,
    device_id: Option<DeviceId>,
    platform: Option<String>,
    client_name: Option<String>,
}

impl HttpSyncClient {
    /// Builds a new HTTPS sync client.
    pub fn new(base_url: impl Into<String>, access_token: SecretString) -> Result<Self, SyncError> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            access_token,
            http,
            device_id: None,
            platform: None,
            client_name: None,
        })
    }

    /// Attaches client device metadata headers so the server records authoritative `last_sync_at`.
    #[must_use]
    pub fn with_device_info(
        mut self,
        device_id: DeviceId,
        platform: impl Into<String>,
        client_name: impl Into<String>,
    ) -> Self {
        self.device_id = Some(device_id);
        self.platform = Some(platform.into());
        self.client_name = Some(client_name.into());
        self
    }

    fn apply_device_headers(&self, mut req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(dev) = self.device_id {
            req = req.header("x-device-id", dev.to_string());
        }
        if let Some(ref p) = self.platform
            && !p.trim().is_empty()
        {
            req = req.header("x-client-platform", p.trim());
        }
        if let Some(ref n) = self.client_name
            && !n.trim().is_empty()
        {
            req = req.header("x-client-name", n.trim());
        }
        req
    }
}

impl SyncTransport for HttpSyncClient {
    fn push<'a>(
        &'a self,
        business_id: BusinessId,
        req: &'a SyncPushRequest,
    ) -> BoxFuture<'a, SyncPushResponse> {
        Box::pin(async move {
            let url = format!("{}/api/v2/sync/push", self.base_url);
            let builder = self
                .http
                .post(url)
                .bearer_auth(self.access_token.expose_secret())
                .header("x-business-id", business_id.to_string())
                .json(req);
            let resp = self.apply_device_headers(builder).send().await?;
            match resp.status().as_u16() {
                200..=299 => {
                    let env: ApiSuccess<SyncPushResponse> = resp.json().await?;
                    Ok(env.data)
                }
                401 => Err(SyncError::AuthRequired),
                403 => Err(SyncError::MembershipRevoked),
                status => {
                    let body = resp.text().await.unwrap_or_default();
                    Err(SyncError::Server { status, body })
                }
            }
        })
    }

    fn pull<'a>(
        &'a self,
        business_id: BusinessId,
        after_seq: i64,
        limit: i64,
    ) -> BoxFuture<'a, SyncPullResponse> {
        Box::pin(async move {
            let url = format!(
                "{}/api/v2/sync/pull?after_seq={after_seq}&limit={limit}",
                self.base_url
            );
            let builder = self
                .http
                .get(url)
                .bearer_auth(self.access_token.expose_secret())
                .header("x-business-id", business_id.to_string());
            let resp = self.apply_device_headers(builder).send().await?;
            match resp.status().as_u16() {
                200..=299 => {
                    let env: ApiSuccess<SyncPullResponse> = resp.json().await?;
                    Ok(env.data)
                }
                401 => Err(SyncError::AuthRequired),
                403 => Err(SyncError::MembershipRevoked),
                status => {
                    let body = resp.text().await.unwrap_or_default();
                    Err(SyncError::Server { status, body })
                }
            }
        })
    }
}

fn build_branding_http_client() -> Result<reqwest::Client, SyncError> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

/// Fetches instance-wide or per-business white-label branding from a custom Hesabix server.
pub async fn fetch_remote_branding(
    base_url: &str,
    access_token: Option<&SecretString>,
    business_id: Option<BusinessId>,
) -> Result<BrandingDto, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let use_business =
        matches!((access_token, business_id), (Some(_), Some(biz)) if !biz.as_uuid().is_nil());
    let req = if use_business && let (Some(tok), Some(biz)) = (access_token, business_id) {
        client
            .get(format!("{base}/api/v2/businesses/branding"))
            .bearer_auth(tok.expose_secret())
            .header("x-business-id", biz.to_string())
    } else {
        client.get(format!("{base}/api/v2/branding"))
    };
    let resp = req.send().await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<BrandingDto> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Updates instance-wide or per-business white-label branding on a custom Hesabix server.
pub async fn push_remote_branding(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
    req: &UpdateBrandingRequest,
    instance_wide: bool,
) -> Result<BrandingDto, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let path = if instance_wide {
        "/api/v2/branding"
    } else {
        "/api/v2/businesses/branding"
    };
    let resp = client
        .put(format!("{base}{path}"))
        .bearer_auth(access_token.expose_secret())
        .header("x-business-id", business_id.to_string())
        .json(req)
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<BrandingDto> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Fetches authoritative server-side `last_sync_at` status for all clients of a business.
pub async fn fetch_sync_clients(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
) -> Result<Vec<SyncClientStatusDto>, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let resp = client
        .get(format!("{base}/api/v2/sync/clients"))
        .bearer_auth(access_token.expose_secret())
        .header("x-business-id", business_id.to_string())
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<Vec<SyncClientStatusDto>> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Fetches authoritative server-side `last_sync_at` status for this specific device (`Ok(None)` if never synced).
pub async fn fetch_my_sync_status(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
    device_id: DeviceId,
) -> Result<Option<SyncClientStatusDto>, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let resp = client
        .get(format!("{base}/api/v2/sync/clients/me"))
        .bearer_auth(access_token.expose_secret())
        .header("x-business-id", business_id.to_string())
        .header("x-device-id", device_id.to_string())
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<SyncClientStatusDto> = resp.json().await?;
            Ok(Some(env.data))
        }
        404 => Ok(None),
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Logs in to a remote Hesabix server and returns a rotating Ed25519 + refresh token pair.
pub async fn login_remote(
    base_url: &str,
    identifier: &str,
    password: &str,
    device_id: DeviceId,
) -> Result<TokenPairResponse, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let resp = client
        .post(format!("{base}/api/v2/auth/login"))
        .json(&LoginRequest {
            identifier: identifier.trim().to_owned(),
            password: password.to_owned(),
            device_id,
        })
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<TokenPairResponse> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Rotates a persisted refresh token for a fresh access + refresh token pair.
pub async fn refresh_remote(
    base_url: &str,
    refresh_token: &str,
    device_id: DeviceId,
) -> Result<TokenPairResponse, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let resp = client
        .post(format!("{base}/api/v2/auth/refresh"))
        .json(&RefreshRequest {
            refresh_token: refresh_token.trim().to_owned(),
            device_id,
        })
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<TokenPairResponse> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Revokes the active session family on the remote server.
pub async fn logout_remote(base_url: &str, access_token: &SecretString) -> Result<(), SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let resp = client
        .post(format!("{base}/api/v2/auth/logout"))
        .bearer_auth(access_token.expose_secret())
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 | 401 => Ok(()),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Lists businesses accessible to the authenticated user on the remote server.
pub async fn list_remote_businesses(
    base_url: &str,
    access_token: &SecretString,
) -> Result<Vec<BusinessDto>, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let resp = client
        .get(format!("{base}/api/v2/businesses"))
        .bearer_auth(access_token.expose_secret())
        .send()
        .await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<Vec<BusinessDto>> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

async fn fetch_authed_json<T: serde::de::DeserializeOwned>(
    base_url: &str,
    path: &str,
    access_token: &SecretString,
    business_id: Option<BusinessId>,
) -> Result<T, SyncError> {
    let base = base_url.trim().trim_end_matches('/');
    let client = build_branding_http_client()?;
    let mut builder = client
        .get(format!("{base}{path}"))
        .bearer_auth(access_token.expose_secret());
    if let Some(bid) = business_id {
        builder = builder.header("x-business-id", bid.to_string());
    }
    let resp = builder.send().await?;
    match resp.status().as_u16() {
        200..=299 => {
            let env: ApiSuccess<T> = resp.json().await?;
            Ok(env.data)
        }
        401 => Err(SyncError::AuthRequired),
        403 => Err(SyncError::MembershipRevoked),
        status => {
            let body = resp.text().await.unwrap_or_default();
            Err(SyncError::Server { status, body })
        }
    }
}

/// Fetches business projects from `/api/v2/projects`.
pub async fn fetch_projects(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
) -> Result<Vec<serde_json::Value>, SyncError> {
    fetch_authed_json(
        base_url,
        "/api/v2/projects",
        access_token,
        Some(business_id),
    )
    .await
}

/// Fetches ADR-014 tenant plugin states from `/api/v2/businesses/plugins`.
pub async fn fetch_business_plugins(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
) -> Result<Vec<serde_json::Value>, SyncError> {
    fetch_authed_json(
        base_url,
        "/api/v2/businesses/plugins",
        access_token,
        Some(business_id),
    )
    .await
}

/// Fetches tenant backup records from `/api/v2/backups`.
pub async fn fetch_backups(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
) -> Result<Vec<serde_json::Value>, SyncError> {
    fetch_authed_json(base_url, "/api/v2/backups", access_token, Some(business_id)).await
}

/// Fetches tenant notifications from `/api/v2/notifications`.
pub async fn fetch_notifications(
    base_url: &str,
    access_token: &SecretString,
    business_id: BusinessId,
) -> Result<Vec<serde_json::Value>, SyncError> {
    fetch_authed_json(
        base_url,
        "/api/v2/notifications",
        access_token,
        Some(business_id),
    )
    .await
}

/// Fetches superadmin host telemetry from `/api/v2/admin/monitoring`.
pub async fn fetch_admin_monitoring(
    base_url: &str,
    access_token: &SecretString,
) -> Result<serde_json::Value, SyncError> {
    fetch_authed_json(base_url, "/api/v2/admin/monitoring", access_token, None).await
}
