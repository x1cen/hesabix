//! Core accounting Pre-Beta client routes, headless viewmodels, and offline-first UX logic.

use hesabix_core::calendar::CalendarType;
use hesabix_core::error::DomainError;
use hesabix_core::ids::{DocumentId, PersonId};
use hesabix_core::money::Money;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use hesabix_proto::accounting::PersonDto;
use hesabix_proto::i18n::{Locale, MessageKey};
use hesabix_proto::sync::{ConflictResolution, SyncConflictDto};
use hesabix_sync::SyncStatus;
use hesabix_sync::conflicts;
use serde::{Deserialize, Serialize};

/// All Core Accounting Pre-Beta navigation screens (`Plans 007 & 008`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppScreen {
    /// Server URL + login/register + headless vault passphrase setup.
    Auth,
    /// Business switcher & member status.
    BusinessSwitcher,
    /// Cached offline KPI dashboard.
    Dashboard,
    /// Chart of Accounts tree.
    Accounts,
    /// Persons & groups (FTS5 searchable).
    Persons,
    /// Products & services catalog (FTS5 searchable).
    Products,
    /// Warehouses & stock documents.
    Warehouses,
    /// Sales/purchase invoices with provisional offline badges.
    Invoices,
    /// Touch/keyboard Quick Sale POS.
    QuickSale,
    /// Bank accounts, cash registers, petty cash & Sayad checks.
    Treasury,
    /// Manual double-entry journal editor.
    JournalDocs,
    /// Trial Balance, Account Ledger & Kardex reports.
    Reports,
    /// Language, theme, calendar, local PIN lock & Sync Inspector.
    SettingsSync,
}

impl AppScreen {
    /// Navigation label key for this screen.
    #[must_use]
    pub const fn title_key(self) -> Option<MessageKey> {
        match self {
            Self::Auth | Self::BusinessSwitcher => None,
            Self::Dashboard => Some(MessageKey::NavDashboard),
            Self::Accounts => Some(MessageKey::NavAccounts),
            Self::Persons => Some(MessageKey::NavPersons),
            Self::Products => Some(MessageKey::NavProducts),
            Self::Warehouses => Some(MessageKey::NavWarehouses),
            Self::Invoices => Some(MessageKey::NavInvoices),
            Self::QuickSale => Some(MessageKey::NavQuickSale),
            Self::Treasury => Some(MessageKey::NavTreasury),
            Self::JournalDocs => Some(MessageKey::NavJournalDocs),
            Self::Reports => Some(MessageKey::NavReports),
            Self::SettingsSync => Some(MessageKey::NavSettingsSync),
        }
    }
}

/// Complete observable client state shared across Android, Windows, and Linux shells.
#[derive(Debug, Clone)]
pub struct AppViewState {
    /// Active UI locale (`fa` RTL default).
    pub locale: Locale,
    /// Active calendar display preference.
    pub calendar: CalendarType,
    /// Active screen.
    pub screen: AppScreen,
    /// Whether business has secondary currencies (`MC = OFF` hides FX fields per `R-03`).
    pub is_multi_currency: bool,
    /// Live sync engine status.
    pub sync_status: SyncStatus,
    /// Open quarantined sync conflicts.
    pub conflicts: Vec<SyncConflictDto>,
}

impl Default for AppViewState {
    fn default() -> Self {
        Self {
            locale: Locale::Fa,
            calendar: CalendarType::Jalali,
            screen: AppScreen::Dashboard,
            is_multi_currency: false,
            sync_status: SyncStatus::Offline { pending_ops: 0 },
            conflicts: Vec::new(),
        }
    }
}

