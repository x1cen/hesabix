//! Full offline-first core accounting engine backed by encrypted SQLCipher (`0002` schema).
//!
//! Covers Chart of Accounts, Persons with live balances & roles, Products/Categories,
//! Warehouses & stock documents, Banks/Cash/Petty Cash, Treasury entries (receipt, payment,
//! expense, income, transfer), Sayad Checks with lifecycle transitions, Iranian Bank SMS
//! parsing, Multi-line 7-kind Invoices & POS, Double-Entry Journal Vouchers, Jalali date
//! conversion, and live Financial Reports (P&L, Trial Balance, Balance Sheet, AR/AP, 7-day
//! Sales vs Expense chart).
//!
//! Strictly uses exact base-10 `rust_decimal::Decimal` (`R-01`, zero floats, zero SQLite `REAL`).

use crate::error::LocalDbError;
use crate::pool::LocalVault;
use crate::repo;
use chrono::{Duration, NaiveDate, Utc};
use hesabix_core::calendar::{JALALI_MONTH_NAMES_FA, JalaliDate};
use hesabix_core::entities::{PersonType, ProductItemType};
use hesabix_core::ids::{DocumentId, IdempotencyKey, OpId, PersonId, ProductId};
use hesabix_core::numbering::ProvisionalCode;
use hesabix_core::text::{normalize_digits, search_fold};
use hesabix_proto::accounting::{PersonDto, ProductDto};
use rusqlite::{OptionalExtension, params};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::str::FromStr;
use uuid::Uuid;

/// Parses a localized decimal string (`۱۲۵٬۰۰۰٫۵۰` or `-1000`) exactly without floats.
#[must_use]
pub fn parse_decimal_lossy_zero(input: &str) -> Decimal {
    let cleaned = hesabix_core::text::sanitize_numeric_input(input.trim());
    if cleaned.is_empty() {
        return Decimal::ZERO;
    }
    Decimal::from_str(&cleaned).unwrap_or(Decimal::ZERO)
}

/// Parses a localized decimal string strictly returning an error on invalid input.
pub fn parse_decimal_strict(input: &str) -> Result<Decimal, LocalDbError> {
    let cleaned = hesabix_core::text::sanitize_numeric_input(input.trim());
    if cleaned.is_empty() {
        return Ok(Decimal::ZERO);
    }
    Decimal::from_str(&cleaned)
        .map_err(|_| LocalDbError::NotFound(format!("invalid decimal amount: {input}")))
}

fn fmt_dec(d: Decimal) -> String {
    let n = d.normalize();
    if n.is_zero() {
        "0".to_owned()
    } else {
        n.to_string()
    }
}

fn today_iso() -> String {
    Utc::now().date_naive().format("%Y-%m-%d").to_string()
}

fn iso_to_jalali_str(iso: &str) -> String {
    NaiveDate::parse_from_str(iso.trim(), "%Y-%m-%d")
        .ok()
        .and_then(|d| JalaliDate::from_gregorian(d).ok())
        .map(|j| format!("{:04}/{:02}/{:02}", j.year, j.month, j.day))
        .unwrap_or_else(|| iso.to_owned())
}

fn iso_to_jalali_short_fa(iso: &str) -> String {
    NaiveDate::parse_from_str(iso.trim(), "%Y-%m-%d")
        .ok()
        .and_then(|d| JalaliDate::from_gregorian(d).ok())
        .map(|j| {
            let m = usize::try_from(j.month.saturating_sub(1)).unwrap_or(0);
            let m_name = JALALI_MONTH_NAMES_FA.get(m).copied().unwrap_or("");
            format!("{} {}", j.day, m_name)
        })
        .unwrap_or_else(|| iso.to_owned())
}

fn next_code_in_tx(
    conn: &rusqlite::Connection,
    counter_key: &str,
    prefix: &str,
) -> Result<String, LocalDbError> {
    conn.execute(
        "INSERT OR IGNORE INTO local_device_counters (doc_type, next_seq) VALUES (?1, 1)",
        params![counter_key],
    )?;
    let seq: i64 = conn.query_row(
        "SELECT next_seq FROM local_device_counters WHERE doc_type = ?1",
        params![counter_key],
        |r| r.get(0),
    )?;
    conn.execute(
        "UPDATE local_device_counters SET next_seq = ?2 WHERE doc_type = ?1",
        params![counter_key, seq + 1],
    )?;
    Ok(format!("{prefix}-{seq:04}"))
}

fn next_prov_in_tx(conn: &rusqlite::Connection, doc_type: &str) -> Result<String, LocalDbError> {
    let device_short: String = conn
        .query_row("SELECT device_short FROM sync_meta WHERE id = 1", [], |r| {
            r.get(0)
        })
        .unwrap_or_else(|_| "AND01".to_owned());
    conn.execute(
        "INSERT OR IGNORE INTO local_device_counters (doc_type, next_seq) VALUES (?1, 1)",
        params![doc_type],
    )?;
    let seq: i64 = conn.query_row(
        "SELECT next_seq FROM local_device_counters WHERE doc_type = ?1",
        params![doc_type],
        |r| r.get(0),
    )?;
    conn.execute(
        "UPDATE local_device_counters SET next_seq = ?2 WHERE doc_type = ?1",
        params![doc_type, seq + 1],
    )?;
    let prov = ProvisionalCode::new(&device_short, u64::try_from(seq.max(1)).unwrap_or(1))?;
    Ok(prov.format_badge())
}

fn enqueue_outbox_in_tx(
    conn: &rusqlite::Connection,
    entity_type: &str,
    entity_id: &str,
    op_kind: &str,
    tier: &str,
    provisional_code: Option<&str>,
    payload: &Value,
) -> Result<OpId, LocalDbError> {
    let op_id = OpId::new_v7();
    let idem = IdempotencyKey::new_v7();
    let now = Utc::now().to_rfc3339();
    let payload_s = serde_json::to_string(payload)?;
    let now_ms = Utc::now().timestamp_millis().max(0);
    conn.execute(
        "INSERT INTO outbox_ops (op_id, idempotency_key, entity_type, entity_id, op_kind, tier, base_version, hlc_ms, hlc_logical, hlc_node, provisional_code, payload_json, status, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,0,?7,0,0,?8,?9,'queued',?10)",
        params![
            op_id.to_string(),
            idem.to_string(),
            entity_type,
            entity_id,
            op_kind,
            tier,
            now_ms,
            provisional_code,
            payload_s,
            now
        ],
    )?;
    Ok(op_id)
}

#[allow(clippy::too_many_arguments)]
fn insert_journal_line_in_tx(
    conn: &rusqlite::Connection,
    document_id: &str,
    account_code: &str,
    account_name: &str,
    account_type: &str,
    person_id: Option<&str>,
    debit: Decimal,
    credit: Decimal,
    description: Option<&str>,
) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO journal_lines (id, document_id, account_code, account_name, account_type, person_id, debit, credit, description, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            Uuid::now_v7().to_string(),
            document_id,
            account_code,
            account_name,
            account_type,
            person_id,
            fmt_dec(debit),
            fmt_dec(credit),
            description,
            now
        ],
    )?;
    Ok(())
}

/// Seeds a fresh offline workspace with standard Iranian Chart of Accounts, main warehouse,
/// and main cash register (idempotent).
pub fn seed_default_workspace(vault: &LocalVault) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    let default_accounts: &[(&str, &str, &str)] = &[
        ("10101", "صندوق", "asset"),
        ("10201", "بانک‌ها", "asset"),
        ("10301", "تنخواه‌گردان", "asset"),
        ("10401", "حساب‌های دریافتنی تجاری", "asset"),
        ("10501", "اسناد دریافتنی (چک)", "asset"),
        ("10601", "موجودی کالا", "asset"),
        ("20101", "حساب‌های پرداختنی تجاری", "liability"),
        ("20201", "اسناد پرداختنی (چک)", "liability"),
        ("20301", "مالیات بر ارزش افزوده پرداختنی", "liability"),
        ("30101", "سرمایه", "equity"),
        ("30201", "سود و زیان انباشته", "equity"),
        ("40101", "فروش کالا و خدمات", "revenue"),
        ("40201", "سایر درآمدها", "revenue"),
        ("50101", "بهای تمام‌شده کالای فروش‌رفته", "expense"),
        ("60101", "هزینه‌های عمومی و اداری", "expense"),
        ("60201", "تخفیفات نقدی فروش", "expense"),
    ];

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        for (code, name, acct_type) in default_accounts {
            tx.execute(
                "INSERT OR IGNORE INTO accounts (id, parent_id, code, name, account_type, server_version, sync_state, updated_at)
                 VALUES (?1, NULL, ?2, ?3, ?4, 0, 'synced', ?5)",
                params![Uuid::now_v7().to_string(), code, name, acct_type, now],
            )?;
        }
        let wh_count: i64 =
            tx.query_row("SELECT COUNT(*) FROM warehouses", [], |r| r.get(0))?;
        if wh_count == 0 {
            tx.execute(
                "INSERT OR IGNORE INTO warehouses (id, code, name, is_active, server_version, sync_state, updated_at)
                 VALUES (?1, 'WH-01', 'انبار مرکزی', 1, 0, 'synced', ?2)",
                params![Uuid::now_v7().to_string(), now],
            )?;
        }
        let cash_count: i64 =
            tx.query_row("SELECT COUNT(*) FROM cash_registers", [], |r| r.get(0))?;
        if cash_count == 0 {
            tx.execute(
                "INSERT OR IGNORE INTO cash_registers (id, code, name, balance, is_active, sync_state, created_at, updated_at)
                 VALUES (?1, 'CSH-01', 'صندوق اصلی', '0', 1, 'synced', ?2, ?2)",
                params![Uuid::now_v7().to_string(), now],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// Reads an encrypted local setting from `app_settings`.
pub fn get_setting(vault: &LocalVault, key: &str) -> Result<Option<String>, LocalDbError> {
    vault.with_conn(|conn| {
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(LocalDbError::from)
    })
}

/// Writes an encrypted local setting into `app_settings`.
pub fn set_setting(vault: &LocalVault, key: &str, value: &str) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now],
        )?;
        Ok(())
    })
}

/// Deletes a setting key from `app_settings`.
pub fn delete_setting(vault: &LocalVault, key: &str) -> Result<(), LocalDbError> {
    vault.with_conn(|conn| {
        conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
        Ok(())
    })
}

/// Local Chart of Accounts row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAccountRow {
    /// Account ID.
    pub id: String,
    /// Account code (`10101`, ...).
    pub code: String,
    /// Account name.
    pub name: String,
    /// Account type (`asset`, `liability`, `equity`, `revenue`, `expense`).
    pub account_type: String,
    /// Sync state.
    pub sync_state: String,
}

