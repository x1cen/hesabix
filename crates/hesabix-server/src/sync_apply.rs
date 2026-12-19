//! Authoritative server-side handler for `/api/v2/sync/push` (`ADR-007`, `S3`).

use crate::error::AppError;
use crate::state::AppState;
use chrono::Utc;
use hesabix_auth::TenantContext;
use hesabix_core::entities::{InventoryNegativePolicy, WarehouseDocStatus, WarehouseDocType};
use hesabix_core::error::DomainError;
use hesabix_core::hlc::DEFAULT_MAX_SKEW_MS;
use hesabix_core::ids::{
    ConflictId, DocumentId, PersonId, ProductId, WarehouseDocumentId, WarehouseId,
};
use hesabix_core::inventory::{StockMovement, compute_kardex};
use hesabix_core::ledger::{JournalDocument, validate_balanced_document};
use hesabix_core::money::{CurrencyRounding, Quantity};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::sqlx;
use hesabix_db_pg::{DbError, idempotency, repos, sync_changelog};
use hesabix_proto::accounting::{
    PersonDto, ProductDto, WarehouseDocDto, WarehouseDocLineDto, WarehouseDto,
};
use hesabix_proto::i18n::Locale;
use hesabix_proto::sync::{
    ConflictReason, OpOutcome, OutboxOpDto, SyncOpKind, SyncPushRequest, SyncPushResponse,
    SyncTier, SyncWakeHint,
};
use std::collections::{BTreeMap, HashSet};

/// Processes a batched push of offline outbox operations transactionally per op.
pub async fn apply_push_batch(
    state: &AppState,
    ctx: &TenantContext,
    req: SyncPushRequest,
    request_id: &str,
    locale: Locale,
) -> Result<SyncPushResponse, AppError> {
    if req.ops.len() > 100 {
        return Err(AppError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "BATCH_TOO_LARGE",
            hesabix_proto::i18n::MessageKey::ValidationError,
            "maximum 100 sync operations per batch",
            request_id,
            locale,
        ));
    }

    let now = Utc::now();
    let server_ms = u64::try_from(now.timestamp_millis().max(0)).unwrap_or(0);
    let mut outcomes = Vec::with_capacity(req.ops.len());
    let mut succeeded_ops: HashSet<hesabix_core::ids::OpId> = HashSet::new();
    let mut failed_ops: HashSet<hesabix_core::ids::OpId> = HashSet::new();
    let mut head_seq = 0i64;

    for op in req.ops {
        let clamped_hlc = op.hlc.clamp_to_max_skew(server_ms, DEFAULT_MAX_SKEW_MS);
        let outcome = process_single_op(state, ctx, op, clamped_hlc, &succeeded_ops, &failed_ops)
            .await
            .map_err(|e| AppError::from_db(e, request_id, locale))?;

        match &outcome {
            OpOutcome::Acked {
                op_id, server_seq, ..
            }
            | OpOutcome::Duplicate {
                op_id, server_seq, ..
            } => {
                succeeded_ops.insert(*op_id);
                head_seq = head_seq.max(*server_seq);
            }
            OpOutcome::Conflicted { op_id, .. } => {
                failed_ops.insert(*op_id);
            }
        }
        outcomes.push(outcome);
    }

    if head_seq > 0 {
        state.notify_sync_available(SyncWakeHint {
            business_id: ctx.business_id,
            server_seq: head_seq,
        });
    } else {
        let mut tx = ctx
            .begin_tx(&state.db)
            .await
            .map_err(|e| AppError::from_auth(e, request_id, locale))?;
        head_seq = sync_changelog::head_seq(&mut tx)
            .await
            .map_err(|e| AppError::from_db(e, request_id, locale))?;
        tx.commit()
            .await
            .map_err(|e| AppError::from_db(e, request_id, locale))?;
    }

    Ok(SyncPushResponse {
        outcomes,
        server_time: now,
        head_seq,
        last_sync_at: None,
    })
}

