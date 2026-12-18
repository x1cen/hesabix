//! Exhaustive bilingual (`fa` RTL / `en` LTR) message catalog.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Supported UI and API locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    /// Persian (Farsi), Right-to-Left.
    #[default]
    Fa,
    /// English, Left-to-Right.
    En,
}

impl Locale {
    /// Parses an `Accept-Language` header, defaulting to Persian (`Fa`).
    #[must_use]
    pub fn from_accept_language(header: Option<&str>) -> Self {
        match header {
            Some(h) if h.to_ascii_lowercase().starts_with("en") => Self::En,
            _ => Self::Fa,
        }
    }

    /// Returns HTML `dir` attribute (`rtl` or `ltr`).
    #[must_use]
    pub const fn dir(self) -> &'static str {
        match self {
            Self::Fa => "rtl",
            Self::En => "ltr",
        }
    }

    /// Returns BCP-47 language tag.
    #[must_use]
    pub const fn lang_tag(self) -> &'static str {
        match self {
            Self::Fa => "fa",
            Self::En => "en",
        }
    }
}

/// Exhaustive compile-time checked translation keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MessageKey {
    /// Generic internal server error.
    InternalError,
    /// Request validation failed.
    ValidationError,
    /// Authentication required or token invalid.
    Unauthorized,
    /// Missing permission or tenant membership.
    Forbidden,
    /// Resource not found.
    NotFound,
    /// Conflict (duplicate code, stale version, closed period).
    Conflict,
    /// Rate limit exceeded or IP blocked by firewall.
    RateLimited,
    /// Invalid login credentials.
    InvalidCredentials,
    /// Membership expired or revoked.
    MembershipRevoked,
    /// Double-entry balance mismatch.
    UnbalancedDocument,
    /// Fiscal year closed.
    FiscalYearClosed,
    /// Insufficient warehouse stock.
    InsufficientStock,
    /// Application title.
    AppTitle,
    /// Navigation label: Dashboard.
    NavDashboard,
    /// Navigation label: Accounts.
    NavAccounts,
    /// Navigation label: Persons.
    NavPersons,
    /// Navigation label: Products.
    NavProducts,
    /// Navigation label: Warehouses.
    NavWarehouses,
    /// Navigation label: Invoices.
    NavInvoices,
    /// Navigation label: Quick Sale POS.
    NavQuickSale,
    /// Navigation label: Treasury.
    NavTreasury,
    /// Navigation label: Journal Documents.
    NavJournalDocs,
    /// Navigation label: Reports.
    NavReports,
    /// Navigation label: Settings & Sync.
    NavSettingsSync,
    /// Sync status: online and synced.
    SyncOnlineIdle,
    /// Sync status: offline with queued changes.
    SyncOfflinePending,
    /// Sync status: currently syncing.
    SyncInProgress,
    /// Sync status: conflicts awaiting review.
    SyncConflictsPending,
    /// Manual sync trigger button.
    ActionSyncNow,
    /// Voluntary logout warning when local ops are pending.
    LogoutUnsyncedWarning,
    /// Provisional offline number badge label.
    ProvisionalBadge,
}