/// Creates a new local Chart of Accounts entry.
pub fn create_account_local(
    vault: &LocalVault,
    code: &str,
    name: &str,
    account_type: &str,
) -> Result<String, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let acct_type = match account_type.trim() {
        "asset" | "liability" | "equity" | "revenue" | "expense" => account_type.trim(),
        _ => "expense",
    };
    let payload =
        json!({ "id": id, "code": code.trim(), "name": name.trim(), "account_type": acct_type });
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO accounts (id, parent_id, code, name, account_type, server_version, sync_state, updated_at)
             VALUES (?1, NULL, ?2, ?3, ?4, 0, 'pending_sync', ?5)",
            params![id, code.trim(), name.trim(), acct_type, now],
        )?;
        let _ = enqueue_outbox_in_tx(&tx, "account", &id, "create", "master_merge", None, &payload)?;
        tx.commit()?;
        Ok(id)
    })
}

/// Lists all local Chart of Accounts rows ordered by code.
pub fn list_accounts_local(vault: &LocalVault) -> Result<Vec<LocalAccountRow>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, account_type, sync_state FROM accounts ORDER BY code ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LocalAccountRow {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    name: r.get(2)?,
                    account_type: r.get(3)?,
                    sync_state: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Full local person/counterparty summary with balance and contact metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalPersonFull {
    /// Person UUIDv7.
    pub id: String,
    /// Person code.
    pub code: String,
    /// Alias/display name.
    pub alias_name: String,
    /// Roles (`customer`, `supplier`, `employee`, ...).
    pub roles: Vec<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// National / Economic ID.
    pub national_id: Option<String>,
    /// Address.
    pub address: Option<String>,
    /// Live balance (`> 0` debtor owes business, `< 0` business owes creditor).
    pub balance: String,
    /// Sync state.
    pub sync_state: String,
}

/// Input parameters for creating a rich offline person.
#[derive(Debug, Clone, Deserialize)]
pub struct NewPersonFull {
    /// Optional code (auto-generated if blank).
    pub code: Option<String>,
    /// Required display name.
    pub alias_name: String,
    /// Role tags (`customer`, `supplier`, `employee`).
    pub roles: Option<Vec<String>>,
    /// Phone.
    pub phone: Option<String>,
    /// National ID.
    pub national_id: Option<String>,
    /// Address.
    pub address: Option<String>,
    /// Opening balance (decimal string; positive = owes us).
    pub opening_balance: Option<String>,
}

/// Creates a person offline with full contact details, roles, opening balance & FTS5 index.
pub fn create_person_full_local(
    vault: &LocalVault,
    input: &NewPersonFull,
) -> Result<String, LocalDbError> {
    let name = input.alias_name.trim();
    if name.is_empty() {
        return Err(LocalDbError::NotFound("person name is required".to_owned()));
    }
    let id = PersonId::new_v7();
    let id_s = id.to_string();
    let now = Utc::now().to_rfc3339();
    let fold = search_fold(name);
    let opening = parse_decimal_strict(input.opening_balance.as_deref().unwrap_or("0"))?;
    let role_list = input
        .roles
        .clone()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec!["customer".to_owned()]);
    let typed_roles: Vec<PersonType> = role_list
        .iter()
        .map(|r| match r.as_str() {
            "supplier" => PersonType::Supplier,
            "employee" => PersonType::Employee,
            "shareholder" => PersonType::Shareholder,
            _ => PersonType::Customer,
        })
        .collect();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let code = match input.code.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(c) => c.to_owned(),
            None => next_code_in_tx(&tx, "person_code", "P")?,
        };
        let dto = PersonDto {
            id,
            person_group_id: None,
            code: code.clone(),
            alias_name: name.to_owned(),
            person_types: typed_roles,
            phone: input.phone.clone().filter(|s| !s.trim().is_empty()),
            email: None,
            address: input.address.clone().filter(|s| !s.trim().is_empty()),
            national_id: input.national_id.clone().filter(|s| !s.trim().is_empty()),
            version: 0,
        };
        let types_json = serde_json::to_string(&dto.person_types)?;
        let payload = serde_json::to_value(&dto)?;
        tx.execute(
            "INSERT INTO persons (id, person_group_id, code, alias_name, search_fold, person_types_json, phone, email, address, national_id, server_version, sync_state, updated_at)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, 0, 'pending_sync', ?9)",
            params![
                id_s,
                code,
                name,
                fold,
                types_json,
                dto.phone,
                dto.address,
                dto.national_id,
                now
            ],
        )?;
        tx.execute(
            "INSERT INTO fts_persons (person_id, search_fold, code) VALUES (?1, ?2, ?3)",
            params![id_s, fold, code],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO person_meta (person_id, opening_balance, balance, credit_limit, notes, updated_at)
             VALUES (?1, ?2, ?2, '0', NULL, ?3)",
            params![id_s, fmt_dec(opening), now],
        )?;
        let _ = enqueue_outbox_in_tx(&tx, "person", &id_s, "create", "master_merge", None, &payload)?;
        tx.commit()?;
        Ok(id_s)
    })
}

/// Lists all local persons enriched with balances and contact details.
pub fn list_persons_full_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<LocalPersonFull>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT p.id, p.code, p.alias_name, p.person_types_json, p.phone, p.national_id, p.address,
                    COALESCE(m.balance, '0'), p.sync_state
             FROM persons p
             LEFT JOIN person_meta m ON m.person_id = p.id
             ORDER BY p.updated_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500)], |r| {
                let types_s: String = r.get(3)?;
                let roles: Vec<String> = serde_json::from_str(&types_s).unwrap_or_default();
                Ok(LocalPersonFull {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    alias_name: r.get(2)?,
                    roles,
                    phone: r.get(4)?,
                    national_id: r.get(5)?,
                    address: r.get(6)?,
                    balance: r.get(7)?,
                    sync_state: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Full local product/service summary with live stock quantity and low-stock threshold.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalProductFull {
    /// Product UUIDv7.
    pub id: String,
    /// Product SKU/code.
    pub code: String,
    /// Product/service name.
    pub name: String,
    /// `product` or `service`.
    pub item_type: String,
    /// Sale price (exact decimal string).
    pub sale_price: String,
    /// Purchase price (exact decimal string).
    pub purchase_price: String,
    /// Barcode.
    pub barcode: Option<String>,
    /// Unit label (`عدد`, `کیلو`, ...).
    pub unit: String,
    /// Category label.
    pub category_name: Option<String>,
    /// Live stock quantity (exact decimal string).
    pub stock_qty: String,
    /// Minimum stock alert threshold.
    pub min_stock: String,
    /// Sync state.
    pub sync_state: String,
}

/// Input parameters for creating a rich offline product/service.
#[derive(Debug, Clone, Deserialize)]
pub struct NewProductFull {
    /// Optional code (auto-generated if blank).
    pub code: Option<String>,
    /// Product/service name.
    pub name: String,
    /// `product` or `service`.
    pub item_type: Option<String>,
    /// Sale price (localized decimal string).
    pub sale_price: String,
    /// Purchase price (localized decimal string).
    pub purchase_price: Option<String>,
    /// Barcode.
    pub barcode: Option<String>,
    /// Unit label.
    pub unit: Option<String>,
    /// Category name.
    pub category_name: Option<String>,
    /// Initial stock quantity.
    pub initial_stock: Option<String>,
    /// Low-stock alert threshold.
    pub min_stock: Option<String>,
}

/// Creates a product/service offline with stock metadata, FTS5 index, and outbox op.
pub fn create_product_full_local(
    vault: &LocalVault,
    input: &NewProductFull,
) -> Result<String, LocalDbError> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(LocalDbError::NotFound(
            "product name is required".to_owned(),
        ));
    }
    let id = ProductId::new_v7();
    let id_s = id.to_string();
    let now = Utc::now().to_rfc3339();
    let fold = search_fold(name);
    let sale_price = hesabix_core::money::Money::parse_localized(&input.sale_price)
        .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
    let purchase_price = match input
        .purchase_price
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(p) => hesabix_core::money::Money::parse_localized(p)
            .map_err(|e| LocalDbError::NotFound(e.to_string()))?,
        None => hesabix_core::money::Money::ZERO,
    };
    let stock_qty = parse_decimal_strict(input.initial_stock.as_deref().unwrap_or("0"))?;
    let min_stock = parse_decimal_strict(input.min_stock.as_deref().unwrap_or("0"))?;
    let item_type_s = if input.item_type.as_deref() == Some("service") {
        "service"
    } else {
        "product"
    };
    let item_type = if item_type_s == "service" {
        ProductItemType::Service
    } else {
        ProductItemType::Product
    };
    let unit = input
        .unit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("عدد")
        .to_owned();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let code = match input.code.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(c) => c.to_owned(),
            None => next_code_in_tx(&tx, "product_code", "SKU")?,
        };
        let dto = ProductDto {
            id,
            category_id: None,
            code: code.clone(),
            name: name.to_owned(),
            item_type,
            sale_price,
            purchase_price,
            barcode: input.barcode.clone().filter(|s| !s.trim().is_empty()),
            unit: unit.clone(),
            version: 0,
        };
        let payload = serde_json::to_value(&dto)?;
        tx.execute(
            "INSERT INTO products (id, category_id, code, name, search_fold, item_type, sale_price, purchase_price, barcode, unit, server_version, sync_state, updated_at)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 'pending_sync', ?10)",
            params![
                id_s,
                code,
                name,
                fold,
                item_type_s,
                sale_price.to_normalized_string(),
                purchase_price.to_normalized_string(),
                dto.barcode,
                unit,
                now
            ],
        )?;
        tx.execute(
            "INSERT INTO fts_products (product_id, search_fold, code, barcode) VALUES (?1, ?2, ?3, ?4)",
            params![id_s, fold, code, dto.barcode.clone().unwrap_or_default()],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO product_meta (product_id, category_name, stock_qty, min_stock, tax_percent, notes, updated_at)
             VALUES (?1, ?2, ?3, ?4, '0', NULL, ?5)",
            params![
                id_s,
                input.category_name.clone().filter(|s| !s.trim().is_empty()),
                fmt_dec(stock_qty),
                fmt_dec(min_stock),
                now
            ],
        )?;
        let _ = enqueue_outbox_in_tx(&tx, "product", &id_s, "create", "master_merge", None, &payload)?;
        tx.commit()?;
        Ok(id_s)
    })
}

