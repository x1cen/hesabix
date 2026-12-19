//! Iranian Payment Gateway adapters (Zarinpal, Zibal, IDPay, DigiPay) with
//! SSRF-hardened egress (`build_safe_client`), host allowlisting, constant-time
//! callback token checks, and deterministic local sandbox mode.

use hesabix_auth::egress::build_safe_client;
use hesabix_core::money::Money;
use hesabix_db_pg::repos::PaymentGatewaySecretRow;
use hesabix_proto::payments::PaymentGatewayProvider;
use rand::RngCore;
use rust_decimal::Decimal;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;
use subtle::ConstantTimeEq;
use uuid::Uuid;

/// Outcome of requesting a new payment transaction from a gateway.
#[derive(Debug, Clone)]
pub struct GatewayInitiateResult {
    /// Gateway-issued authority, trackId, or ticket.
    pub authority: String,
    /// Redirect URL where the customer completes payment.
    pub payment_url: String,
}

/// Outcome of verifying a completed payment server-to-server.
#[derive(Debug, Clone)]
pub struct GatewayVerifyResult {
    /// True if payment was confirmed by the gateway (or local sandbox).
    pub verified: bool,
    /// Bank reference / tracking number when verified.
    pub ref_id: Option<String>,
    /// Masked card PAN when returned by the gateway.
    pub card_pan_masked: Option<String>,
}

/// Generates a 32-byte cryptographically random callback token and its SHA-256 hex digest.
#[must_use]
pub fn generate_callback_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let raw = hex::encode(bytes);
    let digest = sha256_hex(&raw);
    (raw, digest)
}

/// Computes lowercase SHA-256 hex digest.
#[must_use]
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// Constant-time verification of an inbound callback token against its stored SHA-256 hex digest.
#[must_use]
pub fn verify_callback_token_ct(raw_token: &str, expected_sha256_hex: &str) -> bool {
    if raw_token.trim().is_empty() || expected_sha256_hex.len() != 64 {
        return false;
    }
    let computed = sha256_hex(raw_token.trim());
    computed
        .as_bytes()
        .ct_eq(expected_sha256_hex.as_bytes())
        .into()
}

/// Validates that a callback base URL is strictly HTTPS (or localhost in explicit sandbox mode).
pub fn validate_callback_base_url(url: &str, is_sandbox: bool) -> Result<String, String> {
    let parsed =
        reqwest::Url::parse(url.trim()).map_err(|_| "invalid callback_base_url".to_owned())?;
    match parsed.scheme() {
        "https" => {}
        "http" if is_sandbox => {
            let host = parsed.host_str().unwrap_or("");
            if host != "localhost" && host != "127.0.0.1" {
                return Err(
                    "http callback_base_url is only allowed for localhost sandbox".to_owned(),
                );
            }
        }
        _ => return Err("callback_base_url must use https://".to_owned()),
    }
    Ok(url.trim().trim_end_matches('/').to_owned())
}

/// Returns the allowlisted outbound HTTPS host for the specified provider and sandbox toggle.
#[must_use]
pub const fn allowed_provider_host(
    provider: PaymentGatewayProvider,
    is_sandbox: bool,
) -> &'static str {
    match (provider, is_sandbox) {
        (PaymentGatewayProvider::Zarinpal, true) => "sandbox.zarinpal.com",
        (PaymentGatewayProvider::Zarinpal, false) => "api.zarinpal.com",
        (PaymentGatewayProvider::Zibal, _) => "gateway.zibal.ir",
        (PaymentGatewayProvider::Idpay, _) => "api.idpay.ir",
        (PaymentGatewayProvider::Digipay, _) => "api.mydigipay.com",
    }
}

/// Validates a provider endpoint URL against the strict static host allowlist (`G7` SSRF guard).
pub fn is_allowlisted_provider_url(
    provider: PaymentGatewayProvider,
    is_sandbox: bool,
    url: &str,
) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.host_str() == Some(allowed_provider_host(provider, is_sandbox))
}

fn amount_rial_i64(amount: Money) -> Result<i64, String> {
    let rounded = amount.value().round_dp(0);
    if rounded <= Decimal::ZERO {
        return Err("payment amount must be positive".to_owned());
    }
    rounded
        .to_string()
        .parse::<i64>()
        .map_err(|_| "payment amount exceeds supported Rial integer range".to_owned())
}

fn uses_local_sandbox(gw: &PaymentGatewaySecretRow, simulate_sandbox: bool) -> bool {
    gw.is_sandbox && (simulate_sandbox || gw.merchant_id.starts_with("sandbox-local-"))
}

