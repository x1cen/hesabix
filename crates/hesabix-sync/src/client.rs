//! HTTPS sync transport trait and `reqwest` (`rustls`) implementation.

use crate::error::SyncError;
use hesabix_core::ids::BusinessId;
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::sync::{SyncPullResponse, SyncPushRequest, SyncPushResponse};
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
        })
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
            let resp = self
                .http
                .post(url)
                .bearer_auth(self.access_token.expose_secret())
                .header("x-business-id", business_id.to_string())
                .json(req)
                .send()
                .await?;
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
            let resp = self
                .http
                .get(url)
                .bearer_auth(self.access_token.expose_secret())
                .header("x-business-id", business_id.to_string())
                .send()
                .await?;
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
