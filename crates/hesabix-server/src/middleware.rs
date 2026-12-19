//! Security headers, firewall deny rules, and token-bucket rate-limiting middleware.

use crate::state::AppState;
use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hesabix_proto::envelope::ApiError;
use hesabix_proto::i18n::{Locale, MessageKey};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// Enforces firewall deny rules, per-IP auth rate limiting, and baseline security headers.
pub async fn firewall_and_headers(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let peer_ip = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |ci| ci.0.ip());
    let xff = request
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok());
    let client_ip = state.firewall.resolve_client_ip(peer_ip, xff);
    let path = request.uri().path().to_owned();
    let method = request.method().as_str().to_owned();
    let locale = Locale::from_accept_language(
        request
            .headers()
            .get("accept-language")
            .and_then(|v| v.to_str().ok()),
    );

    if state.firewall.is_denied(client_ip, &path, &method) {
        let body = ApiError {
            success: false,
            error_code: "IP_BLOCKED_BY_FIREWALL".to_owned(),
            message_key: MessageKey::RateLimited,
            message: MessageKey::RateLimited.text(locale).to_owned(),
            details: None,
            request_id: String::new(),
        };
        return (StatusCode::FORBIDDEN, Json(body)).into_response();
    }

    // Stricter rate limiting on auth endpoints.
    if path.starts_with("/api/v2/auth") {
        let key = format!("auth:{client_ip}");
        if !state.firewall.check_rate_limit(&key, 30, 2) {
            let body = ApiError {
                success: false,
                error_code: "RATE_LIMITED".to_owned(),
                message_key: MessageKey::RateLimited,
                message: MessageKey::RateLimited.text(locale).to_owned(),
                details: None,
                request_id: String::new(),
            };
            return (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response();
        }
    }

    let mut resp = next.run(request).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    resp
}
