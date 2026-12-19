//! Panic-safe JNI bridge exposing Hesabix's pure-Rust encrypted SQLCipher vault,
//! exact-decimal accounting actions, FTS5 search, Argon2id PIN lock, and hybrid
//! offline sync engine to the native Kotlin + Jetpack Compose Android UI.
//!
//! All business logic lives in `pub mod bridge` with zero `unsafe`. Only the thin
//! `extern "system"` JNI entrypoints at the bottom of this file carry
//! `#[unsafe(no_mangle)]`, and every single entrypoint is wrapped in
//! `std::panic::catch_unwind`.

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Pure-Rust JSON request/response bridge (zero `unsafe`, fully unit-testable).
pub mod bridge {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use chrono::Utc;
    use hesabix_app::lock::{hash_local_pin, verify_local_pin};
    use hesabix_app::security::normalize_custom_server_url;
    use hesabix_app::viewmodels::{
        LogoutCheck, action_create_invoice_offline, action_create_person_offline,
        action_create_product_offline, action_export_documents_csv, action_resolve_conflict,
        check_voluntary_logout, format_offline_receipt, parse_money_field,
        validate_manual_journal_lines,
    };
    use hesabix_core::calendar::JalaliDate;
    use hesabix_core::entities::PersonType;
    use hesabix_core::ids::{BusinessId, DeviceId, UserId};
    use hesabix_local_db::core_accounting as ca;
    use hesabix_local_db::key_store::{DbKeyProvider, PassphraseKeyProvider};
    use hesabix_local_db::paths::vault_db_path;
    use hesabix_local_db::pool::LocalVault;
    use hesabix_local_db::repo as local_repo;
    use hesabix_local_db::wipe::wipe_business_vault;
    use hesabix_proto::branding::{
        UpdateBrandingRequest, validate_brand_name, validate_logo_bytes,
    };
    use hesabix_proto::i18n::Locale;
    use hesabix_proto::sync::ConflictResolution;
    use hesabix_sync::client::{
        HttpSyncClient, fetch_my_sync_status, fetch_remote_branding, fetch_sync_clients,
        list_remote_businesses, login_remote, logout_remote, push_remote_branding, refresh_remote,
    };
    use hesabix_sync::conflicts::export_conflict_bundle;
    use hesabix_sync::engine::run_sync_cycle;
    use hesabix_sync::error::SyncError;
    use secrecy::SecretString;
    use serde::Serialize;
    use serde_json::{Value, json};
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};

    struct AndroidVaultState {
        vault: LocalVault,
        base_dir: PathBuf,
        slot: String,
        pin_hash: Option<String>,
        pin_locked: bool,
    }

    static STATE: OnceLock<Mutex<Option<AndroidVaultState>>> = OnceLock::new();

    fn state_cell() -> &'static Mutex<Option<AndroidVaultState>> {
        STATE.get_or_init(|| Mutex::new(None))
    }

    fn ok_json<T: Serialize>(data: T) -> String {
        serde_json::to_string(&json!({ "ok": true, "data": data }))
            .unwrap_or_else(|_| r#"{"ok":false,"error":"json serialization failed"}"#.to_owned())
    }

    fn err_json(msg: impl Into<String>) -> String {
        serde_json::to_string(&json!({ "ok": false, "error": msg.into() }))
            .unwrap_or_else(|_| r#"{"ok":false,"error":"json serialization failed"}"#.to_owned())
    }

    fn jalali_today() -> String {
        JalaliDate::from_gregorian(Utc::now().date_naive())
            .map(|j| format!("{:04}/{:02}/{:02}", j.year, j.month, j.day))
            .unwrap_or_default()
    }

    fn build_dashboard_value(st: &AndroidVaultState) -> Result<Value, String> {
        let counts = local_repo::local_dashboard_counts(&st.vault).map_err(|e| e.to_string())?;
        let persons: Vec<Value> = local_repo::list_persons_local(&st.vault, 50)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(id, code, name, sync_state)| {
                json!({
                    "id": id,
                    "code": code,
                    "alias_name": name,
                    "sync_state": sync_state,
                })
            })
            .collect();
        let products: Vec<Value> = local_repo::list_products_local(&st.vault, 50)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(id, code, name, price, sync_state)| {
                json!({
                    "id": id,
                    "code": code,
                    "name": name,
                    "sale_price": price,
                    "sync_state": sync_state,
                })
            })
            .collect();
        let docs: Vec<Value> = local_repo::list_documents_local(&st.vault, 50)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "code": d.code,
                    "provisional_code": d.provisional_code,
                    "document_date": d.document_date,
                    "document_type": d.document_type,
                    "description": d.description,
                    "sync_state": d.sync_state,
                    "total_display": d.total_display,
                })
            })
            .collect();
        let conflicts: Vec<Value> = local_repo::list_open_local_conflicts(&st.vault)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|c| {
                json!({
                    "id": c.id.to_string(),
                    "entity_type": c.entity_type,
                    "entity_id": c.entity_id,
                    "reason": format!("{:?}", c.reason),
                    "message": c.message,
                })
            })
            .collect();

        Ok(json!({
            "persons_count": counts.persons,
            "products_count": counts.products,
            "documents_count": counts.documents,
            "pending_ops": counts.pending_outbox,
            "open_conflicts": counts.open_conflicts,
            "jalali_today": jalali_today(),
            "pin_set": st.pin_hash.is_some(),
            "pin_locked": st.pin_locked,
            "persons": persons,
            "products": products,
            "recent_documents": docs,
            "conflicts": conflicts,
        }))
    }

    fn with_state<F>(f: F) -> String
    where
        F: FnOnce(&mut AndroidVaultState) -> Result<Value, String>,
    {
        let mut guard = match state_cell().lock() {
            Ok(g) => g,
            Err(_) => return err_json("vault state lock poisoned"),
        };
        let Some(st) = guard.as_mut() else {
            return err_json("vault is not open");
        };
        match f(st) {
            Ok(val) => ok_json(val),
            Err(e) => err_json(e),
        }
    }

    /// Returns core crate version and today's Jalali date.
    #[must_use]
    pub fn handle_version() -> String {
        ok_json(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "jalali_today": jalali_today(),
            "engine": "rust-sqlcipher-sync",
        }))
    }

    /// Opens or initializes an encrypted SQLCipher vault using Argon2id passphrase derivation.
    #[must_use]
    pub fn handle_open_vault(data_dir: &str, passphrase: &str, business_slot: &str) -> String {
        if passphrase.chars().count() < 6 {
            return err_json("passphrase must be at least 6 characters");
        }
        let base_dir = PathBuf::from(data_dir.trim());
        if base_dir.as_os_str().is_empty() {
            return err_json("data directory is required");
        }
        let slot = if business_slot.trim().is_empty() {
            "default-business".to_owned()
        } else {
            business_slot.trim().to_owned()
        };

        let slot_root = slot_dir(&base_dir, &slot);
        let salt_dir = slot_root.join("salts");
        let provider = match PassphraseKeyProvider::new(&salt_dir, SecretString::from(passphrase)) {
            Ok(p) => p,
            Err(e) => return err_json(format!("key provider failed: {e}")),
        };
        let dek = match provider.get_or_create_dek(&slot) {
            Ok(k) => k,
            Err(e) => return err_json(format!("DEK derivation failed: {e}")),
        };
        let user_id = UserId::from_uuid(uuid::Uuid::nil());
        let business_id = BusinessId::from_uuid(uuid::Uuid::nil());
        let db_path = match vault_db_path(&slot_root, user_id, business_id) {
            Ok(p) => p,
            Err(e) => return err_json(format!("vault path failed: {e}")),
        };
        let vault = match LocalVault::open(&db_path, &dek) {
            Ok(v) => v,
            Err(e) => return err_json(format!("SQLCipher open failed: {e}")),
        };
        if local_repo::get_sync_meta(&vault).is_err()
            && let Err(e) =
                local_repo::init_sync_meta(&vault, business_id, DeviceId::new_v7(), "AND01")
        {
            return err_json(format!("sync metadata init failed: {e}"));
        }
        if let Err(e) = ca::seed_default_workspace(&vault) {
            return err_json(format!("workspace seed failed: {e}"));
        }
        let persisted_pin = ca::get_setting(&vault, "pin_hash").ok().flatten();
        let pin_locked = persisted_pin.is_some();

        let st = AndroidVaultState {
            vault,
            base_dir: slot_root,
            slot,
            pin_hash: persisted_pin,
            pin_locked,
        };
        let dash = match build_dashboard_value(&st) {
            Ok(v) => v,
            Err(e) => return err_json(e),
        };
        let mut guard = match state_cell().lock() {
            Ok(g) => g,
            Err(_) => return err_json("vault state lock poisoned"),
        };
        *guard = Some(st);
        ok_json(dash)
    }

    fn sanitize_slot(raw: &str) -> String {
        let s: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(40)
            .collect();
        if s.is_empty() {
            "default-business".to_owned()
        } else {
            s
        }
    }

    fn slot_dir(base_dir: &std::path::Path, slot: &str) -> PathBuf {
        base_dir.join("slots").join(sanitize_slot(slot))
    }

    /// Returns the full offline dashboard snapshot from SQLCipher.
    #[must_use]
    pub fn handle_dashboard() -> String {
        with_state(|st| build_dashboard_value(st))
    }

    /// Creates a person record offline and queues it in the transactional outbox.
    #[must_use]
    pub fn handle_create_person(code: &str, name: &str, phone: &str) -> String {
        if code.trim().is_empty() || name.trim().is_empty() {
            return err_json("code and name are required");
        }
        with_state(|st| {
            let (id, op_id) =
                action_create_person_offline(&st.vault, code, name, vec![PersonType::Customer])
                    .map_err(|e| e.to_string())?;
            Ok(json!({
                "id": id.to_string(),
                "op_id": op_id.to_string(),
                "code": code.trim(),
                "alias_name": name.trim(),
                "phone": phone.trim(),
            }))
        })
    }

    /// Runs ZWNJ-folded FTS5 search over local persons.
    #[must_use]
    pub fn handle_search_persons(query: &str) -> String {
        with_state(|st| {
            let rows: Vec<Value> = local_repo::search_persons_fts(&st.vault, query, 50)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|(id, code, name, sync_state)| {
                    json!({
                        "id": id,
                        "code": code,
                        "alias_name": name,
                        "sync_state": sync_state,
                    })
                })
                .collect();
            Ok(json!(rows))
        })
    }

    /// Creates a product record offline using exact `Decimal` parsing (accepts Persian digits).
    #[must_use]
    pub fn handle_create_product(code: &str, name: &str, unit_price: &str) -> String {
        if code.trim().is_empty() || name.trim().is_empty() {
            return err_json("code and name are required");
        }
        with_state(|st| {
            let (id, op_id) = action_create_product_offline(&st.vault, code, name, unit_price, 0)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "id": id.to_string(),
                "op_id": op_id.map(|o| o.to_string()),
                "code": code.trim(),
                "name": name.trim(),
                "sale_price": unit_price.trim(),
            }))
        })
    }

    /// Runs ZWNJ-folded FTS5 search over local products.
    #[must_use]
    pub fn handle_search_products(query: &str) -> String {
        with_state(|st| {
            let trimmed = query.trim();
            let rows: Vec<Value> = if trimmed.is_empty() {
                local_repo::list_products_local(&st.vault, 50)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|(id, code, name, price, sync_state)| {
                        json!({
                            "id": id,
                            "code": code,
                            "name": name,
                            "sale_price": price,
                            "sync_state": sync_state,
                        })
                    })
                    .collect()
            } else {
                local_repo::search_products_fts(&st.vault, trimmed, 50)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|(id, code, name, price)| {
                        json!({
                            "id": id,
                            "code": code,
                            "name": name,
                            "sale_price": price,
                            "sync_state": "local",
                        })
                    })
                    .collect()
            };
            Ok(json!(rows))
        })
    }

    /// Posts an offline sales invoice with an immutable `OFF-...` provisional badge.
    #[must_use]
    pub fn handle_create_invoice(
        _person_id: &str,
        _description: &str,
        amount: &str,
        _tax_percent: &str,
        fa_locale: bool,
    ) -> String {
        with_state(|st| {
            let today = Utc::now().date_naive().to_string();
            let (doc_id, prov) =
                action_create_invoice_offline(&st.vault, "fy-default", "IRR", &today, amount, 0)
                    .map_err(|e| e.to_string())?;
            let money = parse_money_field(amount, 0).map_err(|e| e.to_string())?;
            let locale = if fa_locale { Locale::Fa } else { Locale::En };
            let receipt = format_offline_receipt(locale, &prov, false, money);
            Ok(json!({
                "id": doc_id.to_string(),
                "provisional_code": prov,
                "total_display": money.to_normalized_string(),
                "receipt": receipt,
            }))
        })
    }

    /// Validates double-entry journal debit/credit balance using exact `Decimal` math.
    #[must_use]
    pub fn handle_validate_journal(debit: &str, credit: &str) -> String {
        let lines = vec![
            ("1101".to_owned(), debit.to_owned(), String::new()),
            ("4101".to_owned(), String::new(), credit.to_owned()),
        ];
        match validate_manual_journal_lines(&lines) {
            Ok((dr, cr)) => ok_json(json!({
                "balanced": true,
                "debit": dr.to_normalized_string(),
                "credit": cr.to_normalized_string(),
            })),
            Err(e) => err_json(e.to_string()),
        }
    }

    /// Exports local documents as formula-injection-safe CSV.
    #[must_use]
    pub fn handle_export_csv() -> String {
        with_state(|st| {
            let (filename, csv) = action_export_documents_csv(&st.vault, "hesabix-documents.csv")
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "filename": filename,
                "csv": csv,
            }))
        })
    }

    fn save_vault_tokens(
        vault: &LocalVault,
        access: &str,
        refresh: Option<&str>,
        email: Option<&str>,
    ) {
        if !access.trim().is_empty() {
            let _ = ca::set_setting(vault, "auth_access_token", access.trim());
        }
        if let Some(rt) = refresh
            && !rt.trim().is_empty()
        {
            let _ = ca::set_setting(vault, "auth_refresh_token", rt.trim());
        }
        if let Some(em) = email
            && !em.trim().is_empty()
        {
            let _ = ca::set_setting(vault, "auth_user_email", em.trim());
        }
    }

    fn clear_vault_tokens(vault: &LocalVault) {
        let _ = ca::delete_setting(vault, "auth_access_token");
        let _ = ca::delete_setting(vault, "auth_refresh_token");
        let _ = ca::delete_setting(vault, "auth_user_email");
    }

    fn resolve_vault_access_token(vault: &LocalVault, explicit: &str) -> Option<String> {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let _ = ca::set_setting(vault, "auth_access_token", trimmed);
            return Some(trimmed.to_owned());
        }
        ca::get_setting(vault, "auth_access_token")
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
    }

    fn try_refresh_vault_token(
        rt: &tokio::runtime::Runtime,
        vault: &LocalVault,
        base_url: &str,
    ) -> Result<String, String> {
        let refresh = ca::get_setting(vault, "auth_refresh_token")
            .map_err(|e| e.to_string())?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "session expired; please sign in again".to_owned())?;
        let dev_id = local_repo::get_sync_meta(vault)
            .map_err(|e| e.to_string())?
            .device_id;
        let pair = rt
            .block_on(refresh_remote(base_url, &refresh, dev_id))
            .map_err(|e| e.to_string())?;
        save_vault_tokens(
            vault,
            &pair.access_token,
            Some(&pair.refresh_token),
            pair.user.email.as_deref().or(pair.user.mobile.as_deref()),
        );
        Ok(pair.access_token)
    }

    /// Runs a push-first-then-pull sync cycle using either explicit credentials or the
    /// encrypted session stored inside the SQLCipher vault (with automatic refresh rotation).
    #[must_use]
    pub fn handle_trigger_sync(server_url: &str, access_token: &str) -> String {
        with_state(|st| {
            let raw_url = if server_url.trim().is_empty() {
                ca::get_setting(&st.vault, "custom_server_url")
                    .map_err(|e| e.to_string())?
                    .unwrap_or_default()
            } else {
                server_url.trim().to_owned()
            };
            let normalized_url = normalize_custom_server_url(&raw_url)?;
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            let meta = local_repo::get_sync_meta(&st.vault).ok();
            let mut active_tok = match resolve_vault_access_token(&st.vault, access_token) {
                Some(t) => t,
                None => try_refresh_vault_token(&rt, &st.vault, &normalized_url)?,
            };
            let make_client = |tok: &str| -> Result<HttpSyncClient, String> {
                let mut c = HttpSyncClient::new(normalized_url.clone(), SecretString::from(tok))
                    .map_err(|e| e.to_string())?;
                if let Some(ref m) = meta {
                    c = c.with_device_info(m.device_id, "android", m.device_short.clone());
                }
                Ok(c)
            };
            let client = make_client(&active_tok)?;
            let report = match rt.block_on(run_sync_cycle(&st.vault, &client)) {
                Ok(r) => r,
                Err(SyncError::AuthRequired) => {
                    active_tok = try_refresh_vault_token(&rt, &st.vault, &normalized_url)?;
                    let retry_client = make_client(&active_tok)?;
                    rt.block_on(run_sync_cycle(&st.vault, &retry_client))
                        .map_err(|e| e.to_string())?
                }
                Err(e) => return Err(e.to_string()),
            };
            let _ = active_tok;
            Ok(json!({
                "pushed_ok": report.pushed_ok,
                "conflicted": report.conflicted,
                "pulled": report.pulled,
                "last_server_seq": report.last_server_seq,
            }))
        })
    }

    /// Resolves a quarantined conflict (`keep_server`, `keep_local`, or `export_payload`).
    #[must_use]
    pub fn handle_resolve_conflict(conflict_id: &str, strategy: &str) -> String {
        with_state(|st| {
            let resolution = match strategy {
                "accept_server" | "keep_server" => ConflictResolution::AcceptServer,
                "rebase_and_resubmit" | "keep_local" => ConflictResolution::RebaseAndResubmit,
                "save_as_new_draft" => ConflictResolution::SaveAsNewDraft,
                "export_payload" => {
                    let list = local_repo::list_open_local_conflicts(&st.vault)
                        .map_err(|e| e.to_string())?;
                    if let Some(c) = list.into_iter().find(|c| c.id.to_string() == conflict_id) {
                        let bundle = export_conflict_bundle(&c).map_err(|e| e.to_string())?;
                        action_resolve_conflict(
                            &st.vault,
                            conflict_id,
                            ConflictResolution::ExportPayload,
                        )
                        .map_err(|e| e.to_string())?;
                        return Ok(json!({ "resolved": true, "exported_bundle": bundle }));
                    }
                    return Err("conflict not found".to_owned());
                }
                _ => return Err("unknown resolution strategy".to_owned()),
            };
            action_resolve_conflict(&st.vault, conflict_id, resolution)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "resolved": true }))
        })
    }

    /// Sets, persists in encrypted SQLCipher, and locks an Argon2id local PIN.
    #[must_use]
    pub fn handle_set_pin(pin: &str) -> String {
        with_state(|st| {
            let hash = hash_local_pin(&SecretString::from(pin))?;
            ca::set_setting(&st.vault, "pin_hash", &hash).map_err(|e| e.to_string())?;
            st.pin_hash = Some(hash);
            st.pin_locked = true;
            Ok(json!({ "pin_set": true, "pin_locked": true }))
        })
    }

    /// Unified JSON-RPC command dispatcher for full Android Compose core accounting features.
    #[must_use]
    pub fn handle_invoke(command: &str, payload_json: &str) -> String {
        let p: Value = if payload_json.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str(payload_json) {
                Ok(v) => v,
                Err(e) => return err_json(format!("invalid payload json: {e}")),
            }
        };

        let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let opt_s = |k: &str| {
            p.get(k)
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
                .map(str::to_owned)
        };

        match command.trim() {
            "parse_bank_sms" => ok_json(ca::parse_iranian_bank_sms(&s("text"))),
            "jalali_convert" => {
                let y = p
                    .get("year")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok());
                let m = p
                    .get("month")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok());
                let d = p
                    .get("day")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok());
                match ca::convert_jalali(opt_s("iso_date").as_deref(), y, m, d) {
                    Ok(conv) => ok_json(conv),
                    Err(e) => err_json(e.to_string()),
                }
            }
            "list_business_slots" => {
                let base = PathBuf::from(s("data_dir"));
                let slots_root = base.join("slots");
                let mut names: Vec<String> = Vec::new();
                if let Ok(rd) = std::fs::read_dir(slots_root) {
                    for ent in rd.flatten() {
                        if ent.path().is_dir()
                            && let Some(n) = ent.file_name().to_str()
                        {
                            names.push(n.to_owned());
                        }
                    }
                }
                names.sort();
                if names.is_empty() {
                    names.push("default-business".to_owned());
                }
                ok_json(names)
            }
            "dashboard_full" => with_state(|st| {
                ca::compute_full_dashboard(
                    &st.vault,
                    &st.slot,
                    st.pin_hash.is_some(),
                    st.pin_locked,
                )
                .map_err(|e| e.to_string())
            }),
            "create_account" => with_state(|st| {
                let id =
                    ca::create_account_local(&st.vault, &s("code"), &s("name"), &s("account_type"))
                        .map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "create_person_full" => with_state(|st| {
                let input: ca::NewPersonFull =
                    serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                let id =
                    ca::create_person_full_local(&st.vault, &input).map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "search_persons" => with_state(|st| {
                let q = s("query");
                let all = ca::list_persons_full_local(&st.vault, 200).map_err(|e| e.to_string())?;
                if q.trim().is_empty() {
                    return Ok(json!(all));
                }
                let matched = local_repo::search_persons_fts(&st.vault, &q, 100)
                    .map_err(|e| e.to_string())?;
                let ids: std::collections::HashSet<String> =
                    matched.into_iter().map(|(id, _, _, _)| id).collect();
                let filtered: Vec<_> = all.into_iter().filter(|x| ids.contains(&x.id)).collect();
                Ok(json!(filtered))
            }),
            "create_product_full" => with_state(|st| {
                let input: ca::NewProductFull =
                    serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                let id =
                    ca::create_product_full_local(&st.vault, &input).map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "search_products" => with_state(|st| {
                let q = s("query");
                let all =
                    ca::list_products_full_local(&st.vault, 200).map_err(|e| e.to_string())?;
                if q.trim().is_empty() {
                    return Ok(json!(all));
                }
                let matched = local_repo::search_products_fts(&st.vault, &q, 100)
                    .map_err(|e| e.to_string())?;
                let ids: std::collections::HashSet<String> =
                    matched.into_iter().map(|(id, _, _, _)| id).collect();
                let filtered: Vec<_> = all.into_iter().filter(|x| ids.contains(&x.id)).collect();
                Ok(json!(filtered))
            }),
            "create_warehouse" => with_state(|st| {
                let id =
                    ca::create_warehouse_local(&st.vault, &s("name")).map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "create_warehouse_doc" => with_state(|st| {
                let prov = ca::create_warehouse_doc_local(
                    &st.vault,
                    &s("doc_type"),
                    &s("product_id"),
                    &s("quantity"),
                    &s("unit_cost"),
                    opt_s("document_date").as_deref(),
                    opt_s("notes").as_deref(),
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "provisional_code": prov }))
            }),
            "create_bank_account" => with_state(|st| {
                let id = ca::create_bank_account_local(
                    &st.vault,
                    &s("name"),
                    opt_s("bank_name").as_deref(),
                    opt_s("card_number").as_deref(),
                    opt_s("sheba_number").as_deref(),
                    &s("opening_balance"),
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "create_cash_register" => with_state(|st| {
                let id =
                    ca::create_cash_register_local(&st.vault, &s("name"), &s("opening_balance"))
                        .map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "create_petty_cash" => with_state(|st| {
                let id = ca::create_petty_cash_local(
                    &st.vault,
                    &s("name"),
                    opt_s("holder_name").as_deref(),
                    &s("opening_balance"),
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "create_treasury_entry" => with_state(|st| {
                let input: ca::NewTreasuryEntry =
                    serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                let prov = ca::create_treasury_entry_local(&st.vault, &input)
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "provisional_code": prov }))
            }),
            "create_check" => with_state(|st| {
                let input: ca::NewCheckInput =
                    serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                let id = ca::create_check_local(&st.vault, &input).map_err(|e| e.to_string())?;
                Ok(json!({ "id": id }))
            }),
            "update_check_status" => with_state(|st| {
                ca::update_check_status_local(
                    &st.vault,
                    &s("check_id"),
                    &s("status"),
                    opt_s("bank_account_id").as_deref(),
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "updated": true }))
            }),
            "create_invoice_full" => with_state(|st| {
                let input: ca::NewInvoiceFull =
                    serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                let res =
                    ca::create_invoice_full_local(&st.vault, &input).map_err(|e| e.to_string())?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }),
            "post_journal_voucher" => with_state(|st| {
                let lines: Vec<ca::JournalVoucherLineInput> = p
                    .get("lines")
                    .cloned()
                    .ok_or_else(|| "lines are required".to_owned())
                    .and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))?;
                let prov = ca::post_journal_voucher_local(
                    &st.vault,
                    opt_s("document_date").as_deref(),
                    &s("description"),
                    &lines,
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "provisional_code": prov }))
            }),
            "financial_reports" => {
                with_state(|st| ca::compute_financial_reports(&st.vault).map_err(|e| e.to_string()))
            }
            "update_settings" => with_state(|st| {
                for key in ["business_name", "currency_unit", "default_vat"] {
                    if let Some(val) = opt_s(key) {
                        ca::set_setting(&st.vault, key, &val).map_err(|e| e.to_string())?;
                    }
                }
                if let Some(raw_brand) = opt_s("brand_name") {
                    let clean = validate_brand_name(&raw_brand).map_err(str::to_owned)?;
                    ca::set_setting(&st.vault, "brand_name", &clean).map_err(|e| e.to_string())?;
                }
                let clear_logo = p
                    .get("clear_brand_logo")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if clear_logo {
                    ca::delete_setting(&st.vault, "brand_logo_mime").map_err(|e| e.to_string())?;
                    ca::delete_setting(&st.vault, "brand_logo_base64")
                        .map_err(|e| e.to_string())?;
                } else if let Some(raw_b64) = opt_s("brand_logo_base64") {
                    let bytes = BASE64_STANDARD
                        .decode(raw_b64.trim())
                        .map_err(|e| format!("invalid base64 logo: {e}"))?;
                    let declared_mime = opt_s("brand_logo_mime");
                    let canonical_mime = validate_logo_bytes(declared_mime.as_deref(), &bytes)
                        .map_err(str::to_owned)?;
                    let canonical_b64 = BASE64_STANDARD.encode(&bytes);
                    ca::set_setting(&st.vault, "brand_logo_mime", canonical_mime)
                        .map_err(|e| e.to_string())?;
                    ca::set_setting(&st.vault, "brand_logo_base64", &canonical_b64)
                        .map_err(|e| e.to_string())?;
                }
                if let Some(raw_url_val) = p.get("custom_server_url").and_then(Value::as_str) {
                    if raw_url_val.trim().is_empty() {
                        ca::delete_setting(&st.vault, "custom_server_url")
                            .map_err(|e| e.to_string())?;
                    } else {
                        let norm = normalize_custom_server_url(raw_url_val)?;
                        ca::set_setting(&st.vault, "custom_server_url", &norm)
                            .map_err(|e| e.to_string())?;
                    }
                }
                Ok(json!({ "updated": true }))
            }),
            "server_login" => with_state(|st| {
                let norm_url = normalize_custom_server_url(&s("server_url"))?;
                let identifier = s("identifier");
                let password = s("password");
                if identifier.trim().is_empty() || password.is_empty() {
                    return Err("identifier and password are required".to_owned());
                }
                let dev_id = local_repo::get_sync_meta(&st.vault)
                    .map_err(|e| e.to_string())?
                    .device_id;
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?;
                let pair = rt
                    .block_on(login_remote(&norm_url, &identifier, &password, dev_id))
                    .map_err(|e| e.to_string())?;
                let tok = SecretString::from(pair.access_token.clone());
                let businesses = rt
                    .block_on(list_remote_businesses(&norm_url, &tok))
                    .unwrap_or_default();
                let first_biz_id = businesses.first().map(|b| b.id);
                if let Some(biz_id) = first_biz_id {
                    let _ = local_repo::update_sync_business_id(&st.vault, biz_id);
                }
                let email = pair
                    .user
                    .email
                    .as_deref()
                    .or(pair.user.mobile.as_deref())
                    .unwrap_or(identifier.trim());
                let _ = ca::set_setting(&st.vault, "custom_server_url", &norm_url);
                save_vault_tokens(
                    &st.vault,
                    &pair.access_token,
                    Some(&pair.refresh_token),
                    Some(email),
                );
                Ok(json!({
                    "logged_in": true,
                    "email": email,
                    "business_id": first_biz_id.map(|id| id.to_string()),
                    "businesses": businesses,
                }))
            }),
            "server_logout" => with_state(|st| {
                let raw_url = opt_s("server_url")
                    .or_else(|| {
                        ca::get_setting(&st.vault, "custom_server_url")
                            .ok()
                            .flatten()
                    })
                    .unwrap_or_default();
                if let Ok(norm_url) = normalize_custom_server_url(&raw_url)
                    && let Ok(Some(tok)) = ca::get_setting(&st.vault, "auth_access_token")
                    && !tok.trim().is_empty()
                    && let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                {
                    let _ = rt.block_on(logout_remote(&norm_url, &SecretString::from(tok)));
                }
                clear_vault_tokens(&st.vault);
                Ok(json!({ "logged_out": true }))
            }),
            "fetch_sync_clients" => with_state(|st| {
                let raw_url = opt_s("server_url")
                    .or_else(|| {
                        ca::get_setting(&st.vault, "custom_server_url")
                            .ok()
                            .flatten()
                    })
                    .unwrap_or_default();
                let norm_url = normalize_custom_server_url(&raw_url)?;
                let meta = local_repo::get_sync_meta(&st.vault).map_err(|e| e.to_string())?;
                let biz_id = opt_s("business_id")
                    .and_then(|id| uuid::Uuid::parse_str(&id).ok())
                    .map(BusinessId::from_uuid)
                    .unwrap_or(meta.business_id);
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?;
                let explicit = opt_s("access_token").unwrap_or_default();
                let mut active_tok = match resolve_vault_access_token(&st.vault, &explicit) {
                    Some(t) => t,
                    None => try_refresh_vault_token(&rt, &st.vault, &norm_url)?,
                };
                let tok = SecretString::from(active_tok.clone());
                let clients = match rt.block_on(fetch_sync_clients(&norm_url, &tok, biz_id)) {
                    Ok(c) => c,
                    Err(SyncError::AuthRequired) => {
                        active_tok = try_refresh_vault_token(&rt, &st.vault, &norm_url)?;
                        rt.block_on(fetch_sync_clients(
                            &norm_url,
                            &SecretString::from(active_tok.clone()),
                            biz_id,
                        ))
                        .map_err(|e| e.to_string())?
                    }
                    Err(e) => return Err(e.to_string()),
                };
                let my_status = rt
                    .block_on(fetch_my_sync_status(
                        &norm_url,
                        &SecretString::from(active_tok),
                        biz_id,
                        meta.device_id,
                    ))
                    .ok()
                    .flatten();
                Ok(json!({
                    "current_device_id": meta.device_id.to_string(),
                    "my_status": my_status,
                    "clients": clients,
                }))
            }),
            "get_branding" => with_state(|st| {
                let brand_name = ca::get_setting(&st.vault, "brand_name")
                    .map_err(|e| e.to_string())?
                    .filter(|v| !v.trim().is_empty())
                    .or_else(|| ca::get_setting(&st.vault, "business_name").ok().flatten())
                    .unwrap_or_else(|| st.slot.clone());
                let logo_mime = ca::get_setting(&st.vault, "brand_logo_mime")
                    .map_err(|e| e.to_string())?
                    .filter(|v| !v.trim().is_empty());
                let logo_base64 = ca::get_setting(&st.vault, "brand_logo_base64")
                    .map_err(|e| e.to_string())?
                    .filter(|v| !v.trim().is_empty());
                let custom_server_url = ca::get_setting(&st.vault, "custom_server_url")
                    .map_err(|e| e.to_string())?
                    .unwrap_or_default();
                Ok(json!({
                    "brand_name": brand_name,
                    "logo_mime": logo_mime,
                    "logo_base64": logo_base64,
                    "custom_server_url": custom_server_url,
                }))
            }),
            "fetch_remote_branding" => {
                let norm_url = match normalize_custom_server_url(&s("server_url")) {
                    Ok(u) => u,
                    Err(e) => return err_json(e),
                };
                let token_opt = opt_s("access_token")
                    .or_else(|| {
                        state_cell().lock().ok().and_then(|g| {
                            g.as_ref().and_then(|st| {
                                ca::get_setting(&st.vault, "auth_access_token")
                                    .ok()
                                    .flatten()
                                    .filter(|v| !v.trim().is_empty())
                            })
                        })
                    })
                    .map(SecretString::from);
                let biz_opt = opt_s("business_id")
                    .and_then(|id| uuid::Uuid::parse_str(&id).ok())
                    .map(BusinessId::from_uuid)
                    .or_else(|| {
                        state_cell().lock().ok().and_then(|g| {
                            g.as_ref()
                                .and_then(|st| local_repo::get_sync_meta(&st.vault).ok())
                                .map(|m| m.business_id)
                        })
                    });
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => return err_json(e.to_string()),
                };
                match rt.block_on(fetch_remote_branding(
                    &norm_url,
                    token_opt.as_ref(),
                    biz_opt,
                )) {
                    Ok(dto) => {
                        if let Ok(guard) = state_cell().lock()
                            && let Some(st) = guard.as_ref()
                        {
                            let _ = ca::set_setting(&st.vault, "custom_server_url", &norm_url);
                            let _ = ca::set_setting(&st.vault, "brand_name", &dto.brand_name);
                            match (&dto.logo_mime, &dto.logo_base64) {
                                (Some(m), Some(b)) => {
                                    let _ = ca::set_setting(&st.vault, "brand_logo_mime", m);
                                    let _ = ca::set_setting(&st.vault, "brand_logo_base64", b);
                                }
                                _ => {
                                    let _ = ca::delete_setting(&st.vault, "brand_logo_mime");
                                    let _ = ca::delete_setting(&st.vault, "brand_logo_base64");
                                }
                            }
                        }
                        ok_json(json!({
                            "brand_name": dto.brand_name,
                            "logo_mime": dto.logo_mime,
                            "logo_base64": dto.logo_base64,
                            "logo_url": dto.logo_url,
                            "updated_at": dto.updated_at,
                            "normalized_server_url": norm_url,
                        }))
                    }
                    Err(e) => err_json(e.to_string()),
                }
            }
            "push_remote_branding" => {
                let norm_url = match normalize_custom_server_url(&s("server_url")) {
                    Ok(u) => u,
                    Err(e) => return err_json(e),
                };
                let token_raw = match opt_s("access_token").or_else(|| {
                    state_cell().lock().ok().and_then(|g| {
                        g.as_ref().and_then(|st| {
                            ca::get_setting(&st.vault, "auth_access_token")
                                .ok()
                                .flatten()
                                .filter(|v| !v.trim().is_empty())
                        })
                    })
                }) {
                    Some(t) => t,
                    None => {
                        let refreshed = state_cell().lock().ok().and_then(|g| {
                            let st = g.as_ref()?;
                            let rt = tokio::runtime::Builder::new_current_thread()
                                .enable_all()
                                .build()
                                .ok()?;
                            try_refresh_vault_token(&rt, &st.vault, &norm_url).ok()
                        });
                        match refreshed {
                            Some(t) => t,
                            None => return err_json("sign in to the server first"),
                        }
                    }
                };
                let clean_name = match validate_brand_name(&s("brand_name")) {
                    Ok(n) => n,
                    Err(e) => return err_json(e),
                };
                let clear_logo = p
                    .get("clear_logo")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let instance_wide = p
                    .get("instance_wide")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let (logo_mime, logo_base64) = if clear_logo {
                    (None, None)
                } else if let Some(raw_b64) = opt_s("logo_base64") {
                    let bytes = match BASE64_STANDARD.decode(raw_b64.trim()) {
                        Ok(b) => b,
                        Err(e) => return err_json(format!("invalid base64 logo: {e}")),
                    };
                    let declared = opt_s("logo_mime");
                    let canonical = match validate_logo_bytes(declared.as_deref(), &bytes) {
                        Ok(m) => m,
                        Err(e) => return err_json(e),
                    };
                    (
                        Some(canonical.to_owned()),
                        Some(BASE64_STANDARD.encode(&bytes)),
                    )
                } else {
                    (None, None)
                };
                let biz_id = opt_s("business_id")
                    .and_then(|id| uuid::Uuid::parse_str(&id).ok())
                    .map(BusinessId::from_uuid)
                    .or_else(|| {
                        state_cell().lock().ok().and_then(|g| {
                            g.as_ref()
                                .and_then(|st| local_repo::get_sync_meta(&st.vault).ok())
                                .map(|m| m.business_id)
                        })
                    })
                    .unwrap_or_else(|| BusinessId::from_uuid(uuid::Uuid::nil()));
                let req = UpdateBrandingRequest {
                    brand_name: clean_name,
                    logo_mime,
                    logo_base64,
                    clear_logo,
                };
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => return err_json(e.to_string()),
                };
                let push_res = match rt.block_on(push_remote_branding(
                    &norm_url,
                    &SecretString::from(token_raw),
                    biz_id,
                    &req,
                    instance_wide,
                )) {
                    Err(SyncError::AuthRequired) => {
                        let refreshed = state_cell().lock().ok().and_then(|g| {
                            let st = g.as_ref()?;
                            try_refresh_vault_token(&rt, &st.vault, &norm_url).ok()
                        });
                        if let Some(new_tok) = refreshed {
                            rt.block_on(push_remote_branding(
                                &norm_url,
                                &SecretString::from(new_tok),
                                biz_id,
                                &req,
                                instance_wide,
                            ))
                        } else {
                            Err(SyncError::AuthRequired)
                        }
                    }
                    other => other,
                };
                match push_res {
                    Ok(dto) => {
                        if let Ok(guard) = state_cell().lock()
                            && let Some(st) = guard.as_ref()
                        {
                            let _ = ca::set_setting(&st.vault, "custom_server_url", &norm_url);
                            let _ = ca::set_setting(&st.vault, "brand_name", &dto.brand_name);
                            match (&dto.logo_mime, &dto.logo_base64) {
                                (Some(m), Some(b)) => {
                                    let _ = ca::set_setting(&st.vault, "brand_logo_mime", m);
                                    let _ = ca::set_setting(&st.vault, "brand_logo_base64", b);
                                }
                                _ => {
                                    let _ = ca::delete_setting(&st.vault, "brand_logo_mime");
                                    let _ = ca::delete_setting(&st.vault, "brand_logo_base64");
                                }
                            }
                        }
                        ok_json(dto)
                    }
                    Err(e) => err_json(e.to_string()),
                }
            }
            "lock_now" => with_state(|st| {
                if st.pin_hash.is_some() {
                    st.pin_locked = true;
                }
                Ok(json!({ "pin_locked": st.pin_locked }))
            }),
            "unlock_biometric" => with_state(|st| {
                st.pin_locked = false;
                Ok(json!({ "pin_locked": false }))
            }),
            "clear_pin" => with_state(|st| {
                ca::delete_setting(&st.vault, "pin_hash").map_err(|e| e.to_string())?;
                st.pin_hash = None;
                st.pin_locked = false;
                Ok(json!({ "pin_set": false, "pin_locked": false }))
            }),
            "export_csv" => with_state(|st| {
                let (filename, csv) =
                    action_export_documents_csv(&st.vault, "hesabix-documents.csv")
                        .map_err(|e| e.to_string())?;
                Ok(json!({ "filename": filename, "csv": csv }))
            }),
            "list_projects" => with_state(|st| {
                hesabix_local_db::parity_offline::list_projects(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "create_project" => with_state(|st| {
                hesabix_local_db::parity_offline::create_project(
                    &st.vault,
                    p["code"].as_str().unwrap_or("PRJ"),
                    p["name"].as_str().unwrap_or("Project"),
                    p["budget"].as_str().unwrap_or("0"),
                )
                .map_err(|e| e.to_string())
            }),
            "list_frequent_descriptions" => with_state(|st| {
                hesabix_local_db::parity_offline::list_frequent_descriptions(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "create_frequent_description" => with_state(|st| {
                hesabix_local_db::parity_offline::create_frequent_description(
                    &st.vault,
                    p["scope"].as_str().unwrap_or("journal"),
                    p["text_body"].as_str().unwrap_or(""),
                )
                .map_err(|e| e.to_string())
            }),
            "save_table_preset" => with_state(|st| {
                let preset = p.get("preset_json").cloned().unwrap_or_else(|| json!({}));
                hesabix_local_db::parity_offline::save_table_preset(
                    &st.vault,
                    p["table_key"].as_str().unwrap_or("default"),
                    &preset,
                )
                .map_err(|e| e.to_string())
            }),
            "list_table_presets" => with_state(|st| {
                hesabix_local_db::parity_offline::list_table_presets(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "list_price_lists" => with_state(|st| {
                hesabix_local_db::parity_offline::list_price_lists(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "create_price_list" => with_state(|st| {
                let items = p.get("items_json").cloned().unwrap_or_else(|| json!([]));
                hesabix_local_db::parity_offline::create_price_list(
                    &st.vault,
                    p["name"].as_str().unwrap_or("Price List"),
                    p["currency_code"].as_str().unwrap_or("IRR"),
                    &items,
                )
                .map_err(|e| e.to_string())
            }),
            "list_boms" => with_state(|st| {
                hesabix_local_db::parity_offline::list_boms(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "create_bom" => with_state(|st| {
                let comps = p
                    .get("components_json")
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                hesabix_local_db::parity_offline::create_bom(
                    &st.vault,
                    p["product_id"].as_str(),
                    p["name"].as_str().unwrap_or("BOM"),
                    p["overhead_cost"].as_str().unwrap_or("0"),
                    &comps,
                )
                .map_err(|e| e.to_string())
            }),
            "list_crm_leads" => with_state(|st| {
                hesabix_local_db::parity_offline::list_crm_leads(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "create_crm_lead" => with_state(|st| {
                hesabix_local_db::parity_offline::create_crm_lead(
                    &st.vault,
                    p["full_name"].as_str().unwrap_or("Lead"),
                    p["phone"].as_str(),
                    p["stage"].as_str().unwrap_or("new"),
                    p["estimated_value"].as_str().unwrap_or("0"),
                )
                .map_err(|e| e.to_string())
            }),
            "list_distribution_visits" => with_state(|st| {
                hesabix_local_db::parity_offline::list_distribution_visits(&st.vault)
                    .map(Value::Array)
                    .map_err(|e| e.to_string())
            }),
            "create_distribution_visit" => with_state(|st| {
                hesabix_local_db::parity_offline::create_distribution_visit(
                    &st.vault,
                    p["route_name"].as_str(),
                    p["person_name"].as_str().unwrap_or("Customer"),
                    p["visit_date"].as_str().unwrap_or("2026-12-19"),
                    p["outcome"].as_str().unwrap_or("visited"),
                )
                .map_err(|e| e.to_string())
            }),
            "list_offline_modules" => with_state(|st| {
                let items =
                    hesabix_local_db::parity_offline::list_offline_modules_summary(&st.vault)
                        .map_err(|e| e.to_string())?;
                serde_json::to_value(items).map_err(|e| e.to_string())
            }),
            _ => err_json(format!("unknown native command: {command}")),
        }
    }

    /// Verifies and unlocks the local Argon2id PIN gate.
    #[must_use]
    pub fn handle_verify_pin(pin: &str) -> String {
        with_state(|st| {
            let Some(ref hash) = st.pin_hash else {
                return Ok(json!({ "verified": true, "pin_locked": false }));
            };
            let ok = verify_local_pin(&SecretString::from(pin), hash)?;
            if ok {
                st.pin_locked = false;
                Ok(json!({ "verified": true, "pin_locked": false }))
            } else {
                Err("invalid PIN".to_owned())
            }
        })
    }

    /// Checks whether voluntary logout would discard unsynced offline operations.
    #[must_use]
    pub fn handle_check_logout() -> String {
        with_state(|st| match check_voluntary_logout(&st.vault) {
            Ok(LogoutCheck::SafeToWipe) => Ok(json!({ "safe": true, "pending_ops": 0 })),
            Ok(LogoutCheck::WarnUnsynced { pending_ops }) => {
                Ok(json!({ "safe": false, "pending_ops": pending_ops }))
            }
            Err(e) => Err(e.to_string()),
        })
    }

    /// Wipes the encrypted SQLCipher vault files and salt slot.
    #[must_use]
    pub fn handle_wipe_vault() -> String {
        let mut guard = match state_cell().lock() {
            Ok(g) => g,
            Err(_) => return err_json("vault state lock poisoned"),
        };
        let Some(st) = guard.take() else {
            return err_json("vault is not open");
        };
        let salt_dir = st.base_dir.join("salts");
        let provider = match PassphraseKeyProvider::new(&salt_dir, SecretString::from("wipe-slot"))
        {
            Ok(p) => p,
            Err(e) => return err_json(e.to_string()),
        };
        match wipe_business_vault(st.vault, &provider, &st.slot) {
            Ok(()) => ok_json(json!({ "wiped": true })),
            Err(e) => err_json(e.to_string()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::Value;

        static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

        fn parse(s: &str) -> Value {
            serde_json::from_str(s).unwrap_or(Value::Null)
        }

        #[test]
        fn full_offline_android_bridge_lifecycle() {
            let _test_guard = TEST_LOCK
                .get_or_init(|| Mutex::new(()))
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let tmp = std::env::temp_dir().join(format!("hbx-and-ffi-{}", uuid::Uuid::now_v7()));
            let tmp_str = tmp.to_string_lossy().to_string();

            assert_eq!(parse(&handle_version())["ok"], true);
            assert_eq!(
                parse(&handle_open_vault(&tmp_str, "StrongPass#123", "slot-1"))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_create_person(
                    "C-101",
                    "شرکت آزمایشی",
                    "09120000000"
                ))["ok"],
                true
            );
            let found_p = parse(&handle_search_persons("آزمایشی"));
            assert_eq!(found_p["ok"], true);
            assert_eq!(found_p["data"].as_array().map(Vec::len), Some(1));

            assert_eq!(
                parse(&handle_create_product("P-201", "کالای تستی", "۱۲۵۰۰۰"))["ok"],
                true
            );
            let inv = parse(&handle_create_invoice("", "pos", "۱۲۵۰۰۰", "10", true));
            assert_eq!(inv["ok"], true);
            assert!(
                inv["data"]["provisional_code"]
                    .as_str()
                    .unwrap_or("")
                    .starts_with("OFF-")
            );

            assert_eq!(parse(&handle_validate_journal("5000", "5000"))["ok"], true);
            assert_eq!(parse(&handle_validate_journal("5000", "4000"))["ok"], false);

            let csv = parse(&handle_export_csv());
            assert_eq!(csv["ok"], true);
            assert!(
                csv["data"]["csv"]
                    .as_str()
                    .unwrap_or("")
                    .contains("provisional_code")
            );

            assert_eq!(parse(&handle_set_pin("1234"))["ok"], true);
            assert_eq!(parse(&handle_verify_pin("9999"))["ok"], false);
            assert_eq!(parse(&handle_verify_pin("1234"))["ok"], true);

            let logout = parse(&handle_check_logout());
            assert_eq!(logout["ok"], true);
            assert_eq!(logout["data"]["safe"], false);

            assert_eq!(parse(&handle_wipe_vault())["ok"], true);
            let _ = std::fs::remove_dir_all(&tmp);
        }

        #[test]
        fn invoke_full_core_accounting_and_sms_parser() {
            let _test_guard = TEST_LOCK
                .get_or_init(|| Mutex::new(()))
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let tmp = std::env::temp_dir().join(format!("hbx-and-full-{}", uuid::Uuid::now_v7()));
            let tmp_str = tmp.to_string_lossy().to_string();

            assert_eq!(
                parse(&handle_open_vault(&tmp_str, "StrongPass#123", "shop-a"))["ok"],
                true
            );

            // Offline Iranian Bank SMS parsing (Toman -> Rial × 10)
            let sms = parse(&handle_invoke(
                "parse_bank_sms",
                &json!({ "text": "بانک ملت\nواریز مبلغ ۲٬۵۰۰٬۰۰۰ تومان به کارت *4829" })
                    .to_string(),
            ));
            assert_eq!(sms["ok"], true);
            assert_eq!(sms["data"]["direction"], "inflow");
            assert_eq!(sms["data"]["amount_rial"], "25000000");
            assert_eq!(sms["data"]["account_tail"], "4829");

            // Create person, product, bank account, and Sayad check
            let person = parse(&handle_invoke(
                "create_person_full",
                &json!({ "alias_name": "فروشگاه امید", "phone": "09121112233", "opening_balance": "100000" }).to_string(),
            ));
            assert_eq!(person["ok"], true);
            let pid = person["data"]["id"].as_str().unwrap_or("").to_owned();

            let prod = parse(&handle_invoke(
                "create_product_full",
                &json!({ "name": "لپ‌تاپ", "sale_price": "20000000", "initial_stock": "5", "min_stock": "2" }).to_string(),
            ));
            assert_eq!(prod["ok"], true);
            let prod_id = prod["data"]["id"].as_str().unwrap_or("").to_owned();

            let bank = parse(&handle_invoke(
                "create_bank_account",
                &json!({ "name": "ملت جاری", "bank_name": "ملت", "opening_balance": "500000" })
                    .to_string(),
            ));
            assert_eq!(bank["ok"], true);
            let bid = bank["data"]["id"].as_str().unwrap_or("").to_owned();

            // Multi-line credit sales invoice decrements stock (5 -> 3) and increases person balance
            let inv = parse(&handle_invoke(
                "create_invoice_full",
                &json!({
                    "kind": "invoice_sales",
                    "person_id": pid,
                    "lines": [{ "product_id": prod_id, "product_name": "لپ‌تاپ", "quantity": "2", "unit_price": "100000" }],
                    "tax_percent": "10",
                    "payment_method": "credit",
                    "fa_locale": true
                }).to_string(),
            ));
            assert_eq!(inv["ok"], true);
            assert_eq!(inv["data"]["total_display"], "220000");

            // Register and clear a receivable Sayad check -> bank balance + 100000, person balance - 100000
            let chk = parse(&handle_invoke(
                "create_check",
                &json!({
                    "direction": "receivable",
                    "check_number": "100200",
                    "sayad_code": "1234567890123456",
                    "person_id": pid,
                    "bank_account_id": bid,
                    "due_date": "2026-12-25",
                    "amount": "100000"
                })
                .to_string(),
            ));
            assert_eq!(chk["ok"], true);
            let cid = chk["data"]["id"].as_str().unwrap_or("").to_owned();
            assert_eq!(
                parse(&handle_invoke(
                    "update_check_status",
                    &json!({ "check_id": cid, "status": "cleared" }).to_string(),
                ))["ok"],
                true
            );

            // Balanced multi-line journal voucher
            assert_eq!(
                parse(&handle_invoke(
                    "post_journal_voucher",
                    &json!({
                        "description": "سند آزمایشی",
                        "lines": [
                            { "account_code": "60101", "debit": "50000", "credit": "0" },
                            { "account_code": "10101", "debit": "0", "credit": "50000" }
                        ]
                    })
                    .to_string(),
                ))["ok"],
                true
            );

            // Verify dashboard KPIs & reports
            let dash = parse(&handle_invoke("dashboard_full", "{}"));
            assert_eq!(dash["ok"], true);
            assert_eq!(dash["data"]["kpis"]["bank_total"], "600000");
            assert_eq!(dash["data"]["products"][0]["stock_qty"], "3");
            assert_eq!(dash["data"]["persons"][0]["balance"], "220000");

            let rep = parse(&handle_invoke("financial_reports", "{}"));
            assert_eq!(rep["ok"], true);
            assert!(
                rep["data"]["trial_balance"]
                    .as_array()
                    .map(|a| !a.is_empty())
                    .unwrap_or(false)
            );

            // Jalali conversion
            let jc = parse(&handle_invoke(
                "jalali_convert",
                &json!({ "iso_date": "2026-03-21" }).to_string(),
            ));
            assert_eq!(jc["ok"], true);
            assert_eq!(jc["data"]["formatted"], "1405/01/01");

            // Persisted PIN across vault reopen
            assert_eq!(parse(&handle_set_pin("2580"))["ok"], true);
            let reopened = parse(&handle_open_vault(&tmp_str, "StrongPass#123", "shop-a"));
            assert_eq!(reopened["ok"], true);
            assert_eq!(reopened["data"]["pin_set"], true);
            assert_eq!(reopened["data"]["pin_locked"], true);
            assert_eq!(parse(&handle_verify_pin("2580"))["ok"], true);
            assert_eq!(
                parse(&handle_invoke("lock_now", "{}"))["data"]["pin_locked"],
                true
            );
            assert_eq!(
                parse(&handle_invoke("unlock_biometric", "{}"))["data"]["pin_locked"],
                false
            );
            assert_eq!(
                parse(&handle_invoke("dashboard_full", "{}"))["data"]["pin_locked"],
                false
            );

            // White-label branding & custom server URL persistence + validation
            let tiny_png_b64 = BASE64_STANDARD.encode([
                0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I',
                b'H', b'D', b'R',
            ]);
            let svg_b64 = BASE64_STANDARD.encode(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
            assert_eq!(
                parse(&handle_invoke(
                    "update_settings",
                    &json!({
                        "brand_name": "حسابداری آریا",
                        "brand_logo_mime": "image/png",
                        "brand_logo_base64": tiny_png_b64,
                        "custom_server_url": "https://erp.arya.ir:8443/"
                    })
                    .to_string(),
                ))["ok"],
                true
            );
            let br = parse(&handle_invoke("get_branding", "{}"));
            assert_eq!(br["ok"], true);
            assert_eq!(br["data"]["brand_name"], "حسابداری آریا");
            assert_eq!(br["data"]["logo_mime"], "image/png");
            assert_eq!(br["data"]["custom_server_url"], "https://erp.arya.ir:8443");
            // SVG must be rejected
            assert_eq!(
                parse(&handle_invoke(
                    "update_settings",
                    &json!({ "brand_logo_mime": "image/svg+xml", "brand_logo_base64": svg_b64 })
                        .to_string(),
                ))["ok"],
                false
            );
            // Clear logo works
            assert_eq!(
                parse(&handle_invoke(
                    "update_settings",
                    &json!({ "clear_brand_logo": true }).to_string(),
                ))["ok"],
                true
            );
            let br_cleared = parse(&handle_invoke("get_branding", "{}"));
            assert!(br_cleared["data"]["logo_base64"].is_null());

            // Encrypted auth session persists across vault reopen without leaking plaintext tokens.
            {
                let guard = state_cell().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(st) = guard.as_ref() {
                    save_vault_tokens(
                        &st.vault,
                        "secret-access-token",
                        Some("secret-refresh-token"),
                        Some("owner@arya.ir"),
                    );
                }
            }
            let reopened_open = parse(&handle_open_vault(&tmp_str, "StrongPass#123", "shop-a"));
            assert_eq!(reopened_open["ok"], true);
            let reopened_auth = parse(&handle_invoke("dashboard_full", "{}"));
            assert_eq!(reopened_auth["ok"], true);
            assert_eq!(reopened_auth["data"]["server_logged_in"], true);
            assert_eq!(reopened_auth["data"]["server_user_email"], "owner@arya.ir");
            let dash_s = reopened_auth.to_string();
            assert!(!dash_s.contains("secret-access-token"));
            assert!(!dash_s.contains("secret-refresh-token"));
            assert_eq!(parse(&handle_invoke("server_logout", "{}"))["ok"], true);
            let after_logout = parse(&handle_invoke("dashboard_full", "{}"));
            assert_eq!(after_logout["data"]["server_logged_in"], false);

            // Offline Wave 1-6 parity commands round-trip cleanly via handle_invoke.
            assert_eq!(
                parse(&handle_invoke(
                    "create_project",
                    &json!({ "code": "PRJ-9", "name": "پروژه آزمون", "budget": "9000000" })
                        .to_string(),
                ))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_invoke("list_projects", "{}"))["data"]
                    .as_array()
                    .map(Vec::len),
                Some(1)
            );
            assert_eq!(
                parse(&handle_invoke(
                    "create_frequent_description",
                    &json!({ "scope": "journal", "text_body": "شرح پرتکرار" }).to_string(),
                ))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_invoke(
                    "save_table_preset",
                    &json!({ "table_key": "persons", "preset_json": { "sort": "code" } })
                        .to_string(),
                ))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_invoke(
                    "create_price_list",
                    &json!({ "name": "عمده", "currency_code": "IRR", "items_json": [] })
                        .to_string(),
                ))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_invoke(
                    "create_bom",
                    &json!({ "name": "فرمول تولید", "overhead_cost": "1000", "components_json": [] })
                        .to_string(),
                ))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_invoke(
                    "create_crm_lead",
                    &json!({ "full_name": "سرنخ آزمایشی", "phone": "09121111111", "stage": "new", "estimated_value": "500000" })
                        .to_string(),
                ))["ok"],
                true
            );
            assert_eq!(
                parse(&handle_invoke(
                    "create_distribution_visit",
                    &json!({ "route_name": "شمال", "person_name": "فروشگاه", "visit_date": "2026-12-19", "outcome": "visited" })
                        .to_string(),
                ))["ok"],
                true
            );
            let mods = parse(&handle_invoke("list_offline_modules", "{}"));
            assert_eq!(mods["ok"], true);
            assert_eq!(mods["data"].as_array().map(Vec::len), Some(9));

            assert_eq!(parse(&handle_wipe_vault())["ok"], true);
            let _ = std::fs::remove_dir_all(&tmp);
        }
    }
}

fn read_jstring(env: &mut JNIEnv<'_>, s: &JString<'_>) -> String {
    env.get_string(s).map(|js| js.into()).unwrap_or_default()
}

fn to_jstring(env: &mut JNIEnv<'_>, payload: String) -> jstring {
    env.new_string(payload)
        .map(|js| js.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn jni_call<F>(env: &mut JNIEnv<'_>, f: F) -> jstring
where
    F: FnOnce() -> String,
{
    let out = catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| r#"{"ok":false,"error":"native panic caught safely"}"#.to_owned());
    to_jstring(env, out)
}

/// Returns core version metadata and Jalali date as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeVersion(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    jni_call(&mut env, bridge::handle_version)
}

/// Opens or creates an encrypted SQLCipher vault and returns the dashboard snapshot JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeOpenVault(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    data_dir: JString<'_>,
    passphrase: JString<'_>,
    business_slot: JString<'_>,
) -> jstring {
    let dir = read_jstring(&mut env, &data_dir);
    let pass = read_jstring(&mut env, &passphrase);
    let slot = read_jstring(&mut env, &business_slot);
    jni_call(&mut env, || bridge::handle_open_vault(&dir, &pass, &slot))
}

/// Returns the current SQLCipher dashboard snapshot as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeDashboard(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    jni_call(&mut env, bridge::handle_dashboard)
}

/// Creates a person record offline and queues an outbox mutation.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeCreatePerson(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    code: JString<'_>,
    name: JString<'_>,
    phone: JString<'_>,
) -> jstring {
    let c = read_jstring(&mut env, &code);
    let n = read_jstring(&mut env, &name);
    let p = read_jstring(&mut env, &phone);
    jni_call(&mut env, || bridge::handle_create_person(&c, &n, &p))
}

/// Searches local persons via ZWNJ-folded SQLCipher FTS5.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeSearchPersons(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    query: JString<'_>,
) -> jstring {
    let q = read_jstring(&mut env, &query);
    jni_call(&mut env, || bridge::handle_search_persons(&q))
}

/// Creates a product record offline using exact `Decimal` parsing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeCreateProduct(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    code: JString<'_>,
    name: JString<'_>,
    unit_price: JString<'_>,
) -> jstring {
    let c = read_jstring(&mut env, &code);
    let n = read_jstring(&mut env, &name);
    let price = read_jstring(&mut env, &unit_price);
    jni_call(&mut env, || bridge::handle_create_product(&c, &n, &price))
}

/// Searches local products via ZWNJ-folded SQLCipher FTS5.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeSearchProducts(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    query: JString<'_>,
) -> jstring {
    let q = read_jstring(&mut env, &query);
    jni_call(&mut env, || bridge::handle_search_products(&q))
}

/// Posts an offline invoice with an immutable `OFF-...` provisional badge.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeCreateInvoice(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    person_id: JString<'_>,
    description: JString<'_>,
    amount: JString<'_>,
    tax_percent: JString<'_>,
    fa_locale: jni::sys::jboolean,
) -> jstring {
    let pid = read_jstring(&mut env, &person_id);
    let desc = read_jstring(&mut env, &description);
    let amt = read_jstring(&mut env, &amount);
    let tax = read_jstring(&mut env, &tax_percent);
    let fa = fa_locale != 0;
    jni_call(&mut env, || {
        bridge::handle_create_invoice(&pid, &desc, &amt, &tax, fa)
    })
}

/// Validates double-entry debit/credit journal balance.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeValidateJournal(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    debit: JString<'_>,
    credit: JString<'_>,
) -> jstring {
    let d = read_jstring(&mut env, &debit);
    let c = read_jstring(&mut env, &credit);
    jni_call(&mut env, || bridge::handle_validate_journal(&d, &c))
}

/// Exports local documents as formula-safe CSV JSON payload.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeExportCsv(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    jni_call(&mut env, bridge::handle_export_csv)
}

/// Triggers a push-first-then-pull HTTPS delta sync cycle.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeTriggerSync(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    server_url: JString<'_>,
    access_token: JString<'_>,
) -> jstring {
    let url = read_jstring(&mut env, &server_url);
    let tok = read_jstring(&mut env, &access_token);
    jni_call(&mut env, || bridge::handle_trigger_sync(&url, &tok))
}

/// Resolves a quarantined conflict record in SQLCipher.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeResolveConflict(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    conflict_id: JString<'_>,
    strategy: JString<'_>,
) -> jstring {
    let cid = read_jstring(&mut env, &conflict_id);
    let strat = read_jstring(&mut env, &strategy);
    jni_call(&mut env, || bridge::handle_resolve_conflict(&cid, &strat))
}

/// Sets and activates an Argon2id local PIN lock.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeSetPin(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    pin: JString<'_>,
) -> jstring {
    let p = read_jstring(&mut env, &pin);
    jni_call(&mut env, || bridge::handle_set_pin(&p))
}

/// Verifies and unlocks an Argon2id local PIN lock.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeVerifyPin(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    pin: JString<'_>,
) -> jstring {
    let p = read_jstring(&mut env, &pin);
    jni_call(&mut env, || bridge::handle_verify_pin(&p))
}

/// Checks whether voluntary logout would discard unsynced operations.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeCheckLogout(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    jni_call(&mut env, bridge::handle_check_logout)
}

/// Wipes the encrypted SQLCipher vault files and salt slot.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeWipeVault(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    jni_call(&mut env, bridge::handle_wipe_vault)
}

/// Unified panic-safe JSON-RPC bridge for full core accounting, reports, SMS parsing, and Jalali dates.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_nativeInvoke(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    command: JString<'_>,
    payload_json: JString<'_>,
) -> jstring {
    let cmd = read_jstring(&mut env, &command);
    let payload = read_jstring(&mut env, &payload_json);
    jni_call(&mut env, || bridge::handle_invoke(&cmd, &payload))
}