/// Lists all local products enriched with stock metadata.
pub fn list_products_full_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<LocalProductFull>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT p.id, p.code, p.name, p.item_type, p.sale_price, p.purchase_price, p.barcode, p.unit,
                    m.category_name, COALESCE(m.stock_qty, '0'), COALESCE(m.min_stock, '0'), p.sync_state
             FROM products p
             LEFT JOIN product_meta m ON m.product_id = p.id
             ORDER BY p.updated_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500)], |r| {
                Ok(LocalProductFull {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    name: r.get(2)?,
                    item_type: r.get(3)?,
                    sale_price: r.get(4)?,
                    purchase_price: r.get(5)?,
                    barcode: r.get(6)?,
                    unit: r.get(7)?,
                    category_name: r.get(8)?,
                    stock_qty: r.get(9)?,
                    min_stock: r.get(10)?,
                    sync_state: r.get(11)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Local warehouse row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalWarehouse {
    /// Warehouse ID.
    pub id: String,
    /// Code.
    pub code: String,
    /// Display name.
    pub name: String,
}

/// Local warehouse movement document row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalWarehouseDoc {
    /// Document ID.
    pub id: String,
    /// Provisional code.
    pub provisional_code: Option<String>,
    /// Type (`receipt`, `issue`, `transfer`, `adjustment`).
    pub doc_type: String,
    /// Date (ISO YYYY-MM-DD).
    pub document_date: String,
    /// Jalali date label.
    pub jalali_date: String,
    /// Product ID.
    pub product_id: String,
    /// Product name.
    pub product_name: String,
    /// Quantity string.
    pub quantity: String,
    /// Unit cost string.
    pub unit_cost: String,
    /// Notes.
    pub notes: Option<String>,
}

/// Creates a warehouse locally.
pub fn create_warehouse_local(vault: &LocalVault, name: &str) -> Result<String, LocalDbError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(LocalDbError::NotFound(
            "warehouse name is required".to_owned(),
        ));
    }
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let code = next_code_in_tx(&tx, "warehouse_code", "WH")?;
        tx.execute(
            "INSERT INTO warehouses (id, code, name, is_active, server_version, sync_state, updated_at)
             VALUES (?1, ?2, ?3, 1, 0, 'pending_sync', ?4)",
            params![id, code, trimmed, now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "warehouse",
            &id,
            "create",
            "master_merge",
            None,
            &json!({ "id": id, "code": code, "name": trimmed }),
        )?;
        tx.commit()?;
        Ok(id)
    })
}

/// Lists warehouses.
pub fn list_warehouses_local(vault: &LocalVault) -> Result<Vec<LocalWarehouse>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name FROM warehouses WHERE is_active = 1 ORDER BY code ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LocalWarehouse {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    name: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Records an offline warehouse stock document and updates `product_meta.stock_qty` atomically.
pub fn create_warehouse_doc_local(
    vault: &LocalVault,
    doc_type: &str,
    product_id: &str,
    quantity_text: &str,
    unit_cost_text: &str,
    date_iso: Option<&str>,
    notes: Option<&str>,
) -> Result<String, LocalDbError> {
    let qty = parse_decimal_strict(quantity_text)?;
    if qty <= Decimal::ZERO {
        return Err(LocalDbError::NotFound(
            "quantity must be positive".to_owned(),
        ));
    }
    let cost = parse_decimal_strict(unit_cost_text)?;
    let doc_date = date_iso
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(today_iso);
    let dtype = match doc_type {
        "receipt" | "issue" | "transfer" | "adjustment" => doc_type,
        _ => "receipt",
    };
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let prod_name: String = tx
            .query_row(
                "SELECT name FROM products WHERE id = ?1",
                params![product_id],
                |r| r.get(0),
            )
            .map_err(|_| LocalDbError::NotFound("product not found".to_owned()))?;
        let prov = next_prov_in_tx(&tx, "warehouse_doc")?;
        let cur_stock: Decimal = tx
            .query_row(
                "SELECT stock_qty FROM product_meta WHERE product_id = ?1",
                params![product_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|s| parse_decimal_lossy_zero(&s))
            .unwrap_or(Decimal::ZERO);
        let new_stock = match dtype {
            "receipt" => cur_stock + qty,
            "issue" => cur_stock - qty,
            "adjustment" => qty,
            _ => cur_stock,
        };
        tx.execute(
            "INSERT INTO product_meta (product_id, stock_qty, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(product_id) DO UPDATE SET stock_qty = excluded.stock_qty, updated_at = excluded.updated_at",
            params![product_id, fmt_dec(new_stock), now],
        )?;
        tx.execute(
            "INSERT INTO warehouse_documents (id, provisional_code, doc_type, document_date, product_id, product_name, quantity, unit_cost, notes, sync_state, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'pending_sync',?10)",
            params![id, prov, dtype, doc_date, product_id, prod_name, fmt_dec(qty), fmt_dec(cost), notes, now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "warehouse_document",
            &id,
            "post",
            "append_only_financial",
            Some(&prov),
            &json!({
                "id": id,
                "doc_type": dtype,
                "product_id": product_id,
                "quantity": fmt_dec(qty),
                "unit_cost": fmt_dec(cost),
                "document_date": doc_date,
                "notes": notes,
            }),
        )?;
        tx.commit()?;
        Ok(prov)
    })
}

/// Lists recent warehouse stock documents.
pub fn list_warehouse_docs_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<LocalWarehouseDoc>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, provisional_code, doc_type, document_date, product_id, product_name, quantity, unit_cost, notes
             FROM warehouse_documents ORDER BY document_date DESC, created_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200)], |r| {
                let d: String = r.get(3)?;
                Ok(LocalWarehouseDoc {
                    id: r.get(0)?,
                    provisional_code: r.get(1)?,
                    doc_type: r.get(2)?,
                    jalali_date: iso_to_jalali_str(&d),
                    document_date: d,
                    product_id: r.get(4)?,
                    product_name: r.get(5)?,
                    quantity: r.get(6)?,
                    unit_cost: r.get(7)?,
                    notes: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Local bank account row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalBankAccount {
    /// ID.
    pub id: String,
    /// Code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Bank name.
    pub bank_name: Option<String>,
    /// Card number.
    pub card_number: Option<String>,
    /// Sheba IBAN (`IR...`).
    pub sheba_number: Option<String>,
    /// Live exact balance.
    pub balance: String,
}

/// Local cash register or petty cash row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalCashVault {
    /// ID.
    pub id: String,
    /// Code.
    pub code: String,
    /// Name.
    pub name: String,
    /// Holder name (for petty cash).
    pub holder_name: Option<String>,
    /// Live exact balance.
    pub balance: String,
}

/// Creates a bank account locally.
pub fn create_bank_account_local(
    vault: &LocalVault,
    name: &str,
    bank_name: Option<&str>,
    card_number: Option<&str>,
    sheba_number: Option<&str>,
    opening_balance: &str,
) -> Result<String, LocalDbError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(LocalDbError::NotFound(
            "bank account name is required".to_owned(),
        ));
    }
    let bal = parse_decimal_strict(opening_balance)?;
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let code = next_code_in_tx(&tx, "bank_code", "BNK")?;
        tx.execute(
            "INSERT INTO bank_accounts (id, code, name, bank_name, card_number, sheba_number, balance, is_active, sync_state, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,1,'pending_sync',?8,?8)",
            params![id, code, trimmed, bank_name, card_number, sheba_number, fmt_dec(bal), now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "bank_account",
            &id,
            "create",
            "master_merge",
            None,
            &json!({ "id": id, "code": code, "name": trimmed, "bank_name": bank_name, "sheba_number": sheba_number, "balance": fmt_dec(bal) }),
        )?;
        tx.commit()?;
        Ok(id)
    })
}

/// Lists active bank accounts.
pub fn list_bank_accounts_local(vault: &LocalVault) -> Result<Vec<LocalBankAccount>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, bank_name, card_number, sheba_number, balance FROM bank_accounts WHERE is_active = 1 ORDER BY code ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LocalBankAccount {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    name: r.get(2)?,
                    bank_name: r.get(3)?,
                    card_number: r.get(4)?,
                    sheba_number: r.get(5)?,
                    balance: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a cash register locally.
pub fn create_cash_register_local(
    vault: &LocalVault,
    name: &str,
    opening_balance: &str,
) -> Result<String, LocalDbError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(LocalDbError::NotFound(
            "cash register name is required".to_owned(),
        ));
    }
    let bal = parse_decimal_strict(opening_balance)?;
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let code = next_code_in_tx(&tx, "cash_code", "CSH")?;
        tx.execute(
            "INSERT INTO cash_registers (id, code, name, balance, is_active, sync_state, created_at, updated_at)
             VALUES (?1,?2,?3,?4,1,'pending_sync',?5,?5)",
            params![id, code, trimmed, fmt_dec(bal), now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "cash_register",
            &id,
            "create",
            "master_merge",
            None,
            &json!({ "id": id, "code": code, "name": trimmed, "balance": fmt_dec(bal) }),
        )?;
        tx.commit()?;
        Ok(id)
    })
}

/// Lists active cash registers.
pub fn list_cash_registers_local(vault: &LocalVault) -> Result<Vec<LocalCashVault>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, balance FROM cash_registers WHERE is_active = 1 ORDER BY code ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LocalCashVault {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    name: r.get(2)?,
                    holder_name: None,
                    balance: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a petty cash fund locally.
pub fn create_petty_cash_local(
    vault: &LocalVault,
    name: &str,
    holder_name: Option<&str>,
    opening_balance: &str,
) -> Result<String, LocalDbError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(LocalDbError::NotFound(
            "petty cash name is required".to_owned(),
        ));
    }
    let bal = parse_decimal_strict(opening_balance)?;
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let code = next_code_in_tx(&tx, "petty_code", "PTY")?;
        tx.execute(
            "INSERT INTO petty_cash (id, code, name, holder_name, balance, is_active, sync_state, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,1,'pending_sync',?6,?6)",
            params![id, code, trimmed, holder_name, fmt_dec(bal), now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "petty_cash",
            &id,
            "create",
            "master_merge",
            None,
            &json!({ "id": id, "code": code, "name": trimmed, "holder_name": holder_name, "balance": fmt_dec(bal) }),
        )?;
        tx.commit()?;
        Ok(id)
    })
}

