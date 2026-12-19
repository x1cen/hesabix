//! Greenfield `/api/v2/*` REST & offline sync wire contracts for Hesabix v2.

#![forbid(unsafe_code)]

pub mod accounting;
pub mod auth;
pub mod branding;
pub mod envelope;
pub mod extended;
pub mod i18n;
pub mod payments;
pub mod sync;
pub mod wave3;
pub mod wave4;

#[cfg(test)]
mod tests {
    use super::i18n::{Locale, MessageKey};
    use super::sync::{OutboxOpDto, SYNC_PROTOCOL_VERSION, SyncOpKind, SyncTier};
    use hesabix_core::hlc::Hlc;
    use hesabix_core::ids::{IdempotencyKey, OpId};
    use uuid::Uuid;

    #[test]
    fn locale_and_sync_dto_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(Locale::from_accept_language(Some("fa-IR")), Locale::Fa);
        assert_eq!(Locale::Fa.dir(), "rtl");
        assert_eq!(Locale::from_accept_language(Some("en-US")), Locale::En);
        assert_eq!(Locale::En.dir(), "ltr");
        assert!(!MessageKey::SyncOfflinePending.text(Locale::Fa).is_empty());
        assert_eq!(SYNC_PROTOCOL_VERSION, 1);

        let op = OutboxOpDto {
            op_id: OpId::new_v7(),
            idempotency_key: IdempotencyKey::new_v7(),
            entity_type: "invoice".to_owned(),
            entity_id: Uuid::now_v7(),
            op_kind: SyncOpKind::Post,
            tier: SyncTier::AppendOnlyFinancial,
            base_version: 0,
            hlc: Hlc::new(1_700_000_000_000, 0, 1),
            depends_on_op_id: None,
            provisional_code: Some("OFF-DEV1-000001".to_owned()),
            payload_json: serde_json::json!({"total": "125000.50"}),
        };
        let encoded = serde_json::to_string(&op)?;
        let decoded: OutboxOpDto = serde_json::from_str(&encoded)?;
        assert_eq!(decoded.op_id, op.op_id);
        assert_eq!(decoded.provisional_code.as_deref(), Some("OFF-DEV1-000001"));
        Ok(())
    }
}