async fn process_single_op(
    state: &AppState,
    ctx: &TenantContext,
    op: OutboxOpDto,
    hlc: hesabix_core::hlc::Hlc,
    _succeeded_ops: &HashSet<hesabix_core::ids::OpId>,
    failed_ops: &HashSet<hesabix_core::ids::OpId>,
) -> Result<OpOutcome, DbError> {
    let mut tx = hesabix_db_pg::TenantTx::begin(&state.db, ctx.business_id).await?;

    // 1. Idempotency deduplication inside the SAME transaction as writes (R-18).
    if let Some(existing) = idempotency::lookup(&mut tx, op.idempotency_key).await?
        && let Ok(prior) = serde_json::from_value::<OpOutcome>(existing)
    {
        tx.commit().await?;
        let dup = match prior {
            OpOutcome::Acked {
                op_id,
                server_seq,
                canonical_code,
                ..
            } => OpOutcome::Duplicate {
                op_id,
                server_seq,
                canonical_code,
            },
            other => other,
        };
        return Ok(dup);
    }

    // 2. Check causal dependency inside batch.
    if let Some(dep) = op.depends_on_op_id
        && failed_ops.contains(&dep)
    {
        let out = quarantine(
            &mut tx,
            &op,
            ConflictReason::DependencyFailed,
            "parent offline operation conflicted",
            None,
        )
        .await?;
        tx.commit().await?;
        return Ok(out);
    }

    // 3. Dispatch by entity type while enforcing RBAC + Tier 1/Tier 2 rules.
    let result = match op.entity_type.as_str() {
        "person" => {
            if ctx.require(PermissionFlag::WritePersons).is_err() {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::PermissionDenied,
                    "missing WritePersons",
                    None,
                )
                .await?
            } else if op.tier != SyncTier::MasterMerge {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::ValidationError,
                    "person requires master_merge tier",
                    None,
                )
                .await?
            } else {
                match serde_json::from_value::<PersonDto>(op.payload_json.clone()) {
                    Ok(mut dto) => {
                        dto.id = PersonId::from_uuid(op.entity_id);
                        sqlx::query("SAVEPOINT op_apply").execute(tx.conn()).await?;
                        match repos::create_person(&mut tx, &dto, hlc).await {
                            Ok((_saved, seq)) => {
                                sqlx::query("RELEASE SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                OpOutcome::Acked {
                                    op_id: op.op_id,
                                    server_seq: seq,
                                    server_version: 1,
                                    canonical_code: None,
                                }
                            }
                            Err(DbError::Conflict(msg)) => {
                                sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                sqlx::query("RELEASE SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                quarantine(
                                    &mut tx,
                                    &op,
                                    ConflictReason::UniqueKeyCollision,
                                    &msg,
                                    None,
                                )
                                .await?
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    Err(e) => {
                        quarantine(
                            &mut tx,
                            &op,
                            ConflictReason::ValidationError,
                            &e.to_string(),
                            None,
                        )
                        .await?
                    }
                }
            }
        }
        "product" => {
            if ctx.require(PermissionFlag::WriteInventory).is_err() {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::PermissionDenied,
                    "missing WriteInventory",
                    None,
                )
                .await?
            } else {
                match serde_json::from_value::<ProductDto>(op.payload_json.clone()) {
                    Ok(mut dto) => {
                        dto.id = ProductId::from_uuid(op.entity_id);
                        sqlx::query("SAVEPOINT op_apply").execute(tx.conn()).await?;
                        match repos::create_product(&mut tx, &dto, hlc).await {
                            Ok((_saved, seq)) => {
                                sqlx::query("RELEASE SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                OpOutcome::Acked {
                                    op_id: op.op_id,
                                    server_seq: seq,
                                    server_version: 1,
                                    canonical_code: None,
                                }
                            }
                            Err(DbError::Conflict(msg)) => {
                                sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                sqlx::query("RELEASE SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                quarantine(
                                    &mut tx,
                                    &op,
                                    ConflictReason::UniqueKeyCollision,
                                    &msg,
                                    None,
                                )
                                .await?
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    Err(e) => {
                        quarantine(
                            &mut tx,
                            &op,
                            ConflictReason::ValidationError,
                            &e.to_string(),
                            None,
                        )
                        .await?
                    }
                }
            }
        }
        "warehouse" => {
            if ctx.require(PermissionFlag::WriteInventory).is_err() {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::PermissionDenied,
                    "missing WriteInventory",
                    None,
                )
                .await?
            } else {
                match serde_json::from_value::<WarehouseDto>(op.payload_json.clone()) {
                    Ok(mut dto) => {
                        dto.id = WarehouseId::from_uuid(op.entity_id);
                        sqlx::query("SAVEPOINT op_apply").execute(tx.conn()).await?;
                        match repos::create_warehouse(&mut tx, &dto, hlc).await {
                            Ok(_w) => {
                                sqlx::query("RELEASE SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                let seq = sync_changelog::head_seq(&mut tx).await?;
                                OpOutcome::Acked {
                                    op_id: op.op_id,
                                    server_seq: seq,
                                    server_version: 1,
                                    canonical_code: None,
                                }
                            }
                            Err(DbError::Conflict(msg)) => {
                                sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                sqlx::query("RELEASE SAVEPOINT op_apply")
                                    .execute(tx.conn())
                                    .await?;
                                quarantine(
                                    &mut tx,
                                    &op,
                                    ConflictReason::UniqueKeyCollision,
                                    &msg,
                                    None,
                                )
                                .await?
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    Err(e) => {
                        quarantine(
                            &mut tx,
                            &op,
                            ConflictReason::ValidationError,
                            &e.to_string(),
                            None,
                        )
                        .await?
                    }
                }
            }
        }
        "warehouse_document" => {
            if ctx.require(PermissionFlag::WriteInventory).is_err() {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::PermissionDenied,
                    "missing WriteInventory",
                    None,
                )
                .await?
            } else if op.tier != SyncTier::AppendOnlyFinancial {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::ImmutableDocument,
                    "warehouse documents are append-only",
                    None,
                )
                .await?
            } else if op.op_kind == SyncOpKind::UpdateFields {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::ImmutableDocument,
                    "posted warehouse documents cannot be LWW overwritten",
                    None,
                )
                .await?
            } else {
                match serde_json::from_value::<WarehouseDocDto>(op.payload_json.clone()) {
                    Ok(mut dto) => {
                        dto.id = WarehouseDocumentId::from_uuid(op.entity_id);
                        if dto.provisional_code.is_none() {
                            dto.provisional_code = op.provisional_code.clone();
                        }
                        let mut stock_conflict: Option<(String, serde_json::Value)> = None;
                        if dto.status == WarehouseDocStatus::Posted
                            && matches!(
                                dto.doc_type,
                                WarehouseDocType::Issue | WarehouseDocType::ProductionOut
                            )
                        {
                            let (neg_policy, method) =
                                repos::get_inventory_policy_and_method(&mut tx).await?;
                            let mut lines_by_product: BTreeMap<
                                ProductId,
                                Vec<&WarehouseDocLineDto>,
                            > = BTreeMap::new();
                            for line in &dto.lines {
                                lines_by_product
                                    .entry(line.product_id)
                                    .or_default()
                                    .push(line);
                            }
                            for (product_id, product_lines) in lines_by_product {
                                repos::lock_product_for_stock(&mut tx, product_id).await?;
                                if neg_policy == InventoryNegativePolicy::Block {
                                    let mut moves = repos::list_product_stock_movements(
                                        &mut tx,
                                        product_id,
                                        dto.warehouse_id_from,
                                    )
                                    .await?;
                                    for line in product_lines {
                                        moves.push(StockMovement {
                                            date: dto.document_date,
                                            product_id: line.product_id,
                                            quantity_delta: Quantity::from_decimal(
                                                -line.quantity.value(),
                                            ),
                                            unit_cost_base: line.unit_cost_base,
                                            reference: "PENDING".to_owned(),
                                        });
                                    }
                                    match compute_kardex(
                                        product_id,
                                        method,
                                        neg_policy,
                                        2,
                                        CurrencyRounding::HalfAwayFromZero,
                                        &moves,
                                    ) {
                                        Ok(_) => {}
                                        Err(DomainError::InsufficientStock {
                                            product_id: pid,
                                            available,
                                            requested,
                                        }) => {
                                            let snapshot = serde_json::json!({
                                                "product_id": pid,
                                                "available": available.to_string(),
                                                "requested": requested.to_string(),
                                            });
                                            stock_conflict = Some((
                                                format!(
                                                    "insufficient stock for product {pid}: available={available}, requested={requested}"
                                                ),
                                                snapshot,
                                            ));
                                            break;
                                        }
                                        Err(e) => {
                                            stock_conflict =
                                                Some((e.to_string(), serde_json::Value::Null));
                                            break;
                                        }
                                    }
                                }
                            }
                        }

                        if let Some((msg, snapshot)) = stock_conflict {
                            let is_stock = !snapshot.is_null();
                            let reason = if is_stock {
                                ConflictReason::InsufficientStock
                            } else {
                                ConflictReason::ValidationError
                            };
                            quarantine(
                                &mut tx,
                                &op,
                                reason,
                                &msg,
                                if is_stock { Some(&snapshot) } else { None },
                            )
                            .await?
                        } else {
                            sqlx::query("SAVEPOINT op_apply").execute(tx.conn()).await?;
                            match repos::create_warehouse_document(&mut tx, ctx.user_id, &dto).await
                            {
                                Ok(created) => {
                                    sqlx::query("RELEASE SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    let payload = serde_json::to_value(&created)?;
                                    let seq = sync_changelog::append_event(
                                        &mut tx,
                                        "warehouse_document",
                                        created.id.as_uuid(),
                                        op.op_kind,
                                        1,
                                        hlc,
                                        &payload,
                                    )
                                    .await?;
                                    OpOutcome::Acked {
                                        op_id: op.op_id,
                                        server_seq: seq,
                                        server_version: 1,
                                        canonical_code: created.code,
                                    }
                                }
                                Err(DbError::Conflict(msg)) => {
                                    sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    sqlx::query("RELEASE SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    quarantine(
                                        &mut tx,
                                        &op,
                                        ConflictReason::UniqueKeyCollision,
                                        &msg,
                                        None,
                                    )
                                    .await?
                                }
                                Err(DbError::Sqlx(ref se)) if DbError::is_unique_violation(se) => {
                                    sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    sqlx::query("RELEASE SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    quarantine(
                                        &mut tx,
                                        &op,
                                        ConflictReason::UniqueKeyCollision,
                                        "warehouse document already exists",
                                        None,
                                    )
                                    .await?
                                }
                                Err(DbError::Sqlx(ref se)) if DbError::is_fk_violation(se) => {
                                    let msg = se.to_string();
                                    sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    sqlx::query("RELEASE SAVEPOINT op_apply")
                                        .execute(tx.conn())
                                        .await?;
                                    quarantine(
                                        &mut tx,
                                        &op,
                                        ConflictReason::ValidationError,
                                        &msg,
                                        None,
                                    )
                                    .await?
                                }
                                Err(e) => return Err(e),
                            }
                        }
                    }
                    Err(e) => {
                        quarantine(
                            &mut tx,
                            &op,
                            ConflictReason::ValidationError,
                            &e.to_string(),
                            None,
                        )
                        .await?
                    }
                }
            }
        }
        "document" | "invoice" => {
            if ctx.require(PermissionFlag::WriteAccounting).is_err()
                && ctx.require(PermissionFlag::WriteInvoices).is_err()
            {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::PermissionDenied,
                    "missing WriteAccounting/WriteInvoices",
                    None,
                )
                .await?
            } else if op.tier != SyncTier::AppendOnlyFinancial {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::ImmutableDocument,
                    "financial documents are append-only",
                    None,
                )
                .await?
            } else if op.op_kind == hesabix_proto::sync::SyncOpKind::UpdateFields {
                quarantine(
                    &mut tx,
                    &op,
                    ConflictReason::ImmutableDocument,
                    "posted documents cannot be LWW overwritten",
                    None,
                )
                .await?
            } else {
                match serde_json::from_value::<JournalDocument>(op.payload_json.clone()) {
                    Ok(mut doc) => {
                        doc.id = DocumentId::from_uuid(op.entity_id);
                        doc.business_id = ctx.business_id;
                        doc.created_by_user_id = ctx.user_id;
                        if doc.provisional_code.is_none() {
                            doc.provisional_code = op.provisional_code.clone();
                        }
                        let Some(fy) =
                            repos::find_fiscal_year_by_id(&mut tx, doc.fiscal_year_id).await?
                        else {
                            let out = quarantine(
                                &mut tx,
                                &op,
                                ConflictReason::ValidationError,
                                "fiscal year not found",
                                None,
                            )
                            .await?;
                            let out_json = serde_json::to_value(&out)?;
                            idempotency::store(&mut tx, op.idempotency_key, op.op_id, &out_json)
                                .await?;
                            tx.commit().await?;
                            return Ok(out);
                        };
                        match validate_balanced_document(&doc, &fy, true) {
                            Ok(_) => {
                                sqlx::query("SAVEPOINT op_apply").execute(tx.conn()).await?;
                                match repos::insert_posted_document(&mut tx, &doc, hlc).await {
                                    Ok((canonical_code, seq)) => {
                                        sqlx::query("RELEASE SAVEPOINT op_apply")
                                            .execute(tx.conn())
                                            .await?;
                                        OpOutcome::Acked {
                                            op_id: op.op_id,
                                            server_seq: seq,
                                            server_version: 1,
                                            canonical_code: Some(canonical_code),
                                        }
                                    }
                                    Err(DbError::Conflict(msg)) => {
                                        sqlx::query("ROLLBACK TO SAVEPOINT op_apply")
                                            .execute(tx.conn())
                                            .await?;
                                        sqlx::query("RELEASE SAVEPOINT op_apply")
                                            .execute(tx.conn())
                                            .await?;
                                        quarantine(
                                            &mut tx,
                                            &op,
                                            ConflictReason::UniqueKeyCollision,
                                            &msg,
                                            None,
                                        )
                                        .await?
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                            Err(hesabix_core::error::DomainError::FiscalYearClosed) => {
                                quarantine(
                                    &mut tx,
                                    &op,
                                    ConflictReason::FiscalYearClosed,
                                    "fiscal year is closed",
                                    None,
                                )
                                .await?
                            }
                            Err(hesabix_core::error::DomainError::UnbalancedDocument {
                                ..
                            })
                            | Err(hesabix_core::error::DomainError::UnbalancedBaseCurrency {
                                ..
                            }) => {
                                quarantine(
                                    &mut tx,
                                    &op,
                                    ConflictReason::UnbalancedDocument,
                                    "document debits and credits do not balance",
                                    None,
                                )
                                .await?
                            }
                            Err(e) => {
                                quarantine(
                                    &mut tx,
                                    &op,
                                    ConflictReason::ValidationError,
                                    &e.to_string(),
                                    None,
                                )
                                .await?
                            }
                        }
                    }
                    Err(e) => {
                        quarantine(
                            &mut tx,
                            &op,
                            ConflictReason::ValidationError,
                            &e.to_string(),
                            None,
                        )
                        .await?
                    }
                }
            }
        }
        other => {
            quarantine(
                &mut tx,
                &op,
                ConflictReason::ValidationError,
                &format!("unsupported entity_type: {other}"),
                None,
            )
            .await?
        }
    };

    let outcome_json = serde_json::to_value(&result)?;
    idempotency::store(&mut tx, op.idempotency_key, op.op_id, &outcome_json).await?;
    tx.commit().await?;
    Ok(result)
}

async fn quarantine(
    tx: &mut hesabix_db_pg::TenantTx<'_>,
    op: &OutboxOpDto,
    reason: ConflictReason,
    message: &str,
    server_snapshot: Option<&serde_json::Value>,
) -> Result<OpOutcome, DbError> {
    let conflict_id = ConflictId::new_v7();
    repos::record_sync_conflict(
        tx,
        repos::NewConflict {
            conflict_id,
            op_id: op.op_id,
            entity_type: &op.entity_type,
            entity_id: op.entity_id,
            reason,
            message,
            local_payload_json: &op.payload_json,
            server_snapshot_json: server_snapshot,
        },
    )
    .await?;
    Ok(OpOutcome::Conflicted {
        op_id: op.op_id,
        conflict_id,
        reason,
        message: message.to_owned(),
        server_snapshot: server_snapshot.cloned(),
    })
}
