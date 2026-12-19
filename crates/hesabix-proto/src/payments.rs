//! Iranian payment gateway (Zarinpal, Zibal, IDPay, DigiPay, IranDargah) DTOs and callback contracts.

use chrono::{DateTime, Utc};
use hesabix_core::ids::{
    AccountId, CurrencyId, DocumentId, FiscalYearId, PaymentGatewayId, PaymentIntentId, PersonId,
};
use hesabix_core::money::Money;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Supported Iranian payment gateway providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaymentGatewayProvider {
    /// Zarinpal REST v4 (`api.zarinpal.com` / `sandbox.zarinpal.com`).
    Zarinpal,
    /// Zibal IPG v1 (`gateway.zibal.ir`).
    Zibal,
    /// IDPay v1.1 (`api.idpay.ir`).
    Idpay,
    /// DigiPay / SnappPay-compatible merchant gateway (`api.mydigipay.com`).
    Digipay,
    /// IranDargah IPG v2 (`ipg.irandargah.com` / `sandbox.irandargah.com`).
    Irandargah,
}

impl PaymentGatewayProvider {
    /// Stable lowercase database discriminator string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zarinpal => "zarinpal",
            Self::Zibal => "zibal",
            Self::Idpay => "idpay",
            Self::Digipay => "digipay",
            Self::Irandargah => "irandargah",
        }
    }
}

/// Payment intent lifecycle status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaymentIntentStatus {
    /// Waiting for customer payment and callback verification.
    Pending,
    /// Verified server-to-server against gateway (or local sandbox) and finalized.
    Verified,
    /// Verification or payment failed.
    Failed,
    /// Cancelled by payer before completion.
    Cancelled,
    /// Expired without completion.
    Expired,
}

impl PaymentIntentStatus {
    /// Stable lowercase database discriminator string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Verified => "verified",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }
}

/// Request to configure a tenant-scoped Iranian payment gateway.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConfigurePaymentGatewayRequest {
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Display label.
    pub display_name: String,
    /// Provider merchant ID / terminal ID (prefix `sandbox-local-` enables deterministic local sandbox testing).
    pub merchant_id: String,
    /// Optional provider API key / bearer secret (never returned in GET responses).
    pub api_secret: Option<String>,
    /// Public HTTPS base URL where Hesabix server receives callbacks.
    pub callback_base_url: String,
    /// Optional shared webhook secret (never returned in GET responses).
    pub webhook_secret: Option<String>,
    /// Enable sandbox mode.
    pub is_sandbox: bool,
    /// Optional bank/cash account credited upon automatic receipt settlement.
    pub settlement_account_id: Option<AccountId>,
}

/// Public payment gateway metadata (secrets stripped / merchant ID masked).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PaymentGatewayDto {
    /// Gateway UUIDv7.
    pub id: PaymentGatewayId,
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Display label.
    pub display_name: String,
    /// Masked merchant identifier (safe for UI display).
    pub merchant_id_masked: String,
    /// Callback base URL.
    pub callback_base_url: String,
    /// Sandbox toggle.
    pub is_sandbox: bool,
    /// Active toggle.
    pub is_active: bool,
    /// Optional settlement account ID.
    pub settlement_account_id: Option<AccountId>,
    /// Creation UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Request to initiate a gateway payment intent.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InitiatePaymentRequest {
    /// Configured tenant gateway ID.
    pub gateway_id: PaymentGatewayId,
    /// Payment amount in Iranian Rials (`> 0`).
    pub amount_rial: Money,
    /// Payment description shown on gateway page.
    pub description: String,
    /// Optional invoice/journal document linked to this payment.
    pub document_id: Option<DocumentId>,
    /// Optional payer person ID.
    pub person_id: Option<PersonId>,
    /// Optional fiscal year ID required when auto-posting a receipt voucher on verify.
    pub fiscal_year_id: Option<FiscalYearId>,
    /// Optional currency ID required when auto-posting a receipt voucher on verify.
    pub currency_id: Option<CurrencyId>,
    /// Optional receivable/counterparty account credited when auto-posting receipt.
    pub counterparty_account_id: Option<AccountId>,
    /// Optional payer mobile number.
    pub mobile: Option<String>,
    /// Optional payer email address.
    pub email: Option<String>,
    /// When `true` on a sandbox gateway, uses deterministic local simulation without outbound HTTP.
    pub simulate_sandbox: Option<bool>,
}

/// Payment intent state returned by initiate/list/get endpoints.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PaymentIntentDto {
    /// Intent UUIDv7.
    pub id: PaymentIntentId,
    /// Gateway ID.
    pub gateway_id: PaymentGatewayId,
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Amount in Rials.
    pub amount_rial: Money,
    /// Gateway-issued authority / track ID / ticket.
    pub authority: String,
    /// Lifecycle status.
    pub status: PaymentIntentStatus,
    /// Bank reference / tracking number once verified.
    pub ref_id: Option<String>,
    /// Masked card PAN (`603799******1234`).
    pub card_pan_masked: Option<String>,
    /// Customer redirect URL.
    pub payment_url: String,
    /// Full callback URL (including HMAC/random verification token).
    pub callback_url: String,
    /// Auto-posted receipt journal document ID if settled.
    pub settled_document_id: Option<DocumentId>,
    /// Description.
    pub description: String,
    /// Creation timestamp.
    pub created_at: DateTime<Utc>,
    /// Verification timestamp.
    pub verified_at: Option<DateTime<Utc>>,
}

/// Response returned after processing an inbound gateway callback or webhook.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PaymentCallbackResultDto {
    /// Intent UUIDv7.
    pub intent_id: PaymentIntentId,
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Gateway authority / track ID.
    pub authority: String,
    /// Resulting status.
    pub status: PaymentIntentStatus,
    /// True if this callback was an idempotent replay of an already-verified intent.
    pub already_verified: bool,
    /// Reference ID (if verified).
    pub ref_id: Option<String>,
    /// Masked card PAN (if provided by gateway).
    pub card_pan_masked: Option<String>,
    /// Auto-posted receipt journal document ID (if settled).
    pub settled_document_id: Option<DocumentId>,
}
