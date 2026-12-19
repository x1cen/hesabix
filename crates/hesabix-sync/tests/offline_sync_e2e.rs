//! End-to-end offline-first sync tests combining encrypted SQLCipher (`hesabix-local-db`),
//! `hesabix-sync` engine, conflict resolution, and provisional-to-canonical remapping.

use hesabix_core::entities::PersonType;
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{BusinessId, ConflictId, DeviceId, DocumentId, PersonId};
use hesabix_local_db::key_store::VaultDek;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use hesabix_proto::accounting::PersonDto;
use hesabix_proto::sync::{
    ConflictReason, ConflictResolution, OpOutcome, SyncEventDto, SyncOpKind, SyncPullResponse,
    SyncPushRequest, SyncPushResponse,
};
use hesabix_sync::client::{BoxFuture, SyncTransport};
use hesabix_sync::conflicts::{export_conflict_bundle, resolve_local};
use hesabix_sync::engine::run_sync_cycle;
use hesabix_sync::error::SyncError;
use std::sync::Mutex;

struct MockServer {
    fail_next: Mutex<bool>,
    simulate_conflict: Mutex<bool>,
    seen_idem: Mutex<Vec<String>>,
    seq: Mutex<i64>,
    remote_events: Mutex<Vec<SyncEventDto>>,
}

impl SyncTransport for MockServer {
    fn push<'a>(
        &'a self,
        _business_id: BusinessId,
        req: &'a SyncPushRequest,
    ) -> BoxFuture<'a, SyncPushResponse> {
        Box::pin(async move {
            let mut fail = self.fail_next.lock().map_err(|_| SyncError::AuthRequired)?;
            if *fail {
                *fail = false;
                return Err(SyncError::Server {
                    status: 503,
                    body: "simulated disconnect".to_owned(),
                });
            }
            drop(fail);

            let conflict = *self
                .simulate_conflict
                .lock()
                .map_err(|_| SyncError::AuthRequired)?;
            let mut seen = self.seen_idem.lock().map_err(|_| SyncError::AuthRequired)?;
            let mut seq = self.seq.lock().map_err(|_| SyncError::AuthRequired)?;
            let mut outcomes = Vec::new();
            for op in &req.ops {
                let key = op.idempotency_key.to_string();
                if seen.contains(&key) {
                    outcomes.push(OpOutcome::Duplicate {
                        op_id: op.op_id,
                        server_seq: *seq,
                        canonical_code: op
                            .provisional_code
                            .as_ref()
                            .map(|_| "INV-14050927-0001".to_owned()),
                    });
                    continue;
                }
                if conflict {
                    outcomes.push(OpOutcome::Conflicted {
                        op_id: op.op_id,
                        conflict_id: ConflictId::new_v7(),
                        reason: ConflictReason::UniqueKeyCollision,
                        message: "duplicate code".to_owned(),
                        server_snapshot: Some(serde_json::json!({"code": "OFFP-1"})),
                    });
                    continue;
                }
                seen.push(key);
                *seq += 1;
                let canonical = if op.entity_type == "invoice" {
                    Some(format!("INV-14050927-{:04}", *seq))
                } else {
                    None
                };
                outcomes.push(OpOutcome::Acked {
                    op_id: op.op_id,
                    server_seq: *seq,
                    server_version: 1,
                    canonical_code: canonical,
                });
            }
            Ok(SyncPushResponse {
                outcomes,
                server_time: chrono::Utc::now(),
                head_seq: *seq,
                last_sync_at: Some(chrono::Utc::now()),
            })
        })
    }

    fn pull<'a>(
        &'a self,
        _business_id: BusinessId,
        after_seq: i64,
        _limit: i64,
    ) -> BoxFuture<'a, SyncPullResponse> {
        Box::pin(async move {
            let events: Vec<SyncEventDto> = self
                .remote_events
                .lock()
                .map_err(|_| SyncError::AuthRequired)?
                .iter()
                .filter(|e| e.server_seq > after_seq)
                .cloned()
                .collect();
            let next_seq = events.last().map_or(after_seq, |e| e.server_seq);
            Ok(SyncPullResponse {
                events,
                next_seq,
                has_more: false,
                server_time: chrono::Utc::now(),
                last_sync_at: Some(chrono::Utc::now()),
            })
        })
    }
}