impl AppViewState {
    /// Returns localized banner text summarizing sync status.
    #[must_use]
    pub fn sync_banner_text(&self) -> String {
        match &self.sync_status {
            SyncStatus::OnlineIdle { .. } => {
                MessageKey::SyncOnlineIdle.text(self.locale).to_owned()
            }
            SyncStatus::Offline { pending_ops } => {
                format!(
                    "{} ({pending_ops})",
                    MessageKey::SyncOfflinePending.text(self.locale)
                )
            }
            SyncStatus::Syncing { .. } => MessageKey::SyncInProgress.text(self.locale).to_owned(),
            SyncStatus::ConflictsPending { count } => {
                format!(
                    "{} ({count})",
                    MessageKey::SyncConflictsPending.text(self.locale)
                )
            }
            SyncStatus::Backoff { last_error, .. } => format!("Retry pending: {last_error}"),
            SyncStatus::AuthRequired => MessageKey::Unauthorized.text(self.locale).to_owned(),
            SyncStatus::MembershipRevoked => {
                MessageKey::MembershipRevoked.text(self.locale).to_owned()
            }
        }
    }
}

/// Parses a localized Persian/Arabic/ASCII monetary form field strictly via `Decimal`.
pub fn parse_money_field(input: &str, decimal_places: u32) -> Result<Money, DomainError> {
    let m = Money::parse_localized(input)?;
    Ok(m.round_dp_with(
        decimal_places,
        hesabix_core::money::CurrencyRounding::HalfAwayFromZero,
    ))
}

/// Result of checking whether a voluntary logout is safe (`R-19`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogoutCheck {
    /// Zero unsynced operations — safe to wipe vault immediately.
    SafeToWipe,
    /// Unsynced changes exist — UI must warn and require explicit user confirmation.
    WarnUnsynced {
        /// Pending queued outbox operations.
        pending_ops: i64,
    },
}

/// Checks local outbox before voluntary logout so offline work is never silently lost (`R-19`).
pub fn check_voluntary_logout(
    vault: &LocalVault,
) -> Result<LogoutCheck, hesabix_local_db::LocalDbError> {
    let pending = repo::pending_outbox_count(vault)?;
    if pending > 0 {
        Ok(LogoutCheck::WarnUnsynced {
            pending_ops: pending,
        })
    } else {
        Ok(LogoutCheck::SafeToWipe)
    }
}

/// Headless offline action: create a customer/supplier locally and queue sync.
pub fn action_create_person_offline(
    vault: &LocalVault,
    code: &str,
    alias_name: &str,
    person_types: Vec<hesabix_core::entities::PersonType>,
) -> Result<(PersonId, hesabix_core::ids::OpId), hesabix_local_db::LocalDbError> {
    let id = PersonId::new_v7();
    let dto = PersonDto {
        id,
        person_group_id: None,
        code: code.trim().to_owned(),
        alias_name: alias_name.trim().to_owned(),
        person_types,
        phone: None,
        email: None,
        address: None,
        national_id: None,
        version: 0,
    };
    let op = repo::create_person_local(vault, &dto, None)?;
    Ok((id, op))
}

/// Headless offline action: post a Quick Sale / Invoice locally with an `OFF-...` badge.
pub fn action_create_invoice_offline(
    vault: &LocalVault,
    fiscal_year_id: &str,
    currency_id: &str,
    document_date: &str,
    total_text: &str,
    decimal_places: u32,
) -> Result<(DocumentId, String), Box<dyn std::error::Error>> {
    let total = parse_money_field(total_text, decimal_places)?;
    let doc_id = DocumentId::new_v7();
    let (_op, prov) = repo::create_document_offline(
        vault,
        repo::NewOfflineDocument {
            doc_id,
            fiscal_year_id,
            currency_id,
            document_date,
            document_type: "invoice_sales",
            description: Some("quick sale offline"),
            payload: serde_json::json!({ "total": total.to_normalized_string() }),
            depends_on: None,
        },
    )?;
    Ok((doc_id, prov))
}

/// Resolves a conflict in the Conflict Review Drawer.
pub fn action_resolve_conflict(
    vault: &LocalVault,
    conflict_id: &str,
    resolution: ConflictResolution,
) -> Result<(), hesabix_sync::SyncError> {
    conflicts::resolve_local(vault, conflict_id, resolution)
}

/// Headless offline action: create a product/service locally and queue sync.
pub fn action_create_product_offline(
    vault: &LocalVault,
    code: &str,
    name: &str,
    sale_price_text: &str,
    decimal_places: u32,
) -> Result<
    (
        hesabix_core::ids::ProductId,
        Option<hesabix_core::ids::OpId>,
    ),
    Box<dyn std::error::Error>,
