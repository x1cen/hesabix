//! Document numbering rules and immutable provisional offline codes.

use crate::calendar::{CalendarType, JalaliDate};
use crate::error::DomainError;
use chrono::Datelike;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Reset cadence for sequential document numbering counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ResetPeriod {
    /// Never reset automatically.
    #[default]
    Never,
    /// Reset each calendar year (Gregorian or Jalali per setting).
    Yearly,
    /// Reset each calendar month.
    Monthly,
    /// Reset each day.
    Daily,
}

/// Per-`(business_id, document_type)` numbering configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentNumberingSetting {
    /// Document type key (e.g., `invoice_sales`, `receipt`, `journal`).
    pub document_type: String,
    /// Optional prefix (e.g., `INV`, `RC`, `PY`).
    pub prefix: Option<String>,
    /// Whether to include a date segment.
    pub include_date: bool,
    /// Calendar used for the date segment and reset buckets.
    pub calendar_type: CalendarType,
    /// Separator string between segments (e.g., `-`).
    pub separator: String,
    /// Initial counter value.
    pub start_number: u64,
    /// Zero-padding width for the sequential number.
    pub number_padding: usize,
    /// Counter reset period.
    pub reset_period: ResetPeriod,
    /// Whether active.
    pub is_active: bool,
}

impl DocumentNumberingSetting {
    /// Computes the counter bucket key for `date` according to `reset_period` and `calendar_type`.
    pub fn bucket_key(&self, date: NaiveDate) -> Result<String, DomainError> {
        let (y, m, d) = match self.calendar_type {
            CalendarType::Gregorian => (date.year(), date.month(), date.day()),
            CalendarType::Jalali => {
                let j = JalaliDate::from_gregorian(date)?;
                (j.year, j.month, j.day)
            }
        };
        Ok(match self.reset_period {
            ResetPeriod::Never => "all".to_owned(),
            ResetPeriod::Yearly => format!("{y:04}"),
            ResetPeriod::Monthly => format!("{y:04}{m:02}"),
            ResetPeriod::Daily => format!("{y:04}{m:02}{d:02}"),
        })
    }

    /// Formats a canonical sequential code (e.g., `INV-14050927-0001`).
    pub fn format_code(&self, date: NaiveDate, sequence: u64) -> Result<String, DomainError> {
        let mut parts: Vec<String> = Vec::with_capacity(3);
        if let Some(prefix) = &self.prefix {
            let trimmed = prefix.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_owned());
            }
        }
        if self.include_date {
            let date_part = match self.calendar_type {
                CalendarType::Gregorian => {
                    format!("{:04}{:02}{:02}", date.year(), date.month(), date.day())
                }
                CalendarType::Jalali => {
                    let j = JalaliDate::from_gregorian(date)?;
                    format!("{:04}{:02}{:02}", j.year, j.month, j.day)
                }
            };
            parts.push(date_part);
        }
        let width = self.number_padding.clamp(1, 12);
        parts.push(format!("{sequence:0width$}"));
        Ok(parts.join(&self.separator))
    }
}

/// Immutable provisional document code assigned offline (`OFF-<DEVICE_SHORT>-<SEQ>`).
/// Preserved forever in `document_code_mappings` even after canonical remap (`R-17`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProvisionalCode {
    /// Short uppercase alphanumeric device tag (4–8 chars).
    pub device_short: String,
    /// Local monotonic per-device sequence number.
    pub local_seq: u64,
}

impl ProvisionalCode {
    /// Constructs a validated provisional offline code.
    pub fn new(device_short: &str, local_seq: u64) -> Result<Self, DomainError> {
        let tag = device_short.trim().to_ascii_uppercase();
        if !(4..=8).contains(&tag.len()) || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(DomainError::InvalidProvisionalCode(device_short.to_owned()));
        }
        if local_seq == 0 {
            return Err(DomainError::InvalidProvisionalCode(
                "sequence must be >= 1".to_owned(),
            ));
        }
        Ok(Self {
            device_short: tag,
            local_seq,
        })
    }

    /// Formats into the canonical wire/display badge `OFF-<DEVICE>-<SEQ:06>`.
    #[must_use]
    pub fn format_badge(&self) -> String {
        format!("OFF-{}-{:06}", self.device_short, self.local_seq)
    }
}

impl fmt::Display for ProvisionalCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_badge())
    }
}

impl FromStr for ProvisionalCode {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.trim().split('-');
        let prefix = parts
            .next()
            .ok_or_else(|| DomainError::InvalidProvisionalCode(s.to_owned()))?;
        let device = parts
            .next()
            .ok_or_else(|| DomainError::InvalidProvisionalCode(s.to_owned()))?;
        let seq_s = parts
            .next()
            .ok_or_else(|| DomainError::InvalidProvisionalCode(s.to_owned()))?;
        if prefix != "OFF" || parts.next().is_some() {
            return Err(DomainError::InvalidProvisionalCode(s.to_owned()));
        }
        let seq = seq_s
            .parse::<u64>()
            .map_err(|_| DomainError::InvalidProvisionalCode(s.to_owned()))?;
        Self::new(device, seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_and_provisional_codes() -> Result<(), DomainError> {
        let setting = DocumentNumberingSetting {
            document_type: "invoice_sales".to_owned(),
            prefix: Some("INV".to_owned()),
            include_date: true,
            calendar_type: CalendarType::Jalali,
            separator: "-".to_owned(),
            start_number: 1,
            number_padding: 4,
            reset_period: ResetPeriod::Yearly,
            is_active: true,
        };
        let d = NaiveDate::from_ymd_opt(2026, 12, 18)
            .ok_or(DomainError::Validation("invalid test date".to_owned()))?;
        let code = setting.format_code(d, 42)?;
        assert_eq!(code, "INV-14050927-0042");
        assert_eq!(setting.bucket_key(d)?, "1405");

        let prov = ProvisionalCode::new("a1b2c3", 7)?;
        assert_eq!(prov.to_string(), "OFF-A1B2C3-000007");
        assert_eq!(ProvisionalCode::from_str("OFF-A1B2C3-000007")?, prov);
        assert!(ProvisionalCode::from_str("INV-1405-0001").is_err());
        Ok(())
    }
}