/// Lists active petty cash funds.
pub fn list_petty_cash_local(vault: &LocalVault) -> Result<Vec<LocalCashVault>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, holder_name, balance FROM petty_cash WHERE is_active = 1 ORDER BY code ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LocalCashVault {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    name: r.get(2)?,
                    holder_name: r.get(3)?,
                    balance: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

fn adjust_vault_balance_in_tx(
    conn: &rusqlite::Connection,
    kind: &str,
    id: &str,
    delta: Decimal,
) -> Result<String, LocalDbError> {
    let table = match kind {
        "bank" => "bank_accounts",
        "petty" => "petty_cash",
        _ => "cash_registers",
    };
    let select_sql = format!("SELECT name, balance FROM {table} WHERE id = ?1");
    let (name, bal_s): (String, String) = conn
        .query_row(&select_sql, params![id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|_| LocalDbError::NotFound(format!("{kind} vault not found")))?;
    let next = parse_decimal_lossy_zero(&bal_s) + delta;
    let update_sql = format!("UPDATE {table} SET balance = ?2, updated_at = ?3 WHERE id = ?1");
    conn.execute(
        &update_sql,
        params![id, fmt_dec(next), Utc::now().to_rfc3339()],
    )?;
    Ok(name)
}

fn adjust_person_balance_in_tx(
    conn: &rusqlite::Connection,
    person_id: &str,
    delta: Decimal,
) -> Result<String, LocalDbError> {
    let name: String = conn
        .query_row(
            "SELECT alias_name FROM persons WHERE id = ?1",
            params![person_id],
            |r| r.get(0),
        )
        .map_err(|_| LocalDbError::NotFound("person not found".to_owned()))?;
    let cur: Decimal = conn
        .query_row(
            "SELECT balance FROM person_meta WHERE person_id = ?1",
            params![person_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(|s| parse_decimal_lossy_zero(&s))
        .unwrap_or(Decimal::ZERO);
    let next = cur + delta;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO person_meta (person_id, balance, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(person_id) DO UPDATE SET balance = excluded.balance, updated_at = excluded.updated_at",
        params![person_id, fmt_dec(next), now],
    )?;
    Ok(name)
}

/// Treasury entry row (`receipt`, `payment`, `expense`, `income`, `transfer`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalTreasuryEntry {
    /// Entry ID.
    pub id: String,
    /// Provisional code (`OFF-...`).
    pub provisional_code: Option<String>,
    /// Kind (`receipt`, `payment`, `expense`, `income`, `transfer`).
    pub entry_kind: String,
    /// ISO date.
    pub entry_date: String,
    /// Jalali date label.
    pub jalali_date: String,
    /// Amount.
    pub amount: String,
    /// Person name.
    pub person_name: Option<String>,
    /// Source vault label.
    pub source_name: Option<String>,
    /// Target vault label.
    pub target_name: Option<String>,
    /// Category.
    pub category: Option<String>,
    /// Description.
    pub description: Option<String>,
}

/// Input parameters for posting a treasury entry offline.
#[derive(Debug, Clone, Deserialize)]
pub struct NewTreasuryEntry {
    /// Kind (`receipt`, `payment`, `expense`, `income`, `transfer`).
    pub entry_kind: String,
    /// Amount (localized decimal string, must be positive).
    pub amount: String,
    /// Optional ISO date (`YYYY-MM-DD`).
    pub entry_date: Option<String>,
    /// Optional person ID.
    pub person_id: Option<String>,
    /// Source vault kind (`bank`, `cash`, `petty`).
    pub source_kind: Option<String>,
    /// Source vault ID.
    pub source_id: Option<String>,
    /// Target vault kind (`bank`, `cash`, `petty`).
    pub target_kind: Option<String>,
    /// Target vault ID.
    pub target_id: Option<String>,
    /// Category tag (e.g. `اجاره`, `حقوق`, `حمل‌ونقل`).
    pub category: Option<String>,
    /// Bank reference/tracking number.
    pub reference_no: Option<String>,
    /// Description.
    pub description: Option<String>,
}

/// Atomically posts a treasury entry, updates vault & person balances, writes double-entry
/// journal lines, and enqueues an outbox operation.
pub fn create_treasury_entry_local(
    vault: &LocalVault,
    input: &NewTreasuryEntry,
) -> Result<String, LocalDbError> {
    let amount = parse_decimal_strict(&input.amount)?;
    if amount <= Decimal::ZERO {
        return Err(LocalDbError::NotFound(
            "amount must be greater than zero".to_owned(),
        ));
    }
    let kind = match input.entry_kind.as_str() {
        "receipt" | "payment" | "expense" | "income" | "transfer" => input.entry_kind.as_str(),
        _ => "receipt",
    };
    let entry_date = input
        .entry_date
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(today_iso);
    let entry_id = Uuid::now_v7().to_string();
    let doc_id = DocumentId::new_v7().to_string();
    let now = Utc::now().to_rfc3339();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let prov = next_prov_in_tx(&tx, kind)?;
        let mut person_name: Option<String> = None;
        let mut source_name: Option<String> = None;
        let mut target_name: Option<String> = None;

        let person_id = input.person_id.as_deref().filter(|s| !s.trim().is_empty());
        let src_kind = input.source_kind.as_deref().unwrap_or("cash");
        let src_id = input.source_id.as_deref().filter(|s| !s.trim().is_empty());
        let tgt_kind = input.target_kind.as_deref().unwrap_or("cash");
        let tgt_id = input.target_id.as_deref().filter(|s| !s.trim().is_empty());

        match kind {
            "receipt" => {
                if let Some(pid) = person_id {
                    person_name = Some(adjust_person_balance_in_tx(&tx, pid, -amount)?);
                }
                if let Some(tid) = tgt_id.or(src_id) {
                    let tk = if tgt_id.is_some() { tgt_kind } else { src_kind };
                    target_name = Some(adjust_vault_balance_in_tx(&tx, tk, tid, amount)?);
                }
                insert_journal_line_in_tx(&tx, &doc_id, "10101", "صندوق/بانک", "asset", None, amount, Decimal::ZERO, input.description.as_deref())?;
                insert_journal_line_in_tx(&tx, &doc_id, "10401", "حساب‌های دریافتنی تجاری", "asset", person_id, Decimal::ZERO, amount, input.description.as_deref())?;
            }
            "payment" => {
                if let Some(pid) = person_id {
                    person_name = Some(adjust_person_balance_in_tx(&tx, pid, amount)?);
                }
                if let Some(sid) = src_id.or(tgt_id) {
                    let sk = if src_id.is_some() { src_kind } else { tgt_kind };
                    source_name = Some(adjust_vault_balance_in_tx(&tx, sk, sid, -amount)?);
                }
                insert_journal_line_in_tx(&tx, &doc_id, "20101", "حساب‌های پرداختنی تجاری", "liability", person_id, amount, Decimal::ZERO, input.description.as_deref())?;
                insert_journal_line_in_tx(&tx, &doc_id, "10101", "صندوق/بانک", "asset", None, Decimal::ZERO, amount, input.description.as_deref())?;
            }
            "expense" => {
                if let Some(sid) = src_id.or(tgt_id) {
                    let sk = if src_id.is_some() { src_kind } else { tgt_kind };
                    source_name = Some(adjust_vault_balance_in_tx(&tx, sk, sid, -amount)?);
                }
                insert_journal_line_in_tx(&tx, &doc_id, "60101", "هزینه‌های عمومی و اداری", "expense", person_id, amount, Decimal::ZERO, input.description.as_deref())?;
                insert_journal_line_in_tx(&tx, &doc_id, "10101", "صندوق/بانک", "asset", None, Decimal::ZERO, amount, input.description.as_deref())?;
            }
            "income" => {
                if let Some(tid) = tgt_id.or(src_id) {
                    let tk = if tgt_id.is_some() { tgt_kind } else { src_kind };
                    target_name = Some(adjust_vault_balance_in_tx(&tx, tk, tid, amount)?);
                }
                insert_journal_line_in_tx(&tx, &doc_id, "10101", "صندوق/بانک", "asset", None, amount, Decimal::ZERO, input.description.as_deref())?;
                insert_journal_line_in_tx(&tx, &doc_id, "40201", "سایر درآمدها", "revenue", person_id, Decimal::ZERO, amount, input.description.as_deref())?;
            }
            "transfer" => {
                if let Some(sid) = src_id {
                    source_name = Some(adjust_vault_balance_in_tx(&tx, src_kind, sid, -amount)?);
                }
                if let Some(tid) = tgt_id {
                    target_name = Some(adjust_vault_balance_in_tx(&tx, tgt_kind, tid, amount)?);
                }
                insert_journal_line_in_tx(&tx, &doc_id, "10201", "بانک‌ها/صندوق مقصد", "asset", None, amount, Decimal::ZERO, input.description.as_deref())?;
                insert_journal_line_in_tx(&tx, &doc_id, "10101", "صندوق/بانک مبدا", "asset", None, Decimal::ZERO, amount, input.description.as_deref())?;
            }
            _ => {}
        }

        let payload = json!({
            "entry_id": entry_id,
            "entry_kind": kind,
            "entry_date": entry_date,
            "total": fmt_dec(amount),
            "person_id": person_id,
            "category": input.category,
            "reference_no": input.reference_no,
            "description": input.description,
        });
        tx.execute(
            "INSERT INTO documents (id, fiscal_year_id, currency_id, code, provisional_code, document_date, document_type, status, description, payload_json, server_version, sync_state, created_at, updated_at)
             VALUES (?1,'fy-local','irr',NULL,?2,?3,?4,'posted',?5,?6,0,'pending_sync',?7,?7)",
            params![doc_id, prov, entry_date, kind, input.description, serde_json::to_string(&payload)?, now],
        )?;
        tx.execute(
            "INSERT INTO treasury_entries (id, document_id, provisional_code, entry_kind, entry_date, amount, person_id, person_name, source_kind, source_id, source_name, target_kind, target_id, target_name, category, reference_no, description, sync_state, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,'pending_sync',?18)",
            params![
                entry_id,
                doc_id,
                prov,
                kind,
                entry_date,
                fmt_dec(amount),
                person_id,
                person_name,
                src_kind,
                src_id,
                source_name,
                tgt_kind,
                tgt_id,
                target_name,
                input.category,
                input.reference_no,
                input.description,
                now
            ],
        )?;
        let _ = enqueue_outbox_in_tx(&tx, "document", &doc_id, "post", "append_only_financial", Some(&prov), &payload)?;
        tx.commit()?;
        Ok(prov)
    })
}

/// Lists recent treasury entries.
pub fn list_treasury_entries_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<LocalTreasuryEntry>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, provisional_code, entry_kind, entry_date, amount, person_name, source_name, target_name, category, description
             FROM treasury_entries ORDER BY entry_date DESC, created_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200)], |r| {
                let d: String = r.get(3)?;
                Ok(LocalTreasuryEntry {
                    id: r.get(0)?,
                    provisional_code: r.get(1)?,
                    entry_kind: r.get(2)?,
                    jalali_date: iso_to_jalali_str(&d),
                    entry_date: d,
                    amount: r.get(4)?,
                    person_name: r.get(5)?,
                    source_name: r.get(6)?,
                    target_name: r.get(7)?,
                    category: r.get(8)?,
                    description: r.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Sayad check record with due-day calculation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalCheck {
    /// Check ID.
    pub id: String,
    /// `receivable` or `payable`.
    pub direction: String,
    /// Check number.
    pub check_number: String,
    /// Optional 16-digit Sayad ID.
    pub sayad_code: Option<String>,
    /// Bank name.
    pub bank_name: Option<String>,
    /// Counterparty person name.
    pub person_name: Option<String>,
    /// Bank account ID.
    pub bank_account_id: Option<String>,
    /// Bank account name.
    pub bank_account_name: Option<String>,
    /// Issue date ISO.
    pub issue_date: String,
    /// Due date ISO.
    pub due_date: String,
    /// Due date formatted as Jalali.
    pub jalali_due_date: String,
    /// Days until due (`< 0` overdue).
    pub days_until_due: i64,
    /// Amount exact decimal string.
    pub amount: String,
    /// Status (`in_hand`, `deposited`, `cleared`, `bounced`, `endorsed`, `cancelled`).
    pub status: String,
    /// Optional notes.
    pub notes: Option<String>,
}

/// Input parameters for registering a Sayad check offline.
#[derive(Debug, Clone, Deserialize)]
pub struct NewCheckInput {
    /// `receivable` or `payable`.
    pub direction: String,
    /// Check number.
    pub check_number: String,
    /// Optional 16-digit Sayad code.
    pub sayad_code: Option<String>,
    /// Issuing bank name.
    pub bank_name: Option<String>,
    /// Optional person ID.
    pub person_id: Option<String>,
    /// Optional deposit bank account ID.
    pub bank_account_id: Option<String>,
    /// Optional issue date ISO.
    pub issue_date: Option<String>,
    /// Due date ISO (`YYYY-MM-DD`).
    pub due_date: String,
    /// Amount (localized decimal string).
    pub amount: String,
    /// Notes.
    pub notes: Option<String>,
}

/// Registers a Sayad check offline.
pub fn create_check_local(
    vault: &LocalVault,
    input: &NewCheckInput,
) -> Result<String, LocalDbError> {
    let amount = parse_decimal_strict(&input.amount)?;
    if amount <= Decimal::ZERO {
        return Err(LocalDbError::NotFound(
            "check amount must be positive".to_owned(),
        ));
    }
    let direction = if input.direction == "payable" {
        "payable"
    } else {
        "receivable"
    };
    let issue_date = input
        .issue_date
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(today_iso);
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let person_name: Option<String> = match input.person_id.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(pid) => tx.query_row("SELECT alias_name FROM persons WHERE id = ?1", params![pid], |r| r.get(0)).optional()?,
            None => None,
        };
        let bank_acct_name: Option<String> = match input.bank_account_id.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(bid) => tx.query_row("SELECT name FROM bank_accounts WHERE id = ?1", params![bid], |r| r.get(0)).optional()?,
            None => None,
        };
        let sayad = input.sayad_code.as_deref().map(normalize_digits).filter(|s| !s.trim().is_empty());
        tx.execute(
            "INSERT INTO checks (id, direction, check_number, sayad_code, bank_name, person_id, person_name, bank_account_id, bank_account_name, issue_date, due_date, amount, status, notes, sync_state, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'in_hand',?13,'pending_sync',?14,?14)",
            params![
                id,
                direction,
                input.check_number.trim(),
                sayad,
                input.bank_name,
                input.person_id.as_deref().filter(|s| !s.trim().is_empty()),
                person_name,
                input.bank_account_id.as_deref().filter(|s| !s.trim().is_empty()),
                bank_acct_name,
                issue_date,
                input.due_date.trim(),
                fmt_dec(amount),
                input.notes,
                now
            ],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "check",
            &id,
            "create",
            "append_only_financial",
            None,
            &json!({
                "id": id,
                "direction": direction,
                "check_number": input.check_number.trim(),
                "sayad_code": sayad,
                "due_date": input.due_date.trim(),
                "amount": fmt_dec(amount),
                "status": "in_hand"
            }),
        )?;
        tx.commit()?;
        Ok(id)
    })
}

