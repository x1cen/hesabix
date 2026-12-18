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
    use chrono::Utc;
    use hesabix_app::lock::{hash_local_pin, verify_local_pin};
    use hesabix_app::security::is_allowed_external_url;
    use hesabix_app::viewmodels::{
        LogoutCheck, action_create_invoice_offline, action_create_person_offline,
        action_create_product_offline, action_export_documents_csv, action_resolve_conflict,
        check_voluntary_logout, format_offline_receipt, parse_money_field,
        validate_manual_journal_lines,
    };
    use hesabix_core::calendar::JalaliDate;
    use hesabix_core::entities::PersonType;
    use hesabix_core::ids::{BusinessId, DeviceId, UserId};
    use hesabix_local_db::key_store::{DbKeyProvider, PassphraseKeyProvider};
    use hesabix_local_db::paths::vault_db_path;
    use hesabix_local_db::pool::LocalVault;
    use hesabix_local_db::repo as local_repo;
    use hesabix_local_db::wipe::wipe_business_vault;
    use hesabix_proto::i18n::Locale;
    use hesabix_proto::sync::ConflictResolution;
    use hesabix_sync::client::HttpSyncClient;
    use hesabix_sync::conflicts::export_conflict_bundle;
    use hesabix_sync::engine::run_sync_cycle;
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

        let salt_dir = base_dir.join("salts");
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
        let db_path = match vault_db_path(&base_dir, user_id, business_id) {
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

        let st = AndroidVaultState {
            vault,
            base_dir,
            slot,
            pin_hash: None,
            pin_locked: false,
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

    /// Runs a push-first-then-pull sync cycle against the remote HTTPS server.
    #[must_use]
    pub fn handle_trigger_sync(server_url: &str, access_token: &str) -> String {
        if !is_allowed_external_url(server_url) {
            return err_json("server URL must be a valid https:// endpoint (non-loopback)");
        }
        if access_token.trim().is_empty() {
            return err_json("access token is required");
        }
        with_state(|st| {
            let client =
                HttpSyncClient::new(server_url.trim(), SecretString::from(access_token.trim()))
                    .map_err(|e| e.to_string())?;
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            let report = rt
                .block_on(run_sync_cycle(&st.vault, &client))
                .map_err(|e| e.to_string())?;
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

    /// Sets and locks an Argon2id local PIN.
    #[must_use]
    pub fn handle_set_pin(pin: &str) -> String {
        with_state(|st| {
            let hash = hash_local_pin(&SecretString::from(pin))?;
            st.pin_hash = Some(hash);
            st.pin_locked = true;
            Ok(json!({ "pin_set": true, "pin_locked": true }))
        })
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

        fn parse(s: &str) -> Value {
            serde_json::from_str(s).unwrap_or(Value::Null)
        }

        #[test]
        fn full_offline_android_bridge_lifecycle() {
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
