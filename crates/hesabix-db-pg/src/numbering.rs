//! Row-locked sequential document numbering and provisional offline code mapping (`R-17`).

use crate::error::DbError;
use crate::sqlx;
use crate::sqlx::Row;
use crate::tenant_tx::TenantTx;
use chrono::NaiveDate;
use hesabix_core::calendar::CalendarType;
use hesabix_core::ids::DocumentId;
use hesabix_core::numbering::{DocumentNumberingSetting, ResetPeriod};

/// Default prefix for a document type when no custom rule exists yet.
fn default_prefix(doc_type: &str) -> &'static str {
    match doc_type {
        "invoice_sales" => "INV",
        "invoice_purchase" => "PUR",
        "invoice_sales_return" => "SRT",
        "invoice_purchase_return" => "PRT",
        "receipt" => "RC",
        "payment" => "PY",
        "transfer" => "TR",
        "warehouse" => "WH",
        _ => "DOC",
    }
}

/// Loads the numbering rule for `doc_type`, or returns the greenfield Jalali yearly default.
pub async fn get_setting_or_default(
    tx: &mut TenantTx<'_>,
    doc_type: &str,
) -> Result<DocumentNumberingSetting, DbError> {
    let row = sqlx::query(
        "SELECT prefix, include_date, calendar_type, separator, start_number, number_padding, reset_period, is_active
         FROM business_document_numbering_settings
         WHERE business_id = $1 AND document_type = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(doc_type)
    .fetch_optional(tx.conn())
    .await?;

    if let Some(r) = row {
        let cal_s: String = r.try_get("calendar_type")?;
        let reset_s: String = r.try_get("reset_period")?;
        let start_num: i64 = r.try_get("start_number")?;
        let padding: i32 = r.try_get("number_padding")?;
        return Ok(DocumentNumberingSetting {
            document_type: doc_type.to_owned(),
            prefix: r.try_get("prefix")?,
            include_date: r.try_get("include_date")?,
            calendar_type: if cal_s == "gregorian" {
                CalendarType::Gregorian
            } else {
                CalendarType::Jalali
            },
            separator: r.try_get("separator")?,
            start_number: u64::try_from(start_num.max(1)).unwrap_or(1),
            number_padding: usize::try_from(padding.clamp(1, 12)).unwrap_or(4),
            reset_period: match reset_s.as_str() {
                "never" => ResetPeriod::Never,
                "monthly" => ResetPeriod::Monthly,
                "daily" => ResetPeriod::Daily,
                _ => ResetPeriod::Yearly,
            },
            is_active: r.try_get("is_active")?,
        });
    }

    Ok(DocumentNumberingSetting {
        document_type: doc_type.to_owned(),
        prefix: Some(default_prefix(doc_type).to_owned()),
        include_date: true,
        calendar_type: CalendarType::Jalali,
        separator: "-".to_owned(),
        start_number: 1,
        number_padding: 4,
        reset_period: ResetPeriod::Yearly,
        is_active: true,
    })
}

/// Atomically allocates the next gap-free canonical document code via `SELECT ... FOR UPDATE`.
pub async fn allocate_next_code(
    tx: &mut TenantTx<'_>,
    doc_type: &str,
    date: NaiveDate,
) -> Result<String, DbError> {
    let biz_id = tx.business_id().as_uuid();
    let setting = get_setting_or_default(tx, doc_type).await?;
    let bucket = setting.bucket_key(date)?;
    let initial = i64::try_from(setting.start_number).unwrap_or(1);

    sqlx::query(
        "INSERT INTO document_number_counters (business_id, document_type, bucket_key, next_seq)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (business_id, document_type, bucket_key) DO NOTHING",
    )
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .bind(initial)
    .execute(tx.conn())
    .await?;

    let row = sqlx::query(
        "SELECT next_seq FROM document_number_counters
         WHERE business_id = $1 AND document_type = $2 AND bucket_key = $3
         FOR UPDATE",
    )
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .fetch_one(tx.conn())
    .await?;

    let seq_i64: i64 = row.try_get("next_seq")?;
    let next_seq = seq_i64
        .checked_add(1)
        .ok_or(DbError::Conflict("document counter exhausted".to_owned()))?;

    sqlx::query(
        "UPDATE document_number_counters
         SET next_seq = $4
         WHERE business_id = $1 AND document_type = $2 AND bucket_key = $3",
    )
    .bind(biz_id)
    .bind(doc_type)
    .bind(&bucket)
    .bind(next_seq)
    .execute(tx.conn())
    .await?;

    let seq_u64 = u64::try_from(seq_i64.max(1)).unwrap_or(1);
    Ok(setting.format_code(date, seq_u64)?)
}

/// Persists an immutable `provisional_code -> canonical_code` mapping for offline receipts.
pub async fn record_code_mapping(
    tx: &mut TenantTx<'_>,
    document_id: DocumentId,
    provisional_code: &str,
    canonical_code: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO document_code_mappings (business_id, document_id, provisional_code, canonical_code)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (business_id, document_id) DO NOTHING",
    )
    .bind(tx.business_id().as_uuid())
    .bind(document_id.as_uuid())
    .bind(provisional_code)
    .bind(canonical_code)
    .execute(tx.conn())
    .await?;
    Ok(())
}