/// Updates a check status; clearing posts the corresponding bank & person balance movement once.
pub fn update_check_status_local(
    vault: &LocalVault,
    check_id: &str,
    new_status: &str,
    bank_account_id: Option<&str>,
) -> Result<(), LocalDbError> {
    let valid_status = match new_status {
        "in_hand" | "deposited" | "cleared" | "bounced" | "endorsed" | "cancelled" => new_status,
        _ => return Err(LocalDbError::NotFound("invalid check status".to_owned())),
    };
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let row: (String, String, String, Option<String>, Option<String>) = tx
            .query_row(
                "SELECT direction, amount, status, person_id, bank_account_id FROM checks WHERE id = ?1",
                params![check_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(|_| LocalDbError::NotFound("check not found".to_owned()))?;
        let (direction, amt_s, old_status, person_id, existing_bank_id) = row;
        let amount = parse_decimal_lossy_zero(&amt_s);
        let chosen_bank = bank_account_id
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .or(existing_bank_id);

        if valid_status == "cleared" && old_status != "cleared" {
            let signed_bank = if direction == "receivable" { amount } else { -amount };
            if let Some(bid) = chosen_bank.as_deref() {
                let _ = adjust_vault_balance_in_tx(&tx, "bank", bid, signed_bank)?;
            }
            if let Some(pid) = person_id.as_deref() {
                let signed_person = if direction == "receivable" { -amount } else { amount };
                let _ = adjust_person_balance_in_tx(&tx, pid, signed_person)?;
            }
        }
        tx.execute(
            "UPDATE checks SET status = ?2, bank_account_id = COALESCE(?3, bank_account_id), updated_at = ?4, sync_state = 'pending_sync' WHERE id = ?1",
            params![check_id, valid_status, chosen_bank, now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "check",
            check_id,
            "update",
            "append_only_financial",
            None,
            &json!({ "id": check_id, "status": valid_status }),
        )?;
        tx.commit()?;
        Ok(())
    })
}

/// Lists Sayad checks sorted by nearest due date.
pub fn list_checks_local(vault: &LocalVault) -> Result<Vec<LocalCheck>, LocalDbError> {
    let today = Utc::now().date_naive();
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, direction, check_number, sayad_code, bank_name, person_name, bank_account_id, bank_account_name,
                    issue_date, due_date, amount, status, notes
             FROM checks
             ORDER BY CASE status WHEN 'cleared' THEN 1 WHEN 'cancelled' THEN 2 ELSE 0 END ASC, due_date ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let due_s: String = r.get(9)?;
                let days = NaiveDate::parse_from_str(due_s.trim(), "%Y-%m-%d")
                    .map(|d| (d - today).num_days())
                    .unwrap_or(0);
                Ok(LocalCheck {
                    id: r.get(0)?,
                    direction: r.get(1)?,
                    check_number: r.get(2)?,
                    sayad_code: r.get(3)?,
                    bank_name: r.get(4)?,
                    person_name: r.get(5)?,
                    bank_account_id: r.get(6)?,
                    bank_account_name: r.get(7)?,
                    issue_date: r.get(8)?,
                    jalali_due_date: iso_to_jalali_str(&due_s),
                    due_date: due_s,
                    days_until_due: days,
                    amount: r.get(10)?,
                    status: r.get(11)?,
                    notes: r.get(12)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Cart line item for multi-line offline invoices & POS.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InvoiceLineInputLocal {
    /// Optional linked product UUIDv7.
    pub product_id: Option<String>,
    /// Line item label.
    pub product_name: String,
    /// Quantity (`> 0`).
    pub quantity: String,
    /// Unit price (localized decimal string).
    pub unit_price: String,
    /// Line discount amount.
    pub discount: Option<String>,
}

/// Input parameters for posting a full 7-kind multi-line invoice offline.
#[derive(Debug, Clone, Deserialize)]
pub struct NewInvoiceFull {
    /// One of `invoice_sales`, `invoice_purchase`, `invoice_sales_return`,
    /// `invoice_purchase_return`, `invoice_proforma`, `invoice_wastage`, `invoice_transfer`.
    pub kind: String,
    /// Optional counterparty person ID.
    pub person_id: Option<String>,
    /// Optional ISO date (`YYYY-MM-DD`).
    pub document_date: Option<String>,
    /// Line items (if empty, `fallback_amount` is used).
    pub lines: Vec<InvoiceLineInputLocal>,
    /// Optional invoice-level discount.
    pub invoice_discount: Option<String>,
    /// VAT percentage (e.g. `10` for 10%).
    pub tax_percent: Option<String>,
    /// Settlement method (`cash`, `card`, `bank`, `credit`).
    pub payment_method: Option<String>,
    /// Vault kind (`bank`, `cash`, `petty`) when settled immediately.
    pub vault_kind: Option<String>,
    /// Vault ID when settled immediately.
    pub vault_id: Option<String>,
    /// Optional header description.
    pub description: Option<String>,
    /// Persian locale flag for receipt formatting.
    pub fa_locale: Option<bool>,
}

/// Response returned after posting a full multi-line offline invoice.
#[derive(Debug, Clone, Serialize)]
pub struct InvoiceCreatedFull {
    /// Document UUIDv7.
    pub id: String,
    /// Immutable offline provisional code (`OFF-...`).
    pub provisional_code: String,
    /// Subtotal before discount and tax.
    pub subtotal: String,
    /// Total discount.
    pub discount_total: String,
    /// Total VAT tax.
    pub tax_total: String,
    /// Grand total exact decimal string.
    pub total_display: String,
    /// Shareable bilingual receipt text.
    pub receipt: String,
}

/// Posts a multi-line 7-kind invoice offline, adjusting stock & balances atomically.
pub fn create_invoice_full_local(
    vault: &LocalVault,
    input: &NewInvoiceFull,
) -> Result<InvoiceCreatedFull, LocalDbError> {
    if input.lines.is_empty() {
        return Err(LocalDbError::NotFound(
            "invoice must contain at least one line item".to_owned(),
        ));
    }
    let kind = match input.kind.as_str() {
        "invoice_sales"
        | "invoice_purchase"
        | "invoice_sales_return"
        | "invoice_purchase_return"
        | "invoice_proforma"
        | "invoice_wastage"
        | "invoice_transfer" => input.kind.as_str(),
        _ => "invoice_sales",
    };
    let doc_date = input
        .document_date
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(today_iso);

    let mut subtotal = Decimal::ZERO;
    let mut line_discounts = Decimal::ZERO;
    let mut normalized_lines: Vec<Value> = Vec::with_capacity(input.lines.len());
    for l in &input.lines {
        let qty = parse_decimal_strict(&l.quantity)?;
        let price = parse_decimal_strict(&l.unit_price)?;
        let disc = parse_decimal_strict(l.discount.as_deref().unwrap_or("0"))?;
        if qty <= Decimal::ZERO {
            return Err(LocalDbError::NotFound(
                "line quantity must be positive".to_owned(),
            ));
        }
        let line_gross = qty * price;
        subtotal += line_gross;
        line_discounts += disc;
        normalized_lines.push(json!({
            "product_id": l.product_id,
            "product_name": l.product_name.trim(),
            "quantity": fmt_dec(qty),
            "unit_price": fmt_dec(price),
            "discount": fmt_dec(disc),
            "line_total": fmt_dec((line_gross - disc).max(Decimal::ZERO)),
        }));
    }
    let header_disc = parse_decimal_strict(input.invoice_discount.as_deref().unwrap_or("0"))?;
    let discount_total = line_discounts + header_disc;
    let taxable = (subtotal - discount_total).max(Decimal::ZERO);
    let tax_pct = parse_decimal_strict(input.tax_percent.as_deref().unwrap_or("0"))?;
    let tax_total = (taxable * tax_pct / Decimal::from(100)).round_dp(0);
    let grand_total = taxable + tax_total;

    let doc_id = DocumentId::new_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let is_proforma = kind == "invoice_proforma";
    let payment_method = input.payment_method.as_deref().unwrap_or("credit");
    let fa = input.fa_locale.unwrap_or(true);

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let prov = next_prov_in_tx(&tx, kind)?;
        let mut person_name: Option<String> = None;

        if !is_proforma {
            // 1. Atomic stock adjustment for linked products.
            let stock_sign = match kind {
                "invoice_sales" | "invoice_purchase_return" | "invoice_wastage" => -Decimal::ONE,
                "invoice_purchase" | "invoice_sales_return" => Decimal::ONE,
                _ => Decimal::ZERO,
            };
            if stock_sign != Decimal::ZERO {
                for l in &input.lines {
                    if let Some(pid) = l.product_id.as_deref().filter(|s| !s.trim().is_empty()) {
                        let qty = parse_decimal_lossy_zero(&l.quantity);
                        let cur: Decimal = tx
                            .query_row(
                                "SELECT stock_qty FROM product_meta WHERE product_id = ?1",
                                params![pid],
                                |r| r.get::<_, String>(0),
                            )
                            .optional()?
                            .map(|s| parse_decimal_lossy_zero(&s))
                            .unwrap_or(Decimal::ZERO);
                        let next = cur + (qty * stock_sign);
                        tx.execute(
                            "INSERT INTO product_meta (product_id, stock_qty, updated_at) VALUES (?1, ?2, ?3)
                             ON CONFLICT(product_id) DO UPDATE SET stock_qty = excluded.stock_qty, updated_at = excluded.updated_at",
                            params![pid, fmt_dec(next), now],
                        )?;
                    }
                }
            }

            // 2. Balance settlement (credit -> person AR/AP; paid -> cash/bank/petty).
            let person_id = input.person_id.as_deref().filter(|s| !s.trim().is_empty());
            if payment_method == "credit" {
                if let Some(pid) = person_id {
                    let delta = match kind {
                        "invoice_sales" | "invoice_purchase_return" => grand_total,
                        "invoice_purchase" | "invoice_sales_return" => -grand_total,
                        _ => Decimal::ZERO,
                    };
                    if delta != Decimal::ZERO {
                        person_name = Some(adjust_person_balance_in_tx(&tx, pid, delta)?);
                    }
                }
            } else {
                if let Some(pid) = person_id {
                    person_name = tx
                        .query_row("SELECT alias_name FROM persons WHERE id = ?1", params![pid], |r| r.get(0))
                        .optional()?;
                }
                if let Some(vid) = input.vault_id.as_deref().filter(|s| !s.trim().is_empty()) {
                    let vk = input.vault_kind.as_deref().unwrap_or("cash");
                    let delta = match kind {
                        "invoice_sales" | "invoice_purchase_return" => grand_total,
                        "invoice_purchase" | "invoice_sales_return" => -grand_total,
                        _ => Decimal::ZERO,
                    };
                    if delta != Decimal::ZERO {
                        let _ = adjust_vault_balance_in_tx(&tx, vk, vid, delta)?;
                    }
                }
            }

            // 3. Double-entry journal lines.
            match kind {
                "invoice_sales" => {
                    let dr_acct = if payment_method == "credit" { "10401" } else { "10101" };
                    let dr_name = if payment_method == "credit" { "حساب‌های دریافتنی تجاری" } else { "صندوق/بانک" };
                    insert_journal_line_in_tx(&tx, &doc_id, dr_acct, dr_name, "asset", person_id, grand_total, Decimal::ZERO, input.description.as_deref())?;
                    insert_journal_line_in_tx(&tx, &doc_id, "40101", "فروش کالا و خدمات", "revenue", person_id, Decimal::ZERO, taxable, input.description.as_deref())?;
                    if tax_total > Decimal::ZERO {
                        insert_journal_line_in_tx(&tx, &doc_id, "20301", "مالیات بر ارزش افزوده پرداختنی", "liability", None, Decimal::ZERO, tax_total, None)?;
                    }
                }
                "invoice_purchase" => {
                    let cr_acct = if payment_method == "credit" { "20101" } else { "10101" };
                    let cr_name = if payment_method == "credit" { "حساب‌های پرداختنی تجاری" } else { "صندوق/بانک" };
                    let cr_type = if payment_method == "credit" { "liability" } else { "asset" };
                    insert_journal_line_in_tx(&tx, &doc_id, "50101", "بهای تمام‌شده کالای فروش‌رفته", "expense", person_id, grand_total, Decimal::ZERO, input.description.as_deref())?;
                    insert_journal_line_in_tx(&tx, &doc_id, cr_acct, cr_name, cr_type, person_id, Decimal::ZERO, grand_total, input.description.as_deref())?;
                }
                "invoice_sales_return" => {
                    insert_journal_line_in_tx(&tx, &doc_id, "40101", "برگشت از فروش", "revenue", person_id, grand_total, Decimal::ZERO, input.description.as_deref())?;
                    insert_journal_line_in_tx(&tx, &doc_id, "10401", "حساب‌های دریافتنی تجاری", "asset", person_id, Decimal::ZERO, grand_total, input.description.as_deref())?;
                }
                _ => {
                    insert_journal_line_in_tx(&tx, &doc_id, "60101", "سایر عملیات فاکتور", "expense", person_id, grand_total, Decimal::ZERO, input.description.as_deref())?;
                    insert_journal_line_in_tx(&tx, &doc_id, "10601", "موجودی کالا", "asset", person_id, Decimal::ZERO, grand_total, input.description.as_deref())?;
                }
            }
        }

        let payload = json!({
            "id": doc_id,
            "kind": kind,
            "provisional_code": prov,
            "person_id": input.person_id,
            "person_name": person_name,
            "document_date": doc_date,
            "lines": normalized_lines,
            "subtotal": fmt_dec(subtotal),
            "discount": fmt_dec(discount_total),
            "tax": fmt_dec(tax_total),
            "total": fmt_dec(grand_total),
            "payment_method": payment_method,
            "description": input.description,
        });
        let status = if is_proforma { "draft" } else { "posted" };
        let desc = input
            .description
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| person_name.clone().map(|p| format!("فاکتور {p}")));

        tx.execute(
            "INSERT INTO documents (id, fiscal_year_id, currency_id, code, provisional_code, document_date, document_type, status, description, payload_json, server_version, sync_state, created_at, updated_at)
             VALUES (?1,'fy-local','irr',NULL,?2,?3,?4,?5,?6,?7,0,'pending_sync',?8,?8)",
            params![doc_id, prov, doc_date, kind, status, desc, serde_json::to_string(&payload)?, now],
        )?;
        let _ = enqueue_outbox_in_tx(&tx, "invoice", &doc_id, "post", "append_only_financial", Some(&prov), &payload)?;
        tx.commit()?;

        let jalali = iso_to_jalali_str(&doc_date);
        let mut receipt = if fa {
            format!(
                "حسابیکس — رسید {}\nتاریخ: {jalali}\n",
                if is_proforma { "پیش‌فاکتور" } else { "آفلاین (موقت)" }
            )
        } else {
            format!("Hesabix — Offline Receipt\nDate: {doc_date}\nCode: {prov}\n")
        };
        if let Some(pn) = &person_name {
            receipt.push_str(&format!("{}: {pn}\n", if fa { "مشتری/طرف‌حساب" } else { "Party" }));
        }
        receipt.push_str(&format!("شماره موقت: {prov}\n----------------\n"));
        for l in &input.lines {
            receipt.push_str(&format!(
                "• {} × {} @ {}\n",
                l.product_name.trim(),
                l.quantity,
                l.unit_price
            ));
        }
        receipt.push_str(&format!(
            "----------------\n{}: {} IRR\n{}: {} IRR\n{}: {} IRR",
            if fa { "تخفیف" } else { "Discount" },
            fmt_dec(discount_total),
            if fa { "مالیات" } else { "Tax" },
            fmt_dec(tax_total),
            if fa { "جمع کل" } else { "Grand Total" },
            fmt_dec(grand_total)
        ));

        Ok(InvoiceCreatedFull {
            id: doc_id,
            provisional_code: prov,
            subtotal: fmt_dec(subtotal),
            discount_total: fmt_dec(discount_total),
            tax_total: fmt_dec(tax_total),
            total_display: fmt_dec(grand_total),
            receipt,
        })
    })
}

/// Multi-line journal voucher line input.
#[derive(Debug, Clone, Deserialize)]
pub struct JournalVoucherLineInput {
    /// Account code.
    pub account_code: String,
    /// Debit amount string.
    pub debit: String,
    /// Credit amount string.
    pub credit: String,
    /// Optional line description.
    pub description: Option<String>,
}

/// Posts a balanced multi-line double-entry journal voucher offline.
pub fn post_journal_voucher_local(
    vault: &LocalVault,
    date_iso: Option<&str>,
    description: &str,
    lines: &[JournalVoucherLineInput],
) -> Result<String, LocalDbError> {
    if lines.len() < 2 {
        return Err(LocalDbError::NotFound(
            "journal voucher requires at least 2 lines".to_owned(),
        ));
    }
    let mut sum_dr = Decimal::ZERO;
    let mut sum_cr = Decimal::ZERO;
    let mut parsed: Vec<(String, Decimal, Decimal, Option<String>)> =
        Vec::with_capacity(lines.len());
    for l in lines {
        let code = l.account_code.trim();
        if code.is_empty() {
            return Err(LocalDbError::NotFound(
                "account code is required".to_owned(),
            ));
        }
        let dr = parse_decimal_strict(&l.debit)?;
        let cr = parse_decimal_strict(&l.credit)?;
        if dr < Decimal::ZERO || cr < Decimal::ZERO || (dr > Decimal::ZERO && cr > Decimal::ZERO) {
            return Err(LocalDbError::NotFound(
                "each line must have either non-negative debit or credit".to_owned(),
            ));
        }
        sum_dr += dr;
        sum_cr += cr;
        parsed.push((code.to_owned(), dr, cr, l.description.clone()));
    }
    if sum_dr <= Decimal::ZERO || sum_dr != sum_cr {
        return Err(LocalDbError::NotFound(format!(
            "unbalanced journal voucher: debit={} credit={}",
            fmt_dec(sum_dr),
            fmt_dec(sum_cr)
        )));
    }
    let doc_date = date_iso
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(today_iso);
    let doc_id = DocumentId::new_v7().to_string();
    let now = Utc::now().to_rfc3339();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let prov = next_prov_in_tx(&tx, "journal_voucher")?;
        for (code, dr, cr, desc) in &parsed {
            let (name, atype): (String, String) = tx
                .query_row(
                    "SELECT name, account_type FROM accounts WHERE code = ?1",
                    params![code],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap_or_else(|_| (code.clone(), "expense".to_owned()));
            insert_journal_line_in_tx(
                &tx,
                &doc_id,
                code,
                &name,
                &atype,
                None,
                *dr,
                *cr,
                desc.as_deref(),
            )?;
        }
        let payload = json!({
            "id": doc_id,
            "provisional_code": prov,
            "document_date": doc_date,
            "document_type": "manual_journal",
            "description": description,
            "total": fmt_dec(sum_dr),
        });
        tx.execute(
            "INSERT INTO documents (id, fiscal_year_id, currency_id, code, provisional_code, document_date, document_type, status, description, payload_json, server_version, sync_state, created_at, updated_at)
             VALUES (?1,'fy-local','irr',NULL,?2,?3,'manual_journal','posted',?4,?5,0,'pending_sync',?6,?6)",
            params![doc_id, prov, doc_date, description, serde_json::to_string(&payload)?, now],
        )?;
        let _ = enqueue_outbox_in_tx(
            &tx,
            "document",
            &doc_id,
            "post",
            "append_only_financial",
            Some(&prov),
            &payload,
        )?;
        tx.commit()?;
        Ok(prov)
    })
}

