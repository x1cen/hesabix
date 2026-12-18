//! Domain errors for Hesabix v2 core accounting and offline sync rules.

use rust_decimal::Decimal;
use thiserror::Error;

/// Canonical domain error type returned across all `hesabix-core` operations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DomainError {
    /// Checked decimal arithmetic overflowed or underflowed.
    #[error("arithmetic overflow")]
    ArithmeticOverflow,

    /// Division by zero in exchange rate or weighted average calculation.
    #[error("division by zero")]
    DivisionByZero,

    /// Monetary, quantity, or rate string could not be parsed cleanly.
    #[error("invalid decimal value: {0}")]
    InvalidDecimal(String),

    /// Currency scale or negative-value validation failed.
    #[error("invalid amount: {0}")]
    InvalidAmount(String),

    /// Exchange rate must be strictly positive.
    #[error("invalid exchange rate: {0}")]
    InvalidExchangeRate(Decimal),

    /// Journal document has no lines.
    #[error("journal document must contain at least one line")]
    EmptyDocument,

    /// Journal document line has invalid debit/credit combination.
    #[error("invalid document line at index {index}: {reason}")]
    InvalidLine {
        /// Zero-based line index.
        index: usize,
        /// Human-readable cause.
        reason: String,
    },

    /// Journal document debits and credits do not balance in document currency.
    #[error("unbalanced document currency: debit={debit}, credit={credit}")]
    UnbalancedDocument {
        /// Sum of debits.
        debit: Decimal,
        /// Sum of credits.
        credit: Decimal,
    },

    /// Journal document debits and credits do not balance in base currency.
    #[error("unbalanced base currency: debit_base={debit_base}, credit_base={credit_base}")]
    UnbalancedBaseCurrency {
        /// Sum of base debits.
        debit_base: Decimal,
        /// Sum of base credits.
        credit_base: Decimal,
    },

    /// Single-currency business attempted to post with non-unit exchange rate.
    #[error("single-currency business requires exchange rate 1, got {0}")]
    MultiCurrencyDisabled(Decimal),

    /// Document date falls outside the fiscal year range.
    #[error("document date {date} is outside fiscal year [{start}, {end}]")]
    DateOutsideFiscalYear {
        /// Document ISO date.
        date: String,
        /// Fiscal year start ISO date.
        start: String,
        /// Fiscal year end ISO date.
        end: String,
    },

    /// Fiscal year is closed and rejects new postings.
    #[error("fiscal year is closed")]
    FiscalYearClosed,

    /// Inventory issue would make stock negative under strict policy.
    #[error(
        "insufficient stock for product {product_id}: available={available}, requested={requested}"
    )]
    InsufficientStock {
        /// Product UUID string.
        product_id: String,
        /// Current available quantity.
        available: Decimal,
        /// Requested outbound quantity.
        requested: Decimal,
    },

    /// Invalid Jalali calendar date.
    #[error("invalid Jalali date: {year:04}/{month:02}/{day:02}")]
    InvalidJalaliDate {
        /// Jalali year.
        year: i32,
        /// Jalali month (1..=12).
        month: u32,
        /// Jalali day (1..=31).
        day: u32,
    },

    /// Invalid Gregorian calendar date.
    #[error("invalid Gregorian date: {year:04}-{month:02}-{day:02}")]
    InvalidGregorianDate {
        /// Gregorian year.
        year: i32,
        /// Gregorian month (1..=12).
        month: u32,
        /// Gregorian day (1..=31).
        day: u32,
    },

    /// Invalid provisional offline code format.
    #[error("invalid provisional code: {0}")]
    InvalidProvisionalCode(String),

    /// Invalid Iranian Sayad check identifier (must be 16 ASCII digits).
    #[error("invalid Sayad code: {0}")]
    InvalidSayadCode(String),

    /// Invalid HLC string representation.
    #[error("invalid HLC timestamp: {0}")]
    InvalidHlc(String),

    /// Missing required permission flag.
    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// Invalid entity lifecycle transition.
    #[error("invalid state transition: {0}")]
    InvalidTransition(String),

    /// Generic validation error.
    #[error("validation error: {0}")]
    Validation(String),
}