impl MessageKey {
    /// Translates the key cleanly for `locale` with zero missing-key panics.
    #[must_use]
    pub const fn text(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::InternalError, Locale::Fa) => "خطای داخلی سرور رخ داد.",
            (Self::InternalError, Locale::En) => "An internal server error occurred.",
            (Self::ValidationError, Locale::Fa) => "داده‌های ارسالی نامعتبر است.",
            (Self::ValidationError, Locale::En) => "Request validation failed.",
            (Self::Unauthorized, Locale::Fa) => "احراز هویت الزامی است.",
            (Self::Unauthorized, Locale::En) => "Authentication is required.",
            (Self::Forbidden, Locale::Fa) => "شما دسترسی لازم برای این عملیات را ندارید.",
            (Self::Forbidden, Locale::En) => "You do not have permission for this action.",
            (Self::NotFound, Locale::Fa) => "مورد درخواستی یافت نشد.",
            (Self::NotFound, Locale::En) => "The requested resource was not found.",
            (Self::Conflict, Locale::Fa) => "تعارض در ثبت اطلاعات وجود دارد.",
            (Self::Conflict, Locale::En) => "A conflict occurred while applying the change.",
            (Self::RateLimited, Locale::Fa) => "تعداد درخواست‌ها بیش از حد مجاز است.",
            (Self::RateLimited, Locale::En) => "Too many requests; access temporarily restricted.",
            (Self::InvalidCredentials, Locale::Fa) => "نام کاربری یا رمز عبور نادرست است.",
            (Self::InvalidCredentials, Locale::En) => "Invalid credentials.",
            (Self::MembershipRevoked, Locale::Fa) => {
                "عضویت شما در این کسب‌وکار منقضی یا لغو شده است."
            }
            (Self::MembershipRevoked, Locale::En) => {
                "Your membership in this business has expired or been revoked."
            }
            (Self::UnbalancedDocument, Locale::Fa) => "جمع بدهکار و بستانکار سند تراز نیست.",
            (Self::UnbalancedDocument, Locale::En) => "Document debits and credits do not balance.",
            (Self::FiscalYearClosed, Locale::Fa) => "سال مالی انتخاب‌شده بسته شده است.",
            (Self::FiscalYearClosed, Locale::En) => "The selected fiscal year is closed.",
            (Self::InsufficientStock, Locale::Fa) => "موجودی انبار کافی نیست.",
            (Self::InsufficientStock, Locale::En) => "Insufficient warehouse stock.",
            (Self::AppTitle, Locale::Fa) => "حسابیکس",
            (Self::AppTitle, Locale::En) => "Hesabix",
            (Self::NavDashboard, Locale::Fa) => "داشبورد",
            (Self::NavDashboard, Locale::En) => "Dashboard",
            (Self::NavAccounts, Locale::Fa) => "سرفصل حساب‌ها",
            (Self::NavAccounts, Locale::En) => "Chart of Accounts",
            (Self::NavPersons, Locale::Fa) => "اشخاص",
            (Self::NavPersons, Locale::En) => "Persons",
            (Self::NavProducts, Locale::Fa) => "کالاها و خدمات",
            (Self::NavProducts, Locale::En) => "Products & Services",
            (Self::NavWarehouses, Locale::Fa) => "انبار",
            (Self::NavWarehouses, Locale::En) => "Warehouses",
            (Self::NavInvoices, Locale::Fa) => "فاکتورها",
            (Self::NavInvoices, Locale::En) => "Invoices",
            (Self::NavQuickSale, Locale::Fa) => "فروش سریع",
            (Self::NavQuickSale, Locale::En) => "Quick Sale POS",
            (Self::NavTreasury, Locale::Fa) => "خزانه‌داری",
            (Self::NavTreasury, Locale::En) => "Treasury",
            (Self::NavJournalDocs, Locale::Fa) => "اسناد حسابداری",
            (Self::NavJournalDocs, Locale::En) => "Journal Documents",
            (Self::NavReports, Locale::Fa) => "گزارش‌ها",
            (Self::NavReports, Locale::En) => "Reports",
            (Self::NavSettingsSync, Locale::Fa) => "تنظیمات و همگام‌سازی",
            (Self::NavSettingsSync, Locale::En) => "Settings & Sync",
            (Self::SyncOnlineIdle, Locale::Fa) => "آنلاین — همگام",
            (Self::SyncOnlineIdle, Locale::En) => "Online — Synced",
            (Self::SyncOfflinePending, Locale::Fa) => "آفلاین — تغییرات در صف ارسال",
            (Self::SyncOfflinePending, Locale::En) => "Offline — Changes queued",
            (Self::SyncInProgress, Locale::Fa) => "در حال همگام‌سازی...",
            (Self::SyncInProgress, Locale::En) => "Syncing...",
            (Self::SyncConflictsPending, Locale::Fa) => "تعارض نیازمند بررسی",
            (Self::SyncConflictsPending, Locale::En) => "Conflicts awaiting review",
            (Self::ActionSyncNow, Locale::Fa) => "همگام‌سازی اکنون",
            (Self::ActionSyncNow, Locale::En) => "Sync Now",
            (Self::LogoutUnsyncedWarning, Locale::Fa) => {
                "تغییرات همگام‌نشده وجود دارد؛ پیش از خروج همگام‌سازی کنید."
            }
            (Self::LogoutUnsyncedWarning, Locale::En) => {
                "Unsynced changes exist; sync before logging out."
            }
            (Self::ProvisionalBadge, Locale::Fa) => "شماره موقت آفلاین",
            (Self::ProvisionalBadge, Locale::En) => "Provisional Offline",
        }
    }
}