/// Result of offline Iranian Bank SMS parsing (`parse_iranian_bank_sms`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedBankSms {
    /// Detected direction (`inflow` or `outflow`).
    pub direction: String,
    /// Suggested treasury entry kind (`receipt` or `expense`).
    pub suggested_kind: String,
    /// Exact Rial amount as decimal string.
    pub amount_rial: String,
    /// Detected Iranian bank name (if recognized).
    pub bank_name: Option<String>,
    /// Card or account trailing digits (if found).
    pub account_tail: Option<String>,
    /// Clean summary description.
    pub summary: String,
}

/// Parses an Iranian bank notification SMS completely offline using exact `Decimal` arithmetic.
#[must_use]
pub fn parse_iranian_bank_sms(sms: &str) -> ParsedBankSms {
    let norm = normalize_digits(sms);
    let lower = norm.to_lowercase();

    let is_inflow = ["واریز", "بستانکار", "افزایش", "دریافت", "deposit", "credit"]
        .iter()
        .any(|kw| lower.contains(kw));
    let is_outflow = [
        "برداشت",
        "بدهکار",
        "کسر",
        "خرید",
        "انتقال به",
        "withdraw",
        "debit",
    ]
    .iter()
    .any(|kw| lower.contains(kw));

    let direction = if is_inflow && !is_outflow {
        "inflow"
    } else if is_outflow {
        "outflow"
    } else {
        "inflow"
    };

    let banks: &[(&str, &str)] = &[
        ("ملت", "بانک ملت"),
        ("ملی", "بانک ملی"),
        ("صادرات", "بانک صادرات"),
        ("تجارت", "بانک تجارت"),
        ("سپه", "بانک سپه"),
        ("پاسارگاد", "بانک پاسارگاد"),
        ("سامان", "بانک سامان"),
        ("پارسیان", "بانک پارسیان"),
        ("کشاورزی", "بانک کشاورزی"),
        ("رفاه", "بانک رفاه"),
        ("بلو", "بلوبانک"),
        ("blu", "بلوبانک"),
        ("مهر ایران", "قرض‌الحسنه مهر ایران"),
        ("رسالت", "قرض‌الحسنه رسالت"),
        ("شهر", "بانک شهر"),
        ("آینده", "بانک آینده"),
        ("اقتصاد نوین", "بانک اقتصاد نوین"),
    ];
    let bank_name = banks
        .iter()
        .find(|(needle, _)| lower.contains(needle))
        .map(|(_, label)| (*label).to_owned());

    // Extract largest plausible monetary token (ignoring trailing 4-digit card tails / dates).
    let mut amount = Decimal::ZERO;
    for raw_line in norm.lines() {
        let has_hint = raw_line.contains("مبلغ")
            || raw_line.contains("واریز")
            || raw_line.contains("برداشت")
            || raw_line.contains("ریال")
            || raw_line.contains("تومان")
            || raw_line.contains('+')
            || raw_line.contains('-');
        if !has_hint {
            continue;
        }
        let mut cur = String::new();
        let mut candidates: Vec<Decimal> = Vec::new();
        for ch in raw_line.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_digit() || ch == ',' || ch == '\u{066C}' || ch == '.' {
                cur.push(ch);
            } else if !cur.is_empty() {
                let digits_only: String = cur.chars().filter(char::is_ascii_digit).collect();
                if digits_only.len() >= 4
                    && digits_only.len() <= 14
                    && let Ok(val) = Decimal::from_str(&digits_only)
                    && val >= Decimal::from(1000)
                {
                    candidates.push(val);
                }
                cur.clear();
            }
        }
        if let Some(best) = candidates.into_iter().next() {
            amount = best;
            break;
        }
    }

    if lower.contains("تومان") && amount > Decimal::ZERO {
        amount *= Decimal::from(10);
    }

    // Detect last 4 digits after * or ** (common Iranian bank card/account masking).
    let account_tail = norm
        .split('*')
        .skip(1)
        .filter_map(|seg| {
            let digits: String = seg.chars().take_while(char::is_ascii_digit).collect();
            if digits.len() >= 4 {
                Some(digits[digits.len() - 4..].to_owned())
            } else {
                None
            }
        })
        .next();

    let action_fa = if direction == "inflow" {
        "واریز بانکی"
    } else {
        "برداشت بانکی"
    };
    let summary = match (&bank_name, &account_tail) {
        (Some(b), Some(tail)) => format!("{action_fa} ({b} - *{tail})"),
        (Some(b), None) => format!("{action_fa} ({b})"),
        _ => action_fa.to_owned(),
    };

    ParsedBankSms {
        direction: direction.to_owned(),
        suggested_kind: if direction == "inflow" {
            "receipt".to_owned()
        } else {
            "expense".to_owned()
        },
        amount_rial: fmt_dec(amount),
        bank_name,
        account_tail,
        summary,
    }
}