#[tokio::test]
async fn offline_write_disconnect_retry_remap_and_conflict_queue()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("hbx-sync-test-{}", uuid::Uuid::now_v7()));
    let vault = LocalVault::open(&dir.join("vault.db"), &VaultDek::generate())?;
    let bid = BusinessId::new_v7();
    let dev = DeviceId::new_v7();
    repo::init_sync_meta(&vault, bid, dev, "POS01")?;

    // Queue offline Person + offline Invoice.
    let p_op = repo::create_person_local(
        &vault,
        &PersonDto {
            id: PersonId::new_v7(),
            person_group_id: None,
            code: "OFFP-1".to_owned(),
            alias_name: "Offline Customer".to_owned(),
            person_types: vec![PersonType::Customer],
            phone: None,
            email: None,
            address: None,
            national_id: None,
            version: 0,
        },
        None,
    )?;
    let doc_id = DocumentId::new_v7();
    let (_d_op, prov) = repo::create_document_offline(
        &vault,
        repo::NewOfflineDocument {
            doc_id,
            fiscal_year_id: "fy-1",
            currency_id: "irr",
            document_date: "2026-12-18",
            document_type: "invoice_sales",
            description: Some("pos sale"),
            payload: serde_json::json!({"total": "50000"}),
            depends_on: Some(p_op),
        },
    )?;
    assert_eq!(prov, "OFF-POS01-000001");
    assert_eq!(repo::pending_outbox_count(&vault)?, 2);

    // Server disconnects on first attempt -> outbox MUST keep both ops queued!
    let server = MockServer {
        fail_next: Mutex::new(true),
        simulate_conflict: Mutex::new(false),
        seen_idem: Mutex::new(Vec::new()),
        seq: Mutex::new(0),
        remote_events: Mutex::new(vec![SyncEventDto {
            server_seq: 3,
            entity_type: "person".to_owned(),
            entity_id: PersonId::new_v7().as_uuid(),
            op_kind: SyncOpKind::Create,
            entity_version: 1,
            hlc: Hlc::new(1_700_000_000_000, 0, 2),
            payload_json: serde_json::to_value(PersonDto {
                id: PersonId::new_v7(),
                person_group_id: None,
                code: "SRV-9".to_owned(),
                alias_name: "Remote Peer Customer".to_owned(),
                person_types: vec![PersonType::Customer],
                phone: None,
                email: None,
                address: None,
                national_id: None,
                version: 1,
            })?,
            committed_at: chrono::Utc::now(),
        }]),
    };
    assert!(run_sync_cycle(&vault, &server).await.is_err());
    assert_eq!(repo::pending_outbox_count(&vault)?, 2);

    // Reconnect -> both push, invoice remapped, remote event pulled!
    let report = run_sync_cycle(&vault, &server).await?;
    assert_eq!(report.pushed_ok, 2);
    assert_eq!(report.pulled, 1);
    assert_eq!(repo::pending_outbox_count(&vault)?, 0);

    // Both canonical AND provisional code MUST find the invoice (R-17)!
    let by_prov = repo::find_local_document_by_any_code(&vault, "OFF-POS01-000001")?;
    let (found_id, canon, kept_prov, state) = by_prov.ok_or("doc not found by provisional code")?;
    assert_eq!(found_id, doc_id.to_string());
    assert_eq!(canon.as_deref(), Some("INV-14050927-0002"));
    assert_eq!(kept_prov.as_deref(), Some("OFF-POS01-000001"));
    assert_eq!(state, "synced");

    // Simulate conflict quarantine -> payload preserved & exportable!
    *server.simulate_conflict.lock().map_err(|_| "lock")? = true;
    repo::create_person_local(
        &vault,
        &PersonDto {
            id: PersonId::new_v7(),
            person_group_id: None,
            code: "OFFP-2".to_owned(),
            alias_name: "Colliding Person".to_owned(),
            person_types: vec![PersonType::Customer],
            phone: None,
            email: None,
            address: None,
            national_id: None,
            version: 0,
        },
        None,
    )?;
    let r2 = run_sync_cycle(&vault, &server).await?;
    assert_eq!(r2.conflicted, 1);
    let conflicts = repo::list_open_local_conflicts(&vault)?;
    assert_eq!(conflicts.len(), 1);
    let bundle = export_conflict_bundle(&conflicts[0])?;
    assert!(bundle.contains("Colliding Person"));
    resolve_local(
        &vault,
        &conflicts[0].id.to_string(),
        ConflictResolution::AcceptServer,
    )?;
    assert!(repo::list_open_local_conflicts(&vault)?.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
