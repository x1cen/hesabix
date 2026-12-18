//! Core accounting domain entities and enums shared across server and offline clients.

use crate::error::DomainError;
use crate::ids::CurrencyId;
use crate::money::CurrencyRounding;
use crate::text::normalize_digits;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Classification of a tenant business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BusinessType {
    /// Registered company.
    Company,
    /// Small retail shop.
    Shop,
    /// Commercial store.
    Store,
    /// Union or guild.
    Union,
    /// Club or association.
    Club,
    /// Institute.
    Institute,
    /// Individual / freelancer.
    Individual,
}

/// Economic sector of a business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BusinessField {
    /// Manufacturing.
    Manufacturing,
    /// Trading / distribution.
    Trading,
    /// Service provider.
    Service,
    /// Other sector.
    Other,
}

/// Inventory costing valuation method scoped per fiscal year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum InventoryValuationMethod {
    /// First-In, First-Out.
    #[default]
    Fifo,
    /// Last-In, First-Out.
    Lifo,
    /// Moving weighted average cost.
    WeightedAverage,
}

/// Policy when an outbound inventory posting would push stock below zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum InventoryNegativePolicy {
    /// Reject outbound postings causing negative stock (default safe mode).
    #[default]
    Block,
    /// Allow posting while flagging warning metadata.
    Warn,
    /// Allow silently.
    Allow,
}

/// Currency metadata and rounding rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Currency {
    /// Unique currency identifier.
    pub id: CurrencyId,
    /// ISO or local short code (e.g., `IRR`, `IRT`, `USD`, `EUR`).
    pub code: String,
    /// Display title.
    pub title: String,
    /// Symbol (e.g., `﷼`, `$`).
    pub symbol: String,
    /// Number of decimal places (`0` for IRR/Toman, `2` for USD/EUR).
    pub decimal_places: u32,
    /// Whether monetary calculations round to `decimal_places`.
    pub round_monetary_amounts: bool,
    /// Explicit rounding strategy.
    pub rounding_strategy: CurrencyRounding,
}

impl Currency {
    /// Evaluates the multi-currency gate (`MC = ON` iff at least one secondary currency exists).
    #[must_use]
    pub const fn is_multi_currency(secondary_currency_count: usize) -> bool {
        secondary_currency_count > 0
    }
}

/// Accounting period definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FiscalYear {
    /// Title of the period (e.g., "1405").
    pub title: String,
    /// Inclusive start date (UTC Gregorian).
    pub start_date: NaiveDate,
    /// Inclusive end date (UTC Gregorian).
    pub end_date: NaiveDate,
    /// Whether the period is closed to new postings.
    pub is_closed: bool,
    /// Inventory costing method for this fiscal year.
    pub inventory_valuation_method: InventoryValuationMethod,
}

impl FiscalYear {
    /// Validates that `date` falls within this fiscal year and the period is open.
    pub fn ensure_open_for_date(&self, date: NaiveDate) -> Result<(), DomainError> {
        if self.is_closed {
            return Err(DomainError::FiscalYearClosed);
        }
        if date < self.start_date || date > self.end_date {
            return Err(DomainError::DateOutsideFiscalYear {
                date: date.to_string(),
                start: self.start_date.to_string(),
                end: self.end_date.to_string(),
            });
        }
        Ok(())
    }
}

/// Top-level accounting classification of an account node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AccountType {
    /// Asset account (normal debit).
    Asset,
    /// Liability account (normal credit).
    Liability,
    /// Equity account (normal credit).
    Equity,
    /// Revenue / income account (normal credit).
    Revenue,
    /// Expense / COGS account (normal debit).
    Expense,
}

/// Counterparty role assigned to a `Person`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PersonType {
    /// Customer.
    Customer,
    /// Marketer.
    Marketer,
    /// Employee.
    Employee,
    /// Supplier.
    Supplier,
    /// Business partner.
    Partner,
    /// Salesperson.
    Seller,
    /// Shareholder.
    Shareholder,
}

/// Catalog entry classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProductItemType {
    /// Physical tracked inventory item.
    Product,
    /// Non-stocked service item.
    Service,
}

/// Warehouse movement document kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum WarehouseDocType {
    /// Inbound receipt.
    Receipt,
    /// Outbound issue.
    Issue,
    /// Warehouse-to-warehouse transfer.
    Transfer,
    /// Finished goods production inbound.
    ProductionIn,
    /// Raw materials production outbound.
    ProductionOut,
    /// Stock count adjustment.
    Adjustment,
}

/// Lifecycle state of a warehouse document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum WarehouseDocStatus {
    /// Editable draft.
    #[default]
    Draft,
    /// Committed to stock ledger.
    Posted,
    /// Cancelled voucher.
    Cancelled,
}

/// Lifecycle state of a receivable/payable check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Registered in vault/portfolio.
    #[default]
    InHand,
    /// Deposited to bank for clearing.
    Deposited,
    /// Cleared successfully.
    Cleared,
    /// Bounced / returned.
    Bounced,
    /// Endorsed to a third party.
    Endorsed,
    /// Cancelled.
    Cancelled,
}

/// Direction of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CheckDirection {
    /// Receivable check from customer.
    Receivable,
    /// Payable check issued by business.
    Payable,
}

/// Validated 16-digit Iranian Sayad check identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SayadCode(String);

impl SayadCode {
    /// Parses and validates a 16-digit Sayad code (accepts Persian/Arabic numerals).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let normalized = normalize_digits(raw.trim());
        if normalized.len() != 16 || !normalized.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DomainError::InvalidSayadCode(raw.to_owned()));
        }
        Ok(Self(normalized))
    }

    /// Returns the normalized 16-digit ASCII string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SayadCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SayadCode {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sayad_validation_accepts_persian_digits() -> Result<(), DomainError> {
        let code = SayadCode::parse("۱۲۳۴۵۶۷۸۹۰۱۲۳۴۵۶")?;
        assert_eq!(code.as_str(), "1234567890123456");
        assert!(SayadCode::parse("12345").is_err());
        assert!(SayadCode::parse("123456789012345a").is_err());
        assert!(!Currency::is_multi_currency(0));
        assert!(Currency::is_multi_currency(1));
        Ok(())
    }
}