/// 7-day Sales vs Expense chart point.
#[derive(Debug, Clone, Serialize)]
pub struct ChartDayPoint {
    /// ISO date (`YYYY-MM-DD`).
    pub iso_date: String,
    /// Short Persian Jalali label (e.g. `۲۸ آذر`).
    pub label: String,
    /// Total sales on this day (exact decimal string).
    pub sales: String,
    /// Total expenses on this day (exact decimal string).
    pub expenses: String,
}

/// Rich financial KPI metrics for the mobile dashboard hero & alert strips.
#[derive(Debug, Clone, Serialize)]
pub struct FinancialKpis {
    /// Total liquidity (banks + cash + petty cash).
    pub total_liquidity: String,
    /// Bank accounts subtotal.
    pub bank_total: String,
    /// Cash registers subtotal.
    pub cash_total: String,
    /// Petty cash subtotal.
    pub petty_total: String,
    /// Today's sales total.
    pub today_sales: String,
    /// Today's expense total.
    pub today_expenses: String,
    /// Total sales all time in vault.
    pub total_sales: String,
    /// Total expenses all time in vault.
    pub total_expenses: String,
    /// Net profit (`total_sales + other_income - total_expenses - purchases`).
    pub net_profit: String,
    /// Total receivables (customers owing business).
    pub receivables: String,
    /// Total payables (business owing suppliers).
    pub payables: String,
    /// Count of open checks due within 7 days or overdue.
    pub checks_due_soon: i64,
    /// Count of overdue open checks.
    pub checks_overdue: i64,
    /// Count of products at or below `min_stock`.
    pub low_stock_count: i64,
}

/// Converts between ISO Gregorian and Jalali date strings with rich Persian metadata.
#[derive(Debug, Clone, Serialize)]
pub struct JalaliConversion {
    /// ISO Gregorian date (`YYYY-MM-DD`).
    pub iso_date: String,
    /// Jalali year.
    pub year: i32,
    /// Jalali month (`1..=12`).
    pub month: u32,
    /// Jalali day (`1..=31`).
    pub day: u32,
    /// Formatted `YYYY/MM/DD`.
    pub formatted: String,
    /// Human readable Persian name (`۲۸ آذر ۱۴۰۵`).
    pub month_name_fa: String,
    /// Maximum days in this Jalali month.
    pub month_days: u32,
}

/// Converts either a Jalali `(year, month, day)` triple or an ISO date string.
pub fn convert_jalali(
    iso_date: Option<&str>,
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
) -> Result<JalaliConversion, LocalDbError> {
    let j = if let (Some(y), Some(m), Some(d)) = (year, month, day) {
        let max_d = hesabix_core::calendar::jalali_month_days(y, m)
            .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
        JalaliDate::new(y, m, d.clamp(1, max_d))
            .map_err(|e| LocalDbError::NotFound(e.to_string()))?
    } else if let Some(iso) = iso_date.filter(|s| !s.trim().is_empty()) {
        let g = NaiveDate::parse_from_str(iso.trim(), "%Y-%m-%d")
            .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
        JalaliDate::from_gregorian(g).map_err(|e| LocalDbError::NotFound(e.to_string()))?
    } else {
        JalaliDate::from_gregorian(Utc::now().date_naive())
            .map_err(|e| LocalDbError::NotFound(e.to_string()))?
    };
    let g = j
        .to_gregorian()
        .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
    let month_days = hesabix_core::calendar::jalali_month_days(j.year, j.month)
        .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
    let m_idx = usize::try_from(j.month.saturating_sub(1)).unwrap_or(0);
    Ok(JalaliConversion {
        iso_date: g.format("%Y-%m-%d").to_string(),
        year: j.year,
        month: j.month,
        day: j.day,
        formatted: format!("{:04}/{:02}/{:02}", j.year, j.month, j.day),
        month_name_fa: JALALI_MONTH_NAMES_FA
            .get(m_idx)
            .copied()
            .unwrap_or("")
            .to_owned(),
        month_days,
    })
}