> {
    let id = hesabix_core::ids::ProductId::new_v7();
    let sale_price = parse_money_field(sale_price_text, decimal_places)?;
    let dto = hesabix_proto::accounting::ProductDto {
        id,
        category_id: None,
        code: code.trim().to_owned(),
        name: name.trim().to_owned(),
        item_type: hesabix_core::entities::ProductItemType::Product,
        sale_price,
        purchase_price: Money::ZERO,
        barcode: None,
        unit: "unit".to_owned(),
        version: 0,
    };
    let op = repo::upsert_product_local(vault, &dto, true)?;
    Ok((id, op))
}

/// Validates a manual journal entry's `(account_code, debit_text, credit_text)` rows using exact `Decimal` math.
pub fn validate_manual_journal_lines(
    lines: &[(String, String, String)],
) -> Result<(Money, Money), DomainError> {
    if lines.is_empty() {
        return Err(DomainError::EmptyDocument);
    }
    let mut total_debit = Money::ZERO;
    let mut total_credit = Money::ZERO;
    for (acct, dr_txt, cr_txt) in lines {
        if acct.trim().is_empty() {
            return Err(DomainError::Validation(
                "account code is required".to_owned(),
            ));
        }
        let dr = if dr_txt.trim().is_empty() {
            Money::ZERO
        } else {
            Money::parse_localized(dr_txt)?
        };
        let cr = if cr_txt.trim().is_empty() {
            Money::ZERO
        } else {
            Money::parse_localized(cr_txt)?
        };
        total_debit = total_debit.checked_add(dr)?;
        total_credit = total_credit.checked_add(cr)?;
    }
    if total_debit.value() <= rust_decimal::Decimal::ZERO {
        return Err(DomainError::Validation(
            "journal entry total must be positive".to_owned(),
        ));
    }
    if total_debit != total_credit {
        return Err(DomainError::UnbalancedDocument {
            debit: total_debit.value(),
            credit: total_credit.value(),
        });
    }
    Ok((total_debit, total_credit))
}

/// Exports local documents to formula-safe CSV with a path-traversal-sanitized filename (`S5 I4`).
pub fn action_export_documents_csv(
    vault: &LocalVault,
    raw_filename: &str,
) -> Result<(String, String), hesabix_local_db::LocalDbError> {
    let safe_name = crate::security::sanitize_export_filename(raw_filename, "csv");
    let docs = repo::list_documents_local(vault, 200)?;
    let mut csv = String::from("id,code,provisional_code,date,type,description,total,sync_state\n");
    for d in docs {
        let row = [
            crate::security::escape_csv_cell(&d.id),
            crate::security::escape_csv_cell(d.code.as_deref().unwrap_or("")),
            crate::security::escape_csv_cell(d.provisional_code.as_deref().unwrap_or("")),
            crate::security::escape_csv_cell(&d.document_date),
            crate::security::escape_csv_cell(&d.document_type),
            crate::security::escape_csv_cell(d.description.as_deref().unwrap_or("")),
            crate::security::escape_csv_cell(&d.total_display),
            crate::security::escape_csv_cell(&d.sync_state),
        ]
        .join(",");
        csv.push_str(&row);
        csv.push('\n');
    }
    Ok((safe_name, csv))
}

/// Formats a local offline receipt text block honoring RTL/BiDi and provisional code labeling.
#[must_use]
pub fn format_offline_receipt(
    locale: Locale,
    canonical_or_provisional: &str,
    is_synced: bool,
    total: Money,
) -> String {
    let title = MessageKey::AppTitle.text(locale);
    let badge = if is_synced {
        ""
    } else {
        MessageKey::ProvisionalBadge.text(locale)
    };
    format!(
        "{title} | {} | {} {badge}",
        crate::security::wrap_bdi_ltr(canonical_or_provisional),
        crate::security::wrap_bdi_ltr(&total.to_normalized_string())
    )
}