/// Initiates a payment transaction with an Iranian gateway (or deterministic local sandbox).
#[allow(clippy::too_many_arguments)]
pub async fn initiate_gateway_payment(
    gw: &PaymentGatewaySecretRow,
    amount_rial: Money,
    description: &str,
    callback_url: &str,
    order_id: Uuid,
    mobile: Option<&str>,
    email: Option<&str>,
    simulate_sandbox: bool,
) -> Result<GatewayInitiateResult, String> {
    let amount_i64 = amount_rial_i64(amount_rial)?;
    let host = allowed_provider_host(gw.provider, gw.is_sandbox);

    if uses_local_sandbox(gw, simulate_sandbox) {
        let authority = format!(
            "{}-SBX-{}",
            gw.provider.as_str().to_uppercase(),
            &order_id.simple().to_string()[..16]
        );
        let payment_url = match gw.provider {
            PaymentGatewayProvider::Zarinpal => {
                format!("https://{host}/pg/StartPay/{authority}")
            }
            PaymentGatewayProvider::Zibal => format!("https://{host}/start/{authority}"),
            PaymentGatewayProvider::Idpay => format!("https://idpay.ir/p/ws-sandbox/{authority}"),
            PaymentGatewayProvider::Digipay => {
                format!("https://{host}/digipay/api/tickets/payment/{authority}")
            }
        };
        return Ok(GatewayInitiateResult {
            authority,
            payment_url,
        });
    }

    let client = build_safe_client(Duration::from_secs(15)).map_err(|e| e.to_string())?;
    match gw.provider {
        PaymentGatewayProvider::Zarinpal => {
            let endpoint = format!("https://{host}/pg/v4/payment/request.json");
            let mut body = json!({
                "merchant_id": gw.merchant_id,
                "amount": amount_i64,
                "currency": "IRR",
                "description": description,
                "callback_url": callback_url,
            });
            if mobile.is_some() || email.is_some() {
                body["metadata"] = json!({ "mobile": mobile, "email": email });
            }
            let resp: serde_json::Value = client
                .post(&endpoint)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("zarinpal request failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("zarinpal decode failed: {e}"))?;
            let authority = resp["data"]["authority"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "zarinpal did not return authority".to_owned())?
                .to_owned();
            Ok(GatewayInitiateResult {
                payment_url: format!("https://{host}/pg/StartPay/{authority}"),
                authority,
            })
        }
        PaymentGatewayProvider::Zibal => {
            let endpoint = format!("https://{host}/v1/request");
            let body = json!({
                "merchant": if gw.is_sandbox { "zibal" } else { gw.merchant_id.as_str() },
                "amount": amount_i64,
                "callbackUrl": callback_url,
                "description": description,
                "orderId": order_id.to_string(),
                "mobile": mobile,
            });
            let resp: serde_json::Value = client
                .post(&endpoint)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("zibal request failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("zibal decode failed: {e}"))?;
            let track_id = resp["trackId"]
                .as_i64()
                .ok_or_else(|| "zibal did not return trackId".to_owned())?;
            Ok(GatewayInitiateResult {
                authority: track_id.to_string(),
                payment_url: format!("https://{host}/start/{track_id}"),
            })
        }
        PaymentGatewayProvider::Idpay => {
            let endpoint = format!("https://{host}/v1.1/payment");
            let api_key = gw.api_secret.as_deref().unwrap_or(&gw.merchant_id);
            let body = json!({
                "order_id": order_id.to_string(),
                "amount": amount_i64,
                "callback": callback_url,
                "desc": description,
                "phone": mobile,
                "mail": email,
            });
            let resp: serde_json::Value = client
                .post(&endpoint)
                .header("X-API-KEY", api_key)
                .header("X-SANDBOX", if gw.is_sandbox { "1" } else { "0" })
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("idpay request failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("idpay decode failed: {e}"))?;
            let id = resp["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "idpay did not return payment id".to_owned())?
                .to_owned();
            let link = resp["link"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "idpay did not return redirect link".to_owned())?
                .to_owned();
            Ok(GatewayInitiateResult {
                authority: id,
                payment_url: link,
            })
        }
        PaymentGatewayProvider::Digipay => {
            let endpoint = format!("https://{host}/digipay/api/tickets/business?type=0");
            let token = gw
                .api_secret
                .as_deref()
                .ok_or_else(|| "digipay requires bearer api_secret".to_owned())?;
            let body = json!({
                "amount": amount_i64,
                "cellNumber": mobile,
                "providerId": order_id.to_string(),
                "callbackUrl": callback_url,
            });
            let resp: serde_json::Value = client
                .post(&endpoint)
                .header("Agent", "WEB")
                .header("Digipay-Version", "2022-02-02")
                .bearer_auth(token)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("digipay request failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("digipay decode failed: {e}"))?;
            let ticket = resp["ticket"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "digipay did not return ticket".to_owned())?
                .to_owned();
            let link = resp["redirectUrl"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "digipay did not return redirectUrl".to_owned())?
                .to_owned();
            Ok(GatewayInitiateResult {
                authority: ticket,
                payment_url: link,
            })
        }
    }
}

/// Verifies a callback transaction server-to-server against the gateway (or local sandbox).
pub async fn verify_gateway_payment(
    gw: &PaymentGatewaySecretRow,
    authority: &str,
    amount_rial: Money,
    order_id: Uuid,
) -> Result<GatewayVerifyResult, String> {
    let amount_i64 = amount_rial_i64(amount_rial)?;
    if uses_local_sandbox(gw, false) || authority.contains("-SBX-") {
        let short = &sha256_hex(authority)[..10].to_uppercase();
        return Ok(GatewayVerifyResult {
            verified: true,
            ref_id: Some(format!("REF-{short}")),
            card_pan_masked: Some("603799******1234".to_owned()),
        });
    }

    let host = allowed_provider_host(gw.provider, gw.is_sandbox);
    let client = build_safe_client(Duration::from_secs(15)).map_err(|e| e.to_string())?;
    match gw.provider {
        PaymentGatewayProvider::Zarinpal => {
            let endpoint = format!("https://{host}/pg/v4/payment/verify.json");
            let resp: serde_json::Value = client
                .post(&endpoint)
                .json(&json!({
                    "merchant_id": gw.merchant_id,
                    "amount": amount_i64,
                    "authority": authority,
                }))
                .send()
                .await
                .map_err(|e| format!("zarinpal verify failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("zarinpal verify decode failed: {e}"))?;
            let code = resp["data"]["code"].as_i64().unwrap_or(0);
            let verified = code == 100 || code == 101;
            let ref_id = resp["data"]["ref_id"].as_i64().map(|n| n.to_string());
            let card_pan = resp["data"]["card_pan"].as_str().map(str::to_owned);
            Ok(GatewayVerifyResult {
                verified,
                ref_id,
                card_pan_masked: card_pan,
            })
        }
        PaymentGatewayProvider::Zibal => {
            let endpoint = format!("https://{host}/v1/verify");
            let track_id = authority
                .parse::<i64>()
                .map_err(|_| "invalid zibal trackId".to_owned())?;
            let resp: serde_json::Value = client
                .post(&endpoint)
                .json(&json!({
                    "merchant": if gw.is_sandbox { "zibal" } else { gw.merchant_id.as_str() },
                    "trackId": track_id,
                }))
                .send()
                .await
                .map_err(|e| format!("zibal verify failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("zibal verify decode failed: {e}"))?;
            let res_code = resp["result"].as_i64().unwrap_or(0);
            let verified = res_code == 100 || res_code == 201;
            let ref_id = resp["refNumber"].as_i64().map(|n| n.to_string());
            let card_pan = resp["cardNumber"].as_str().map(str::to_owned);
            Ok(GatewayVerifyResult {
                verified,
                ref_id,
                card_pan_masked: card_pan,
            })
        }
        PaymentGatewayProvider::Idpay => {
            let endpoint = format!("https://{host}/v1.1/payment/verify");
            let api_key = gw.api_secret.as_deref().unwrap_or(&gw.merchant_id);
            let resp: serde_json::Value = client
                .post(&endpoint)
                .header("X-API-KEY", api_key)
                .header("X-SANDBOX", if gw.is_sandbox { "1" } else { "0" })
                .json(&json!({ "id": authority, "order_id": order_id.to_string() }))
                .send()
                .await
                .map_err(|e| format!("idpay verify failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("idpay verify decode failed: {e}"))?;
            let status = resp["status"].as_i64().unwrap_or(0);
            let verified = status == 100 || status == 101 || status == 200;
            let ref_id = resp["track_id"].as_i64().map(|n| n.to_string());
            let card_pan = resp["payment"]["card_no"].as_str().map(str::to_owned);
            Ok(GatewayVerifyResult {
                verified,
                ref_id,
                card_pan_masked: card_pan,
            })
        }
        PaymentGatewayProvider::Digipay => {
            let endpoint =
                format!("https://{host}/digipay/api/purchases/verify/{authority}?type=0");
            let token = gw
                .api_secret
                .as_deref()
                .ok_or_else(|| "digipay requires bearer api_secret".to_owned())?;
            let resp: serde_json::Value = client
                .post(&endpoint)
                .header("Agent", "WEB")
                .header("Digipay-Version", "2022-02-02")
                .bearer_auth(token)
                .send()
                .await
                .map_err(|e| format!("digipay verify failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("digipay verify decode failed: {e}"))?;
            let result_status = resp["result"]["status"].as_i64().unwrap_or(-1);
            let verified = result_status == 0;
            let ref_id = resp["trackingCode"].as_str().map(str::to_owned);
            let card_pan = resp["maskedPan"].as_str().map(str::to_owned);
            Ok(GatewayVerifyResult {
                verified,
                ref_id,
                card_pan_masked: card_pan,
            })
        }
    }
}