/// Computes the complete mobile dashboard JSON payload in one encrypted SQLCipher read.
pub fn compute_full_dashboard(
    vault: &LocalVault,
    business_slot: &str,
    pin_set: bool,
    pin_locked: bool,
) -> Result<Value, LocalDbError> {
    let counts = repo::local_dashboard_counts(vault)?;
    let accounts = list_accounts_local(vault)?;
    let persons = list_persons_full_local(vault, 100)?;
    let products = list_products_full_local(vault, 100)?;
    let warehouses = list_warehouses_local(vault)?;
    let warehouse_docs = list_warehouse_docs_local(vault, 50)?;
    let banks = list_bank_accounts_local(vault)?;
    let cash_registers = list_cash_registers_local(vault)?;
    let petty_cash = list_petty_cash_local(vault)?;
    let treasury_entries = list_treasury_entries_local(vault, 60)?;
    let checks = list_checks_local(vault)?;
    let docs = repo::list_documents_local(vault, 60)?;
    let conflicts = repo::list_open_local_conflicts(vault)?;

    let bank_total: Decimal = banks
        .iter()
        .map(|b| parse_decimal_lossy_zero(&b.balance))
        .sum();
    let cash_total: Decimal = cash_registers
        .iter()
        .map(|c| parse_decimal_lossy_zero(&c.balance))
        .sum();
    let petty_total: Decimal = petty_cash
        .iter()
        .map(|p| parse_decimal_lossy_zero(&p.balance))
        .sum();
    let total_liquidity = bank_total + cash_total + petty_total;

    let receivables: Decimal = persons
        .iter()
        .map(|p| parse_decimal_lossy_zero(&p.balance))
        .filter(|b| *b > Decimal::ZERO)
        .sum();
    let payables: Decimal = persons
        .iter()
        .map(|p| parse_decimal_lossy_zero(&p.balance))
        .filter(|b| *b < Decimal::ZERO)
        .map(|b| -b)
        .sum();

    let today = Utc::now().date_naive();
    let today_s = today.format("%Y-%m-%d").to_string();

    let mut sales_by_day: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut expenses_by_day: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut total_sales = Decimal::ZERO;
    let mut total_expenses = Decimal::ZERO;
    let mut other_income = Decimal::ZERO;
    let mut total_purchases = Decimal::ZERO;

    for d in &docs {
        let amt = parse_decimal_lossy_zero(&d.total_display);
        match d.document_type.as_str() {
            "invoice_sales" => {
                total_sales += amt;
                *sales_by_day.entry(d.document_date.clone()).or_default() += amt;
            }
            "invoice_sales_return" => {
                total_sales -= amt;
            }
            "invoice_purchase" => {
                total_purchases += amt;
                *expenses_by_day.entry(d.document_date.clone()).or_default() += amt;
            }
            "expense" => {
                total_expenses += amt;
                *expenses_by_day.entry(d.document_date.clone()).or_default() += amt;
            }
            "income" => {
                other_income += amt;
            }
            _ => {}
        }
    }

    let today_sales = sales_by_day.get(&today_s).copied().unwrap_or(Decimal::ZERO);
    let today_expenses = expenses_by_day
        .get(&today_s)
        .copied()
        .unwrap_or(Decimal::ZERO);
    let net_profit = (total_sales + other_income) - (total_expenses + total_purchases);

    let checks_due_soon = checks
        .iter()
        .filter(|c| c.status != "cleared" && c.status != "cancelled" && c.days_until_due <= 7)
        .count() as i64;
    let checks_overdue = checks
        .iter()
        .filter(|c| c.status != "cleared" && c.status != "cancelled" && c.days_until_due < 0)
        .count() as i64;
    let low_stock_count = products
        .iter()
        .filter(|p| {
            p.item_type == "product" && {
                let min_s = parse_decimal_lossy_zero(&p.min_stock);
                min_s > Decimal::ZERO && parse_decimal_lossy_zero(&p.stock_qty) <= min_s
            }
        })
        .count() as i64;

    let mut chart: Vec<ChartDayPoint> = Vec::with_capacity(7);
    for offset in (0..=6).rev() {
        let day = today - Duration::days(offset);
        let iso = day.format("%Y-%m-%d").to_string();
        chart.push(ChartDayPoint {
            label: iso_to_jalali_short_fa(&iso),
            sales: fmt_dec(sales_by_day.get(&iso).copied().unwrap_or(Decimal::ZERO)),
            expenses: fmt_dec(expenses_by_day.get(&iso).copied().unwrap_or(Decimal::ZERO)),
            iso_date: iso,
        });
    }

    let kpis = FinancialKpis {
        total_liquidity: fmt_dec(total_liquidity),
        bank_total: fmt_dec(bank_total),
        cash_total: fmt_dec(cash_total),
        petty_total: fmt_dec(petty_total),
        today_sales: fmt_dec(today_sales),
        today_expenses: fmt_dec(today_expenses),
        total_sales: fmt_dec(total_sales),
        total_expenses: fmt_dec(total_expenses + total_purchases),
        net_profit: fmt_dec(net_profit),
        receivables: fmt_dec(receivables),
        payables: fmt_dec(payables),
        checks_due_soon,
        checks_overdue,
        low_stock_count,
    };

    let recent_documents: Vec<Value> = docs
        .into_iter()
        .map(|d| {
            json!({
                "id": d.id,
                "code": d.code,
                "provisional_code": d.provisional_code,
                "document_date": d.document_date,
                "jalali_date": iso_to_jalali_str(&d.document_date),
                "document_type": d.document_type,
                "description": d.description,
                "sync_state": d.sync_state,
                "total_display": d.total_display,
            })
        })
        .collect();
    let conflict_items: Vec<Value> = conflicts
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

    let jalali_today = iso_to_jalali_str(&today_s);
    let last_sync_at = repo::get_sync_meta(vault).ok().and_then(|m| m.last_sync_at);
    let business_name = get_setting(vault, "business_name")?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| business_slot.to_owned());
    let brand_name = get_setting(vault, "brand_name")?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| business_name.clone());
    let brand_logo_mime = get_setting(vault, "brand_logo_mime")?.filter(|s| !s.trim().is_empty());
    let brand_logo_base64 =
        get_setting(vault, "brand_logo_base64")?.filter(|s| !s.trim().is_empty());
    let custom_server_url = get_setting(vault, "custom_server_url")?.unwrap_or_default();
    let has_access = get_setting(vault, "auth_access_token")?.is_some_and(|s| !s.trim().is_empty());
    let has_refresh =
        get_setting(vault, "auth_refresh_token")?.is_some_and(|s| !s.trim().is_empty());
    let server_user_email = get_setting(vault, "auth_user_email")?.filter(|s| !s.trim().is_empty());
    let currency_unit = get_setting(vault, "currency_unit")?.unwrap_or_else(|| "toman".to_owned());
    let default_vat = get_setting(vault, "default_vat")?.unwrap_or_else(|| "10".to_owned());

    Ok(json!({
        "business_slot": business_slot,
        "business_name": business_name,
        "brand_name": brand_name,
        "brand_logo_mime": brand_logo_mime,
        "brand_logo_base64": brand_logo_base64,
        "custom_server_url": custom_server_url,
        "server_logged_in": has_access || has_refresh,
        "server_user_email": server_user_email,
        "currency_unit": currency_unit,
        "default_vat": default_vat,
        "last_sync_at": last_sync_at,
        "persons_count": counts.persons,
        "products_count": counts.products,
        "documents_count": counts.documents,
        "pending_ops": counts.pending_outbox,
        "open_conflicts": counts.open_conflicts,
        "jalali_today": jalali_today,
        "iso_today": today_s,
        "pin_set": pin_set,
        "pin_locked": pin_locked,
        "kpis": kpis,
        "chart_7d": chart,
        "accounts": accounts,
        "persons": persons,
        "products": products,
        "warehouses": warehouses,
        "warehouse_docs": warehouse_docs,
        "banks": banks,
        "cash_registers": cash_registers,
        "petty_cash": petty_cash,
        "treasury_entries": treasury_entries,
        "checks": checks,
        "recent_documents": recent_documents,
        "conflicts": conflict_items,
    }))
}

/// Computes offline financial reports: Trial Balance, P&L, Balance Sheet, AR/AP, Inventory Value.
pub fn compute_financial_reports(vault: &LocalVault) -> Result<Value, LocalDbError> {
    let mut tb_map: BTreeMap<String, (String, String, Decimal, Decimal)> = BTreeMap::new();
    let mut revenue = Decimal::ZERO;
    let mut expenses = Decimal::ZERO;
    let mut assets = Decimal::ZERO;
    let mut liabilities = Decimal::ZERO;
    let mut equity = Decimal::ZERO;

    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT account_code, account_name, account_type, debit, credit FROM journal_lines ORDER BY account_code ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (code, name, atype, dr_s, cr_s) in rows {
            let dr = parse_decimal_lossy_zero(&dr_s);
            let cr = parse_decimal_lossy_zero(&cr_s);
            let entry = tb_map
                .entry(code)
                .or_insert_with(|| (name, atype.clone(), Decimal::ZERO, Decimal::ZERO));
            entry.2 += dr;
            entry.3 += cr;
            match atype.as_str() {
                "revenue" => revenue += cr - dr,
                "expense" => expenses += dr - cr,
                "asset" => assets += dr - cr,
                "liability" => liabilities += cr - dr,
                "equity" => equity += cr - dr,
                _ => {}
            }
        }
        Ok(())
    })?;

    let trial_balance: Vec<Value> = tb_map
        .into_iter()
        .map(|(code, (name, atype, dr, cr))| {
            json!({
                "account_code": code,
                "account_name": name,
                "account_type": atype,
                "debit": fmt_dec(dr),
                "credit": fmt_dec(cr),
                "net": fmt_dec(dr - cr),
            })
        })
        .collect();

    let persons = list_persons_full_local(vault, 200)?;
    let mut debtors: Vec<Value> = persons
        .iter()
        .filter(|p| parse_decimal_lossy_zero(&p.balance) > Decimal::ZERO)
        .map(|p| json!({ "id": p.id, "name": p.alias_name, "phone": p.phone, "amount": p.balance }))
        .collect();
    let mut creditors: Vec<Value> = persons
        .iter()
        .filter(|p| parse_decimal_lossy_zero(&p.balance) < Decimal::ZERO)
        .map(|p| {
            let abs_b = -parse_decimal_lossy_zero(&p.balance);
            json!({ "id": p.id, "name": p.alias_name, "phone": p.phone, "amount": fmt_dec(abs_b) })
        })
        .collect();
    debtors.sort_by(|a, b| {
        let av = parse_decimal_lossy_zero(a["amount"].as_str().unwrap_or("0"));
        let bv = parse_decimal_lossy_zero(b["amount"].as_str().unwrap_or("0"));
        bv.cmp(&av)
    });
    creditors.sort_by(|a, b| {
        let av = parse_decimal_lossy_zero(a["amount"].as_str().unwrap_or("0"));
        let bv = parse_decimal_lossy_zero(b["amount"].as_str().unwrap_or("0"));
        bv.cmp(&av)
    });

    let products = list_products_full_local(vault, 500)?;
    let inventory_value: Decimal = products
        .iter()
        .filter(|p| p.item_type == "product")
        .map(|p| {
            let q = parse_decimal_lossy_zero(&p.stock_qty).max(Decimal::ZERO);
            let cost = parse_decimal_lossy_zero(&p.purchase_price);
            let price = parse_decimal_lossy_zero(&p.sale_price);
            q * if cost > Decimal::ZERO { cost } else { price }
        })
        .sum();

    let net_profit = revenue - expenses;
    Ok(json!({
        "generated_at": Utc::now().to_rfc3339(),
        "trial_balance": trial_balance,
        "pnl": {
            "revenue": fmt_dec(revenue),
            "expenses": fmt_dec(expenses),
            "net_profit": fmt_dec(net_profit),
        },
        "balance_sheet": {
            "assets": fmt_dec(assets),
            "liabilities": fmt_dec(liabilities),
            "equity": fmt_dec(equity + net_profit),
        },
        "debtors": debtors,
        "creditors": creditors,
        "inventory_value": fmt_dec(inventory_value),
    }))
}
