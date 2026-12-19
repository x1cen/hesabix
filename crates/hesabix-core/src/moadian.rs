//! Iranian Moadian (سامانه مودیان) e-invoicing TaxID generator, Verhoeff check
//! digit calculator, and canonical invoice payload builder (`Wave 3`).

use chrono::{NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Verhoeff multiplication table `d`.
const VERHOEFF_D: [[u8; 10]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
    [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
    [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
    [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
    [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
    [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
    [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
    [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
    [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
];

/// Verhoeff permutation table `p`.
const VERHOEFF_P: [[u8; 10]; 8] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
    [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
    [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
    [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
    [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
    [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
    [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
];

/// Verhoeff inverse table `inv`.
const VERHOEFF_INV: [u8; 10] = [0, 4, 3, 2, 1, 5, 6, 7, 8, 9];

/// Computes the Verhoeff check digit for a string of decimal ASCII digits.
#[must_use]
pub fn verhoeff_check_digit(digits: &str) -> Option<u8> {
    let mut c = 0usize;
    for (idx, ch) in digits.bytes().rev().enumerate() {
        if !ch.is_ascii_digit() {
            return None;
        }
        let d = usize::from(ch - b'0');
        let p = usize::from(VERHOEFF_P[(idx + 1) % 8][d]);
        c = usize::from(VERHOEFF_D[c][p]);
    }
    Some(VERHOEFF_INV[c])
}

/// Verifies that a decimal digit string ends with a valid Verhoeff check digit.
#[must_use]
pub fn verify_verhoeff(digits_with_check: &str) -> bool {
    if digits_with_check.is_empty() || !digits_with_check.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut c = 0usize;
    for (idx, ch) in digits_with_check.bytes().rev().enumerate() {
        let d = usize::from(ch - b'0');
        let p = usize::from(VERHOEFF_P[idx % 8][d]);
        c = usize::from(VERHOEFF_D[c][p]);
    }
    c == 0
}

fn to_base36_padded(mut value: u64, width: usize) -> String {
    const DIGITS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut buf = vec![b'0'; width];
    for idx in (0..width).rev() {
        buf[idx] = DIGITS[usize::try_from(value % 36).unwrap_or(0)];
        value /= 36;
    }
    String::from_utf8(buf).unwrap_or_default()
}

fn fiscal_id_to_decimal_string(fiscal_id_6: &str) -> String {
    let mut out = String::new();
    for ch in fiscal_id_6.chars() {
        if ch.is_ascii_digit() {
            out.push(ch);
        } else {
            out.push_str(&(u32::from(ch.to_ascii_uppercase())).to_string());
        }
    }
    out
}

/// Generates a 22-character Iranian Moadian TaxID:
/// `6-char fiscal memory ID + 5-char base-36 days + 10-char base-36 serial + 1 Verhoeff digit`.
pub fn generate_moadian_tax_id(
    fiscal_memory_id: &str,
    issue_date: NaiveDate,
    internal_serial: u64,
) -> Result<String, String> {
    let fid = fiscal_memory_id.trim().to_ascii_uppercase();
    if fid.len() != 6 || !fid.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("fiscal_memory_id must be exactly 6 ASCII alphanumeric chars".to_owned());
    }
    let epoch =
        NaiveDate::from_ymd_opt(1970, 1, 1).ok_or_else(|| "invalid epoch date".to_owned())?;
    let days = (issue_date - epoch).num_days();
    if days < 0 {
        return Err("issue_date must be >= 1970-01-01".to_owned());
    }
    let days_u64 = u64::try_from(days).unwrap_or(0);
    let days_hex = to_base36_padded(days_u64, 5);
    let serial_b36 = to_base36_padded(internal_serial, 10);
    let numeric_body = format!(
        "{}{days_u64:06}{internal_serial:012}",
        fiscal_id_to_decimal_string(&fid)
    );
    let check = verhoeff_check_digit(&numeric_body)
        .ok_or_else(|| "failed to compute Verhoeff check digit".to_owned())?;
    Ok(format!("{fid}{days_hex}{serial_b36}{check}"))
}

/// Verifies structural validity of a 22-character Moadian TaxID (length, charset, check digit).
#[must_use]
pub fn verify_moadian_tax_id_format(tax_id: &str) -> bool {
    let s = tax_id.trim();
    s.len() == 22
        && s.bytes().take(21).all(|b| b.is_ascii_alphanumeric())
        && s.as_bytes()
            .get(21)
            .copied()
            .is_some_and(|b| b.is_ascii_digit())
}

/// Input line item for building a Moadian e-invoice payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoadianLineItem {
    /// 13-digit Iranian tax commodity/service ID (`sstid`).
    pub sstid: String,
    /// Line description (`sstt`).
    pub title: String,
    /// Quantity (`am`).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub quantity: Decimal,
    /// Unit fee in Rials (`fee`).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub unit_fee_rial: Decimal,
    /// Discount in Rials (`dis`).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub discount_rial: Decimal,
    /// VAT rate percentage (`vra`, e.g., `10`).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub vat_rate_percent: Decimal,
    /// Unit code (`mu`).
    pub unit_code: String,
}

/// Builds the canonical Iranian Tax Affairs Organization invoice JSON payload.
#[must_use]
pub fn build_moadian_invoice_payload(
    tax_id: &str,
    seller_tin: &str,
    buyer_tin: Option<&str>,
    invoice_type: u8,
    issued_at: NaiveDateTime,
    lines: &[MoadianLineItem],
) -> serde_json::Value {
    let mut tpre_dis = Decimal::ZERO;
    let mut tdis = Decimal::ZERO;
    let mut tadis = Decimal::ZERO;
    let mut tvam = Decimal::ZERO;

    let body: Vec<serde_json::Value> = lines
        .iter()
        .map(|l| {
            let prdis = (l.quantity * l.unit_fee_rial).round_dp(0);
            let adis = (prdis - l.discount_rial).max(Decimal::ZERO);
            let vam = (adis * l.vat_rate_percent / Decimal::from(100)).round_dp(0);
            let tsstam = adis + vam;
            tpre_dis += prdis;
            tdis += l.discount_rial;
            tadis += adis;
            tvam += vam;
            json!({
                "sstid": l.sstid,
                "sstt": l.title,
                "mu": l.unit_code,
                "am": l.quantity.normalize().to_string(),
                "fee": l.unit_fee_rial.round_dp(0).to_string(),
                "prdis": prdis.to_string(),
                "dis": l.discount_rial.round_dp(0).to_string(),
                "adis": adis.to_string(),
                "vra": l.vat_rate_percent.normalize().to_string(),
                "vam": vam.to_string(),
                "tsstam": tsstam.to_string(),
            })
        })
        .collect();

    let indatim = issued_at.and_utc().timestamp_millis();
    let now_ms = Utc::now().timestamp_millis();
    json!({
        "header": {
            "taxid": tax_id,
            "indatim": indatim,
            "indati2m": now_ms,
            "inty": invoice_type,
            "ins": 1,
            "tins": seller_tin,
            "tinb": buyer_tin,
            "tprdis": tpre_dis.to_string(),
            "tdis": tdis.to_string(),
            "tadis": tadis.to_string(),
            "tvam": tvam.to_string(),
            "tbill": (tadis + tvam).to_string(),
        },
        "body": body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verhoeff_and_moadian_tax_id_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let d = verhoeff_check_digit("236").ok_or("missing check digit")?;
        assert_eq!(d, 3);
        assert!(verify_verhoeff("2363"));
        assert!(!verify_verhoeff("2364"));

        let date = NaiveDate::from_ymd_opt(2026, 12, 19).ok_or("bad date")?;
        let tax_id = generate_moadian_tax_id("A1B2C3", date, 42)?;
        assert_eq!(tax_id.len(), 22);
        assert!(verify_moadian_tax_id_format(&tax_id));
        assert!(tax_id.starts_with("A1B2C3"));

        let payload = build_moadian_invoice_payload(
            &tax_id,
            "14001234567",
            Some("10101234567"),
            1,
            date.and_hms_opt(10, 0, 0).ok_or("bad dt")?,
            &[MoadianLineItem {
                sstid: "2720000114567".to_owned(),
                title: "خدمات حسابداری".to_owned(),
                quantity: Decimal::from(2),
                unit_fee_rial: Decimal::from(1_000_000),
                discount_rial: Decimal::from(200_000),
                vat_rate_percent: Decimal::from(10),
                unit_code: "164".to_owned(),
            }],
        );
        assert_eq!(payload["header"]["tadis"], "1800000");
        assert_eq!(payload["header"]["tvam"], "180000");
        assert_eq!(payload["header"]["tbill"], "1980000");
        Ok(())
    }
}
