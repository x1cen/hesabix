//! Typed PostgreSQL repositories for global auth lookups and RLS-scoped tenant data.

use crate::error::DbError;
use crate::numbering::{allocate_next_code, record_code_mapping};
use crate::sqlx;
use crate::sqlx::{PgPool, Row};
use crate::sync_changelog::{append_event, head_seq};
use crate::tenant_tx::TenantTx;
use chrono::{DateTime, NaiveDate, Utc};
use hesabix_core::entities::{
    AccountType, BusinessField, BusinessType, CheckDirection, CheckStatus, InventoryNegativePolicy,
    InventoryValuationMethod, PersonType, ProductItemType, WarehouseDocStatus, WarehouseDocType,
};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{
    AccountId, ApiKeyId, BankAccountId, BusinessId, CashRegisterId, CategoryId, CheckId,
    ConflictId, CurrencyId, DeviceId, DocumentId, DocumentLineId, FiscalYearId, OpId,
    PaymentGatewayId, PaymentIntentId, PersonGroupId, PersonId, PettyCashId, ProductId, ProjectId,
    SessionFamilyId, TaxRateId, UserId, WarehouseDocumentId, WarehouseId,
};
use hesabix_core::inventory::StockMovement;
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, CurrencyRounding, ExchangeRate, Money, Quantity};
use hesabix_core::rbac::{PermissionFlag, PermissionSet};
use hesabix_core::tax::{VatPeriodSummary, summarize_vat};
use hesabix_proto::accounting::{
    AccountDto, AccountLedgerRowDto, BalanceSheetReportDto, BankAccountDto, BusinessDto,
    CashRegisterDto, CategoryDto, CheckDto, CurrencyDto, DashboardSummaryDto, DocumentDto,
    DocumentLineDto, DocumentSummaryDto, FiscalYearDto, PersonDto, PersonGroupDto, PettyCashDto,
    PnlReportDto, ProductDto, TaxRateDto, TrialBalanceRowDto, WarehouseDocDto, WarehouseDocLineDto,
    WarehouseDto,
};
use hesabix_proto::payments::{
    PaymentGatewayDto, PaymentGatewayProvider, PaymentIntentDto, PaymentIntentStatus,
};
use hesabix_proto::sync::{
    ConflictReason, ConflictResolution, SyncClientStatusDto, SyncConflictDto, SyncOpKind,
};
use rust_decimal::Decimal;
use uuid::Uuid;

/// Global user row for authentication lookups (never exposes password hash in DTOs).
#[derive(Debug, Clone)]
pub struct UserRow {
    /// User ID.
    pub id: UserId,
    /// Email.
    pub email: Option<String>,
    /// Mobile.
    pub mobile: Option<String>,
    /// First name.
    pub first_name: Option<String>,
    /// Last name.
    pub last_name: Option<String>,
    /// Argon2id password hash string (redacted in `hesabix-auth`).
    pub password_hash: String,
    /// Active flag.
    pub is_active: bool,
    /// Created UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Global API key row for constant-time auth verification.
#[derive(Debug, Clone)]
pub struct ApiKeyRow {
    /// Key ID.
    pub id: ApiKeyId,
    /// Owner user ID.
    pub user_id: UserId,
    /// SHA-256 hex hash of secret.
    pub key_hash: String,
    /// `personal` or `mcp`.
    pub key_type: String,
    /// Mandatory pinned business ID for MCP keys (`R-11`).
    pub business_id: Option<BusinessId>,
    /// Optional expiration.
    pub expires_at: Option<DateTime<Utc>>,
    /// Revocation timestamp.
    pub revoked_at: Option<DateTime<Utc>>,
}

/// Global business access metadata checked before entering `TenantTx`.
#[derive(Debug, Clone)]
pub struct BusinessAccessRow {
    /// Business ID.
    pub id: BusinessId,
    /// Owner user ID.
    pub owner_id: UserId,
    /// Soft-delete timestamp.
    pub deleted_at: Option<DateTime<Utc>>,
}

/// Creates a new user account.
pub async fn create_user(
    pool: &PgPool,
    id: UserId,
    email: Option<&str>,
    mobile: Option<&str>,
    first_name: Option<&str>,
    last_name: Option<&str>,
    password_hash: &str,
) -> Result<UserRow, DbError> {
    let row = sqlx::query(
        "INSERT INTO users (id, email, mobile, first_name, last_name, password_hash)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, email, mobile, first_name, last_name, password_hash, is_active, created_at",
    )
    .bind(id.as_uuid())
    .bind(email)
    .bind(mobile)
    .bind(first_name)
    .bind(last_name)
    .bind(password_hash)
    .fetch_one(pool)
    .await
    .map_err(|e| {
        if DbError::is_unique_violation(&e) {
            DbError::Conflict("user with email or mobile already exists".to_owned())
        } else {
            DbError::Sqlx(e)
        }
    })?;
    user_from_row(&row)
}

/// Finds a user by email or mobile identifier.
pub async fn find_user_by_identifier(
    pool: &PgPool,
    identifier: &str,
) -> Result<Option<UserRow>, DbError> {
    let row = sqlx::query(
        "SELECT id, email, mobile, first_name, last_name, password_hash, is_active, created_at
         FROM users
         WHERE LOWER(email) = LOWER($1) OR mobile = $1",
    )
    .bind(identifier.trim())
    .fetch_optional(pool)
    .await?;
    row.as_ref().map(user_from_row).transpose()
}

/// Finds a user by UUIDv7.
pub async fn find_user_by_id(pool: &PgPool, user_id: UserId) -> Result<Option<UserRow>, DbError> {
    let row = sqlx::query(
        "SELECT id, email, mobile, first_name, last_name, password_hash, is_active, created_at
         FROM users WHERE id = $1",
    )
    .bind(user_id.as_uuid())
    .fetch_optional(pool)
    .await?;
    row.as_ref().map(user_from_row).transpose()
}

fn user_from_row(row: &sqlx::postgres::PgRow) -> Result<UserRow, DbError> {
    Ok(UserRow {
        id: UserId::from_uuid(row.try_get("id")?),
        email: row.try_get("email")?,
        mobile: row.try_get("mobile")?,
        first_name: row.try_get("first_name")?,
        last_name: row.try_get("last_name")?,
        password_hash: row.try_get("password_hash")?,
        is_active: row.try_get("is_active")?,
        created_at: row.try_get("created_at")?,
    })
}

/// Inserts a hashed refresh token belonging to a session family.
pub async fn insert_refresh_session(
    pool: &PgPool,
    user_id: UserId,
    family_id: SessionFamilyId,
    device_id: DeviceId,
    token_hash: &str,
    expires_at: DateTime<Utc>,
) -> Result<Uuid, DbError> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO refresh_sessions (id, user_id, family_id, device_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(user_id.as_uuid())
    .bind(family_id.as_uuid())
    .bind(device_id.as_uuid())
    .bind(token_hash)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(id)
}

/// Refresh session row returned on rotation lookup.
#[derive(Debug, Clone)]
pub struct RefreshSessionRow {
    /// Session row ID.
    pub id: Uuid,
    /// User ID.
    pub user_id: UserId,
    /// Token family ID.
    pub family_id: SessionFamilyId,
    /// Bound device ID.
    pub device_id: DeviceId,
    /// Timestamp when already rotated (non-null indicates reuse attack!).
    pub rotated_at: Option<DateTime<Utc>>,
    /// Timestamp when revoked.
    pub revoked_at: Option<DateTime<Utc>>,
    /// Expiry timestamp.
    pub expires_at: DateTime<Utc>,
}

/// Looks up a refresh session by SHA-256 token hash.
pub async fn find_refresh_session(
    pool: &PgPool,
    token_hash: &str,
) -> Result<Option<RefreshSessionRow>, DbError> {
    let row = sqlx::query(
        "SELECT id, user_id, family_id, device_id, rotated_at, revoked_at, expires_at
         FROM refresh_sessions WHERE token_hash = $1",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    match row {
        Some(r) => Ok(Some(RefreshSessionRow {
            id: r.try_get("id")?,
            user_id: UserId::from_uuid(r.try_get("user_id")?),
            family_id: SessionFamilyId::from_uuid(r.try_get("family_id")?),
            device_id: DeviceId::from_uuid(r.try_get("device_id")?),
            rotated_at: r.try_get("rotated_at")?,
            revoked_at: r.try_get("revoked_at")?,
            expires_at: r.try_get("expires_at")?,
        })),
        None => Ok(None),
    }
}

/// Marks a refresh token as rotated.
pub async fn mark_refresh_rotated(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE refresh_sessions SET rotated_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Revokes an entire refresh token family (used on logout or reuse attack detection).
pub async fn revoke_refresh_family(
    pool: &PgPool,
    family_id: SessionFamilyId,
) -> Result<(), DbError> {
    sqlx::query("UPDATE refresh_sessions SET revoked_at = NOW() WHERE family_id = $1 AND revoked_at IS NULL")
        .bind(family_id.as_uuid())
        .execute(pool)
        .await?;
    Ok(())
}

/// Parameters for inserting a new API/MCP key.
#[derive(Debug, Clone)]
pub struct NewApiKey<'a> {
    /// Key ID.
    pub id: ApiKeyId,
    /// Owner user ID.
    pub user_id: UserId,
    /// SHA-256 hex digest.
    pub key_hash: &'a str,
    /// `personal` or `mcp`.
    pub key_type: &'a str,
    /// Pinned tenant for MCP keys.
    pub business_id: Option<BusinessId>,
    /// Key label.
    pub name: &'a str,
    /// Optional expiration.
    pub expires_at: Option<DateTime<Utc>>,
}

/// Inserts a hashed API or MCP key.
pub async fn insert_api_key(pool: &PgPool, key: NewApiKey<'_>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO api_keys (id, user_id, key_hash, key_type, business_id, name, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(key.id.as_uuid())
    .bind(key.user_id.as_uuid())
    .bind(key.key_hash)
    .bind(key.key_type)
    .bind(key.business_id.map(|b| b.as_uuid()))
    .bind(key.name)
    .bind(key.expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// Looks up an API key by SHA-256 hex hash.
pub async fn find_api_key_by_hash(
    pool: &PgPool,
    key_hash: &str,
) -> Result<Option<ApiKeyRow>, DbError> {
    let row = sqlx::query(
        "SELECT id, user_id, key_hash, key_type, business_id, expires_at, revoked_at
         FROM api_keys WHERE key_hash = $1",
    )
    .bind(key_hash)
    .fetch_optional(pool)
    .await?;
    match row {
        Some(r) => Ok(Some(ApiKeyRow {
            id: ApiKeyId::from_uuid(r.try_get("id")?),
            user_id: UserId::from_uuid(r.try_get("user_id")?),
            key_hash: r.try_get("key_hash")?,
            key_type: r.try_get("key_type")?,
            business_id: r
                .try_get::<Option<Uuid>, _>("business_id")?
                .map(BusinessId::from_uuid),
            expires_at: r.try_get("expires_at")?,
            revoked_at: r.try_get("revoked_at")?,
        })),
        None => Ok(None),
    }
}

/// Loads business ownership and soft-delete status.
pub async fn find_business_access(
    pool: &PgPool,
    business_id: BusinessId,
) -> Result<Option<BusinessAccessRow>, DbError> {
    let row = sqlx::query("SELECT id, owner_id, deleted_at FROM businesses WHERE id = $1")
        .bind(business_id.as_uuid())
        .fetch_optional(pool)
        .await?;
    match row {
        Some(r) => Ok(Some(BusinessAccessRow {
            id: BusinessId::from_uuid(r.try_get("id")?),
            owner_id: UserId::from_uuid(r.try_get("owner_id")?),
            deleted_at: r.try_get("deleted_at")?,
        })),
        None => Ok(None),
    }
}

/// Fetches a member's typed permissions and expiry inside an active RLS transaction.
pub async fn fetch_member_permission(
    tx: &mut TenantTx<'_>,
    user_id: UserId,
) -> Result<Option<(PermissionSet, Option<DateTime<Utc>>)>, DbError> {
    let row = sqlx::query(
        "SELECT permissions, membership_expires_at FROM business_permissions
         WHERE business_id = $1 AND user_id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(user_id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let perms_json: serde_json::Value = r.try_get("permissions")?;
    let flags: Vec<PermissionFlag> = serde_json::from_value(perms_json).unwrap_or_default();
    let expires_at: Option<DateTime<Utc>> = r.try_get("membership_expires_at")?;
    Ok(Some((PermissionSet::from_flags(flags), expires_at)))
}

/// Grants or updates member permissions inside an active RLS transaction.
pub async fn upsert_member_permission(
    tx: &mut TenantTx<'_>,
    user_id: UserId,
    perms: &PermissionSet,
    expires_at: Option<DateTime<Utc>>,
) -> Result<(), DbError> {
    let perms_json = serde_json::to_value(perms.flags.iter().copied().collect::<Vec<_>>())?;
    sqlx::query(
        "INSERT INTO business_permissions (business_id, user_id, permissions, membership_expires_at)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (business_id, user_id) DO UPDATE
         SET permissions = EXCLUDED.permissions,
             membership_expires_at = EXCLUDED.membership_expires_at,
             updated_at = NOW()",
    )
    .bind(tx.business_id().as_uuid())
    .bind(user_id.as_uuid())
    .bind(perms_json)
    .bind(expires_at)
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Lists all currencies.
pub async fn list_currencies(pool: &PgPool) -> Result<Vec<CurrencyDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, title, symbol, decimal_places, round_monetary_amounts, rounding_strategy
         FROM currencies ORDER BY code ASC",
    )
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let dp: i16 = r.try_get("decimal_places")?;
        let rs: String = r.try_get("rounding_strategy")?;
        out.push(CurrencyDto {
            id: CurrencyId::from_uuid(r.try_get("id")?),
            code: r.try_get("code")?,
            title: r.try_get("title")?,
            symbol: r.try_get("symbol")?,
            decimal_places: u32::try_from(dp.max(0)).unwrap_or(2),
            round_monetary_amounts: r.try_get("round_monetary_amounts")?,
            rounding_strategy: if rs == "half_even" {
                CurrencyRounding::HalfEven
            } else {
                CurrencyRounding::HalfAwayFromZero
            },
        });
    }
    Ok(out)
}

/// Ensures default seed currencies (`IRR`, `IRT`, `USD`, `EUR`) exist.
pub async fn seed_default_currencies(pool: &PgPool) -> Result<(), DbError> {
    let seeds = [
        ("IRR", "Iranian Rial", "﷼", 0i16),
        ("IRT", "Iranian Toman", "تومان", 0i16),
        ("USD", "US Dollar", "$", 2i16),
        ("EUR", "Euro", "€", 2i16),
    ];
    for (code, title, symbol, dp) in seeds {
        sqlx::query(
            "INSERT INTO currencies (id, code, title, symbol, decimal_places)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (code) DO NOTHING",
        )
        .bind(Uuid::now_v7())
        .bind(code)
        .bind(title)
        .bind(symbol)
        .bind(dp)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Parameters for creating a new business tenant.
#[derive(Debug, Clone)]
pub struct NewBusiness<'a> {
    /// Owner user ID.
    pub owner_id: UserId,
    /// Display name.
    pub name: &'a str,
    /// Business type.
    pub business_type: BusinessType,
    /// Business field.
    pub business_field: BusinessField,
    /// Default base currency ID.
    pub default_currency_id: CurrencyId,
    /// Optional national ID.
    pub national_id: Option<&'a str>,
    /// Optional economic ID.
    pub economic_id: Option<&'a str>,
    /// Negative inventory policy.
    pub negative_policy: InventoryNegativePolicy,
}

/// Creates a business record and initializes owner membership + sync sequence.
pub async fn create_business(
    pool: &PgPool,
    new_biz: NewBusiness<'_>,
) -> Result<BusinessDto, DbError> {
    let id = BusinessId::new_v7();
    let bt = enum_to_snake(&new_biz.business_type)?;
    let bf = enum_to_snake(&new_biz.business_field)?;
    let np = enum_to_snake(&new_biz.negative_policy)?;

    let row = sqlx::query(
        "INSERT INTO businesses (id, owner_id, name, business_type, business_field, default_currency_id, national_id, economic_id, inventory_negative_policy)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING created_at",
    )
    .bind(id.as_uuid())
    .bind(new_biz.owner_id.as_uuid())
    .bind(new_biz.name)
    .bind(bt)
    .bind(bf)
    .bind(new_biz.default_currency_id.as_uuid())
    .bind(new_biz.national_id)
    .bind(new_biz.economic_id)
    .bind(np)
    .fetch_one(pool)
    .await?;
    let created_at: DateTime<Utc> = row.try_get("created_at")?;

    let mut tx = TenantTx::begin(pool, id).await?;
    upsert_member_permission(&mut tx, new_biz.owner_id, &PermissionSet::owner(), None).await?;
    sqlx::query(
        "INSERT INTO business_sync_sequences (business_id, last_seq) VALUES ($1, 0)
         ON CONFLICT (business_id) DO NOTHING",
    )
    .bind(id.as_uuid())
    .execute(tx.conn())
    .await?;
    tx.commit().await?;

    Ok(BusinessDto {
        id,
        name: new_biz.name.to_owned(),
        business_type: new_biz.business_type,
        business_field: new_biz.business_field,
        default_currency_id: new_biz.default_currency_id,
        is_multi_currency: false,
        inventory_negative_policy: new_biz.negative_policy,
        created_at,
    })
}

/// Inserts a fiscal year inside an RLS transaction.
pub async fn create_fiscal_year(
    tx: &mut TenantTx<'_>,
    id: FiscalYearId,
    title: &str,
    start_date: NaiveDate,
    end_date: NaiveDate,
    valuation: InventoryValuationMethod,
) -> Result<FiscalYearDto, DbError> {
    let method_s = enum_to_snake(&valuation)?;
    sqlx::query(
        "INSERT INTO fiscal_years (id, business_id, title, start_date, end_date, inventory_valuation_method, is_last)
         VALUES ($1, $2, $3, $4, $5, $6, TRUE)",
    )
    .bind(id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(title)
    .bind(start_date)
    .bind(end_date)
    .bind(method_s)
    .execute(tx.conn())
    .await?;
    Ok(FiscalYearDto {
        id,
        business_id: tx.business_id(),
        title: title.to_owned(),
        start_date,
        end_date,
        is_closed: false,
        inventory_valuation_method: valuation,
    })
}

/// Inserts an account inside an RLS transaction.
pub async fn create_account(
    tx: &mut TenantTx<'_>,
    id: AccountId,
    parent_id: Option<AccountId>,
    code: &str,
    name: &str,
    account_type: AccountType,
    hlc: Hlc,
) -> Result<AccountDto, DbError> {
    let at_s = enum_to_snake(&account_type)?;
    sqlx::query(
        "INSERT INTO accounts (id, business_id, parent_id, code, name, account_type, hlc_ms, hlc_logical, hlc_node)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(parent_id.map(|p| p.as_uuid()))
    .bind(code)
    .bind(name)
    .bind(at_s)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .execute(tx.conn())
    .await
    .map_err(|e| {
        if DbError::is_unique_violation(&e) {
            DbError::Conflict(format!("account code already exists: {code}"))
        } else {
            DbError::Sqlx(e)
        }
    })?;
    let dto = AccountDto {
        id,
        parent_id,
        code: code.to_owned(),
        name: name.to_owned(),
        account_type,
        version: 1,
    };
    let payload = serde_json::to_value(&dto)?;
    append_event(
        tx,
        "account",
        id.as_uuid(),
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok(dto)
}

/// Lists accounts in the active business.
pub async fn list_accounts(tx: &mut TenantTx<'_>) -> Result<Vec<AccountDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, parent_id, code, name, account_type, version
         FROM accounts WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let at_s: String = r.try_get("account_type")?;
        let account_type: AccountType = serde_json::from_value(serde_json::Value::String(at_s))?;
        out.push(AccountDto {
            id: AccountId::from_uuid(r.try_get("id")?),
            parent_id: r
                .try_get::<Option<Uuid>, _>("parent_id")?
                .map(AccountId::from_uuid),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            account_type,
            version: r.try_get("version")?,
        });
    }
    Ok(out)
}

/// Inserts a person inside an RLS transaction and appends a changelog event.
pub async fn create_person(
    tx: &mut TenantTx<'_>,
    dto: &PersonDto,
    hlc: Hlc,
) -> Result<(PersonDto, i64), DbError> {
    let types: Vec<String> = dto
        .person_types
        .iter()
        .map(enum_to_snake)
        .collect::<Result<Vec<_>, _>>()?;
    sqlx::query(
        "INSERT INTO persons (id, business_id, person_group_id, code, alias_name, person_types, phone, email, address, national_id, version, hlc_ms, hlc_logical, hlc_node)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 1, $11, $12, $13)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.person_group_id.map(|g| g.as_uuid()))
    .bind(&dto.code)
    .bind(&dto.alias_name)
    .bind(&types)
    .bind(&dto.phone)
    .bind(&dto.email)
    .bind(&dto.address)
    .bind(&dto.national_id)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .execute(tx.conn())
    .await
    .map_err(|e| {
        if DbError::is_unique_violation(&e) {
            DbError::Conflict(format!("person code already exists: {}", dto.code))
        } else {
            DbError::Sqlx(e)
        }
    })?;
    let mut created = dto.clone();
    created.version = 1;
    let payload = serde_json::to_value(&created)?;
    let seq = append_event(
        tx,
        "person",
        created.id.as_uuid(),
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok((created, seq))
}

/// Lists persons in the active business.
pub async fn list_persons(
    tx: &mut TenantTx<'_>,
    limit: i64,
    offset: i64,
) -> Result<Vec<PersonDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, person_group_id, code, alias_name, person_types, phone, email, address, national_id, version
         FROM persons WHERE business_id = $1 ORDER BY code ASC LIMIT $2 OFFSET $3",
    )
    .bind(tx.business_id().as_uuid())
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let types_s: Vec<String> = r.try_get("person_types")?;
        let mut person_types = Vec::with_capacity(types_s.len());
        for t in types_s {
            let pt: PersonType = serde_json::from_value(serde_json::Value::String(t))?;
            person_types.push(pt);
        }
        out.push(PersonDto {
            id: PersonId::from_uuid(r.try_get("id")?),
            person_group_id: r
                .try_get::<Option<Uuid>, _>("person_group_id")?
                .map(Into::into),
            code: r.try_get("code")?,
            alias_name: r.try_get("alias_name")?,
            person_types,
            phone: r.try_get("phone")?,
            email: r.try_get("email")?,
            address: r.try_get("address")?,
            national_id: r.try_get("national_id")?,
            version: r.try_get("version")?,
        });
    }
    Ok(out)
}

/// Inserts a product or service inside an RLS transaction.
pub async fn create_product(
    tx: &mut TenantTx<'_>,
    dto: &ProductDto,
    hlc: Hlc,
) -> Result<(ProductDto, i64), DbError> {
    let item_s = enum_to_snake(&dto.item_type)?;
    sqlx::query(
        "INSERT INTO products (id, business_id, category_id, code, name, item_type, sale_price, purchase_price, barcode, unit, version, hlc_ms, hlc_logical, hlc_node)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 1, $11, $12, $13)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.category_id.map(|c| c.as_uuid()))
    .bind(&dto.code)
    .bind(&dto.name)
    .bind(item_s)
    .bind(dto.sale_price.value())
    .bind(dto.purchase_price.value())
    .bind(&dto.barcode)
    .bind(&dto.unit)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .execute(tx.conn())
    .await
    .map_err(|e| {
        if DbError::is_unique_violation(&e) {
            DbError::Conflict(format!("product code already exists: {}", dto.code))
        } else {
            DbError::Sqlx(e)
        }
    })?;
    let mut created = dto.clone();
    created.version = 1;
    let payload = serde_json::to_value(&created)?;
    let seq = append_event(
        tx,
        "product",
        created.id.as_uuid(),
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok((created, seq))
}

/// Lists products in the active business.
pub async fn list_products(
    tx: &mut TenantTx<'_>,
    limit: i64,
    offset: i64,
) -> Result<Vec<ProductDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, category_id, code, name, item_type, sale_price, purchase_price, barcode, unit, version
         FROM products WHERE business_id = $1 ORDER BY code ASC LIMIT $2 OFFSET $3",
    )
    .bind(tx.business_id().as_uuid())
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let it_s: String = r.try_get("item_type")?;
        let item_type: ProductItemType = serde_json::from_value(serde_json::Value::String(it_s))?;
        let sale: Decimal = r.try_get("sale_price")?;
        let purch: Decimal = r.try_get("purchase_price")?;
        out.push(ProductDto {
            id: ProductId::from_uuid(r.try_get("id")?),
            category_id: r.try_get::<Option<Uuid>, _>("category_id")?.map(Into::into),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            item_type,
            sale_price: Money::from_decimal(sale),
            purchase_price: Money::from_decimal(purch),
            barcode: r.try_get("barcode")?,
            unit: r.try_get("unit")?,
            version: r.try_get("version")?,
        });
    }
    Ok(out)
}

/// Inserts a warehouse inside an RLS transaction.
pub async fn create_warehouse(
    tx: &mut TenantTx<'_>,
    dto: &WarehouseDto,
    hlc: Hlc,
) -> Result<WarehouseDto, DbError> {
    sqlx::query(
        "INSERT INTO warehouses (id, business_id, code, name, is_active, version, hlc_ms, hlc_logical, hlc_node)
         VALUES ($1, $2, $3, $4, $5, 1, $6, $7, $8)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(&dto.code)
    .bind(&dto.name)
    .bind(dto.is_active)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .execute(tx.conn())
    .await
    .map_err(|e| {
        if DbError::is_unique_violation(&e) {
            DbError::Conflict(format!("warehouse code already exists: {}", dto.code))
        } else {
            DbError::Sqlx(e)
        }
    })?;
    let mut created = dto.clone();
    created.version = 1;
    let payload = serde_json::to_value(&created)?;
    append_event(
        tx,
        "warehouse",
        created.id.as_uuid(),
        SyncOpKind::Create,
        1,
        hlc,
        &payload,
    )
    .await?;
    Ok(created)
}

/// Persists a balanced `JournalDocument`, allocating a canonical sequential code and
/// optionally recording the immutable `provisional_code -> canonical_code` mapping.
pub async fn insert_posted_document(
    tx: &mut TenantTx<'_>,
    doc: &JournalDocument,
    hlc: Hlc,
) -> Result<(String, i64), DbError> {
    let doc_type_s = enum_to_snake(&doc.document_type)?;
    let status_s = enum_to_snake(&doc.status)?;
    let canonical_code = match &doc.code {
        Some(c) if !c.is_empty() => c.clone(),
        _ => allocate_next_code(tx, &doc_type_s, doc.document_date).await?,
    };

    sqlx::query(
        "INSERT INTO documents (
            id, business_id, fiscal_year_id, currency_id, created_by_user_id, project_id,
            code, provisional_code, document_date, registered_at, document_type, status,
            is_proforma, description, version, hlc_ms, hlc_logical, hlc_node
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,1,$15,$16,$17)",
    )
    .bind(doc.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(doc.fiscal_year_id.as_uuid())
    .bind(doc.currency_id.as_uuid())
    .bind(doc.created_by_user_id.as_uuid())
    .bind(doc.project_id.map(|p| p.as_uuid()))
    .bind(&canonical_code)
    .bind(&doc.provisional_code)
    .bind(doc.document_date)
    .bind(doc.registered_at)
    .bind(&doc_type_s)
    .bind(&status_s)
    .bind(doc.is_proforma)
    .bind(&doc.description)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .execute(tx.conn())
    .await
    .map_err(|e| {
        if DbError::is_unique_violation(&e) {
            DbError::Conflict(format!("document code collision: {canonical_code}"))
        } else {
            DbError::Sqlx(e)
        }
    })?;

    for line in &doc.lines {
        sqlx::query(
            "INSERT INTO document_lines (
                id, business_id, document_id, account_id, person_id, product_id,
                bank_account_id, cash_register_id, petty_cash_id, check_id,
                quantity, debit, credit, exchange_rate, debit_base, credit_base, description
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)",
        )
        .bind(line.id.as_uuid())
        .bind(tx.business_id().as_uuid())
        .bind(doc.id.as_uuid())
        .bind(line.account_id.as_uuid())
        .bind(line.person_id.map(|x| x.as_uuid()))
        .bind(line.product_id.map(|x| x.as_uuid()))
        .bind(line.bank_account_id.map(|x| x.as_uuid()))
        .bind(line.cash_register_id.map(|x| x.as_uuid()))
        .bind(line.petty_cash_id.map(|x| x.as_uuid()))
        .bind(line.check_id.map(|x| x.as_uuid()))
        .bind(line.quantity.map(Quantity::value))
        .bind(line.debit.value())
        .bind(line.credit.value())
        .bind(line.exchange_rate.value())
        .bind(line.debit_base.value())
        .bind(line.credit_base.value())
        .bind(&line.description)
        .execute(tx.conn())
        .await?;
    }

    if let Some(prov) = &doc.provisional_code {
        record_code_mapping(tx, doc.id, prov, &canonical_code).await?;
    }

    let total_debit_base: Decimal = doc.lines.iter().map(|l| l.debit_base.value()).sum();
    let payload = serde_json::json!({
        "id": doc.id,
        "fiscal_year_id": doc.fiscal_year_id,
        "currency_id": doc.currency_id,
        "code": canonical_code,
        "provisional_code": doc.provisional_code,
        "document_type": doc_type_s,
        "document_date": doc.document_date,
        "status": status_s,
        "description": doc.description,
        "total": total_debit_base.normalize().to_string(),
    });
    let seq = append_event(
        tx,
        "document",
        doc.id.as_uuid(),
        if doc.status == DocumentStatus::Posted {
            SyncOpKind::Post
        } else {
            SyncOpKind::Create
        },
        1,
        hlc,
        &payload,
    )
    .await?;

    Ok((canonical_code, seq))
}

/// Parameters for recording a quarantined sync conflict.
#[derive(Debug, Clone)]
pub struct NewConflict<'a> {
    /// Conflict UUIDv7.
    pub conflict_id: ConflictId,
    /// Original op ID.
    pub op_id: OpId,
    /// Entity type.
    pub entity_type: &'a str,
    /// Entity ID.
    pub entity_id: Uuid,
    /// Structured reason.
    pub reason: ConflictReason,
    /// Safe message.
    pub message: &'a str,
    /// Preserved local payload.
    pub local_payload_json: &'a serde_json::Value,
    /// Optional server snapshot.
    pub server_snapshot_json: Option<&'a serde_json::Value>,
}

/// Inserts a quarantined conflict into `sync_conflicts`.
pub async fn record_sync_conflict(
    tx: &mut TenantTx<'_>,
    c: NewConflict<'_>,
) -> Result<(), DbError> {
    let reason_s = enum_to_snake(&c.reason)?;
    sqlx::query(
        "INSERT INTO sync_conflicts (id, business_id, op_id, entity_type, entity_id, reason, message, local_payload_json, server_snapshot_json)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(c.conflict_id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(c.op_id.as_uuid())
    .bind(c.entity_type)
    .bind(c.entity_id)
    .bind(reason_s)
    .bind(c.message)
    .bind(c.local_payload_json)
    .bind(c.server_snapshot_json)
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Lists unresolved sync conflicts for the active business.
pub async fn list_open_conflicts(tx: &mut TenantTx<'_>) -> Result<Vec<SyncConflictDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, op_id, entity_type, entity_id, reason, message, local_payload_json, server_snapshot_json, resolution, created_at
         FROM sync_conflicts WHERE business_id = $1 AND resolved_at IS NULL ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let reason_s: String = r.try_get("reason")?;
        let reason: ConflictReason = serde_json::from_value(serde_json::Value::String(reason_s))?;
        let res_opt: Option<String> = r.try_get("resolution")?;
        let resolution = match res_opt {
            Some(s) => Some(serde_json::from_value::<ConflictResolution>(
                serde_json::Value::String(s),
            )?),
            None => None,
        };
        out.push(SyncConflictDto {
            id: ConflictId::from_uuid(r.try_get("id")?),
            op_id: OpId::from_uuid(r.try_get("op_id")?),
            entity_type: r.try_get("entity_type")?,
            entity_id: r.try_get("entity_id")?,
            reason,
            message: r.try_get("message")?,
            local_payload_json: r.try_get("local_payload_json")?,
            server_snapshot_json: r.try_get("server_snapshot_json")?,
            resolution,
            created_at: r.try_get("created_at")?,
        });
    }
    Ok(out)
}

/// Marks a conflict resolved.
pub async fn resolve_conflict(
    tx: &mut TenantTx<'_>,
    conflict_id: ConflictId,
    user_id: UserId,
    resolution: ConflictResolution,
    note: Option<&str>,
) -> Result<bool, DbError> {
    let res_s = enum_to_snake(&resolution)?;
    let done = sqlx::query(
        "UPDATE sync_conflicts
         SET resolution = $3, resolution_note = $4, resolved_by_user_id = $5, resolved_at = NOW()
         WHERE business_id = $1 AND id = $2 AND resolved_at IS NULL",
    )
    .bind(tx.business_id().as_uuid())
    .bind(conflict_id.as_uuid())
    .bind(res_s)
    .bind(note)
    .bind(user_id.as_uuid())
    .execute(tx.conn())
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Computes the posted trial balance in base currency for the active business.
pub async fn trial_balance(tx: &mut TenantTx<'_>) -> Result<Vec<TrialBalanceRowDto>, DbError> {
    let rows = sqlx::query(
        "SELECT a.id, a.code, a.name,
                COALESCE(SUM(dl.debit_base), 0) AS dr,
                COALESCE(SUM(dl.credit_base), 0) AS cr
         FROM accounts a
         LEFT JOIN document_lines dl ON dl.business_id = a.business_id AND dl.account_id = a.id
         LEFT JOIN documents d ON d.business_id = dl.business_id AND d.id = dl.document_id AND d.status = 'posted'
         WHERE a.business_id = $1
         GROUP BY a.id, a.code, a.name
         ORDER BY a.code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let dr: Decimal = r.try_get("dr")?;
        let cr: Decimal = r.try_get("cr")?;
        out.push(TrialBalanceRowDto {
            account_id: AccountId::from_uuid(r.try_get("id")?),
            account_code: r.try_get("code")?,
            account_name: r.try_get("name")?,
            total_debit_base: BaseMoney::from_decimal(dr),
            total_credit_base: BaseMoney::from_decimal(cr),
            net_balance_base: BaseMoney::from_decimal(dr - cr),
        });
    }
    Ok(out)
}

/// Computes dashboard KPIs for the active business.
pub async fn dashboard_summary(tx: &mut TenantTx<'_>) -> Result<DashboardSummaryDto, DbError> {
    let biz = tx.business_id().as_uuid();
    let posted_documents: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM documents WHERE business_id = $1 AND status = 'posted'",
    )
    .bind(biz)
    .fetch_one(tx.conn())
    .await?;
    let person_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM persons WHERE business_id = $1")
            .bind(biz)
            .fetch_one(tx.conn())
            .await?;
    let product_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE business_id = $1")
            .bind(biz)
            .fetch_one(tx.conn())
            .await?;
    let pending_conflicts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sync_conflicts WHERE business_id = $1 AND resolved_at IS NULL",
    )
    .bind(biz)
    .fetch_one(tx.conn())
    .await?;
    let total_sales: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(dl.credit_base), 0)
         FROM document_lines dl
         JOIN documents d ON d.business_id = dl.business_id AND d.id = dl.document_id
         JOIN accounts a ON a.business_id = dl.business_id AND a.id = dl.account_id
         WHERE dl.business_id = $1 AND d.status = 'posted' AND a.account_type = 'revenue'",
    )
    .bind(biz)
    .fetch_one(tx.conn())
    .await?;
    let cash_bank: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(dl.debit_base - dl.credit_base), 0)
         FROM document_lines dl
         JOIN documents d ON d.business_id = dl.business_id AND d.id = dl.document_id
         WHERE dl.business_id = $1 AND d.status = 'posted'
           AND (dl.bank_account_id IS NOT NULL OR dl.cash_register_id IS NOT NULL OR dl.petty_cash_id IS NOT NULL)",
    )
    .bind(biz)
    .fetch_one(tx.conn())
    .await?;
    Ok(DashboardSummaryDto {
        posted_documents,
        total_sales_base: BaseMoney::from_decimal(total_sales),
        cash_and_bank_base: BaseMoney::from_decimal(cash_bank),
        person_count,
        product_count,
        pending_conflicts,
    })
}

/// Builds a consistent bootstrap snapshot JSON + watermark `server_seq` for fresh offline devices.
pub async fn bootstrap_snapshot(
    tx: &mut TenantTx<'_>,
) -> Result<(i64, serde_json::Value), DbError> {
    let seq = head_seq(tx).await?;
    let accounts = list_accounts(tx).await?;
    let persons = list_persons(tx, 500, 0).await?;
    let products = list_products(tx, 500, 0).await?;
    let collections = serde_json::json!({
        "accounts": accounts,
        "persons": persons,
        "products": products,
    });
    Ok((seq, collections))
}

/// Finds a document by either canonical code or immutable provisional code (`R-17`).
pub async fn find_document_code_by_provisional(
    tx: &mut TenantTx<'_>,
    provisional_code: &str,
) -> Result<Option<(DocumentId, String)>, DbError> {
    let row = sqlx::query(
        "SELECT document_id, canonical_code FROM document_code_mappings
         WHERE business_id = $1 AND provisional_code = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(provisional_code)
    .fetch_optional(tx.conn())
    .await?;
    match row {
        Some(r) => Ok(Some((
            DocumentId::from_uuid(r.try_get("document_id")?),
            r.try_get("canonical_code")?,
        ))),
        None => Ok(None),
    }
}

/// Fetches a business's open fiscal year for a given date.
pub async fn find_fiscal_year_by_id(
    tx: &mut TenantTx<'_>,
    fy_id: FiscalYearId,
) -> Result<Option<hesabix_core::entities::FiscalYear>, DbError> {
    let row = sqlx::query(
        "SELECT title, start_date, end_date, is_closed, inventory_valuation_method
         FROM fiscal_years WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(fy_id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let vm_s: String = r.try_get("inventory_valuation_method")?;
    let method: InventoryValuationMethod = serde_json::from_value(serde_json::Value::String(vm_s))?;
    Ok(Some(hesabix_core::entities::FiscalYear {
        title: r.try_get("title")?,
        start_date: r.try_get("start_date")?,
        end_date: r.try_get("end_date")?,
        is_closed: r.try_get("is_closed")?,
        inventory_valuation_method: method,
    }))
}

/// Fetches a warehouse by ID inside the active business.
pub async fn warehouse_exists(tx: &mut TenantTx<'_>, wh_id: WarehouseId) -> Result<bool, DbError> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM warehouses WHERE business_id = $1 AND id = $2")
            .bind(tx.business_id().as_uuid())
            .bind(wh_id.as_uuid())
            .fetch_one(tx.conn())
            .await?;
    Ok(count > 0)
}

/// Helper converting a `Serialize` enum variant into its snake_case string representation.
fn enum_to_snake<T: serde::Serialize>(val: &T) -> Result<String, DbError> {
    match serde_json::to_value(val)? {
        serde_json::Value::String(s) => Ok(s),
        other => Err(DbError::InvalidQuery(format!(
            "expected string enum, got {other}"
        ))),
    }
}

/// Lists non-deleted businesses owned by `user_id`.
///
/// Note: `business_permissions` enforces `FORCE ROW LEVEL SECURITY` scoped to
/// `app.current_business_id`, so this cross-tenant directory lists owned businesses cleanly.
pub async fn list_user_businesses(
    pool: &PgPool,
    user_id: UserId,
) -> Result<Vec<BusinessDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, business_type, business_field, default_currency_id,
                inventory_negative_policy, created_at
         FROM businesses
         WHERE owner_id = $1 AND deleted_at IS NULL
         ORDER BY created_at DESC",
    )
    .bind(user_id.as_uuid())
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let id = BusinessId::from_uuid(r.try_get("id")?);
        let default_currency_id = CurrencyId::from_uuid(r.try_get("default_currency_id")?);
        let bt_s: String = r.try_get("business_type")?;
        let bf_s: String = r.try_get("business_field")?;
        let np_s: String = r.try_get("inventory_negative_policy")?;
        let mut tx = TenantTx::begin(pool, id).await?;
        let sec_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM business_currencies WHERE business_id = $1 AND currency_id <> $2",
        )
        .bind(id.as_uuid())
        .bind(default_currency_id.as_uuid())
        .fetch_one(tx.conn())
        .await?;
        tx.commit().await?;
        out.push(BusinessDto {
            id,
            name: r.try_get("name")?,
            business_type: serde_json::from_value(serde_json::Value::String(bt_s))?,
            business_field: serde_json::from_value(serde_json::Value::String(bf_s))?,
            default_currency_id,
            is_multi_currency: sec_count > 0,
            inventory_negative_policy: serde_json::from_value(serde_json::Value::String(np_s))?,
            created_at: r.try_get("created_at")?,
        });
    }
    Ok(out)
}

/// Looks up a currency domain entity by UUIDv7.
pub async fn find_currency_by_id(
    pool: &PgPool,
    currency_id: CurrencyId,
) -> Result<Option<hesabix_core::entities::Currency>, DbError> {
    let row = sqlx::query(
        "SELECT id, code, title, symbol, decimal_places, round_monetary_amounts, rounding_strategy
         FROM currencies WHERE id = $1",
    )
    .bind(currency_id.as_uuid())
    .fetch_optional(pool)
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let dp: i16 = r.try_get("decimal_places")?;
    let rs: String = r.try_get("rounding_strategy")?;
    Ok(Some(hesabix_core::entities::Currency {
        id: CurrencyId::from_uuid(r.try_get("id")?),
        code: r.try_get("code")?,
        title: r.try_get("title")?,
        symbol: r.try_get("symbol")?,
        decimal_places: u32::try_from(dp.max(0)).unwrap_or(2),
        round_monetary_amounts: r.try_get("round_monetary_amounts")?,
        rounding_strategy: if rs == "half_even" {
            CurrencyRounding::HalfEven
        } else {
            CurrencyRounding::HalfAwayFromZero
        },
    }))
}

/// Lists fiscal years in the active business.
pub async fn list_fiscal_years(tx: &mut TenantTx<'_>) -> Result<Vec<FiscalYearDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, business_id, title, start_date, end_date, is_closed, inventory_valuation_method
         FROM fiscal_years WHERE business_id = $1 ORDER BY start_date DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let vm_s: String = r.try_get("inventory_valuation_method")?;
        out.push(FiscalYearDto {
            id: FiscalYearId::from_uuid(r.try_get("id")?),
            business_id: BusinessId::from_uuid(r.try_get("business_id")?),
            title: r.try_get("title")?,
            start_date: r.try_get("start_date")?,
            end_date: r.try_get("end_date")?,
            is_closed: r.try_get("is_closed")?,
            inventory_valuation_method: serde_json::from_value(serde_json::Value::String(vm_s))?,
        });
    }
    Ok(out)
}

/// Lists warehouses in the active business.
pub async fn list_warehouses(tx: &mut TenantTx<'_>) -> Result<Vec<WarehouseDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, name, is_active, version
         FROM warehouses WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(WarehouseDto {
            id: WarehouseId::from_uuid(r.try_get("id")?),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            is_active: r.try_get("is_active")?,
            version: r.try_get("version")?,
        });
    }
    Ok(out)
}

/// Lists documents in the active business, optionally filtering by canonical OR provisional code.
pub async fn list_documents(
    tx: &mut TenantTx<'_>,
    code_filter: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<DocumentSummaryDto>, DbError> {
    let trimmed = code_filter.map(str::trim).filter(|s| !s.is_empty());
    let rows = sqlx::query(
        "SELECT d.id, d.fiscal_year_id, d.currency_id, d.code, d.provisional_code,
                d.document_date, d.document_type, d.status, d.description,
                COALESCE(SUM(dl.debit_base), 0) AS total_debit_base
         FROM documents d
         LEFT JOIN document_lines dl ON dl.business_id = d.business_id AND dl.document_id = d.id
         WHERE d.business_id = $1
           AND ($2::text IS NULL
                OR d.code = $2
                OR d.provisional_code = $2
                OR EXISTS (
                    SELECT 1 FROM document_code_mappings m
                    WHERE m.business_id = d.business_id
                      AND m.document_id = d.id
                      AND (m.provisional_code = $2 OR m.canonical_code = $2)
                ))
         GROUP BY d.id
         ORDER BY d.document_date DESC, d.created_at DESC
         LIMIT $3 OFFSET $4",
    )
    .bind(tx.business_id().as_uuid())
    .bind(trimmed)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let dt_s: String = r.try_get("document_type")?;
        let st_s: String = r.try_get("status")?;
        let total_dr: Decimal = r.try_get("total_debit_base")?;
        out.push(DocumentSummaryDto {
            id: DocumentId::from_uuid(r.try_get("id")?),
            fiscal_year_id: FiscalYearId::from_uuid(r.try_get("fiscal_year_id")?),
            currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
            code: r.try_get("code")?,
            provisional_code: r.try_get("provisional_code")?,
            document_date: r.try_get("document_date")?,
            document_type: serde_json::from_value::<DocumentType>(serde_json::Value::String(dt_s))?,
            status: serde_json::from_value::<DocumentStatus>(serde_json::Value::String(st_s))?,
            description: r.try_get("description")?,
            total_debit_base: BaseMoney::from_decimal(total_dr),
        });
    }
    Ok(out)
}

/// Computes chronological account ledger rows with exact `Decimal` running balances.
pub async fn account_ledger(
    tx: &mut TenantTx<'_>,
    account_id: AccountId,
    limit: i64,
    offset: i64,
) -> Result<Vec<AccountLedgerRowDto>, DbError> {
    let rows = sqlx::query(
        "SELECT d.id AS document_id, d.code AS document_code, d.document_date,
                COALESCE(dl.description, d.description) AS description,
                dl.debit_base, dl.credit_base
         FROM document_lines dl
         JOIN documents d ON d.business_id = dl.business_id AND d.id = dl.document_id
         WHERE dl.business_id = $1 AND dl.account_id = $2 AND d.status = 'posted'
         ORDER BY d.document_date ASC, d.created_at ASC, dl.id ASC
         LIMIT $3 OFFSET $4",
    )
    .bind(tx.business_id().as_uuid())
    .bind(account_id.as_uuid())
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(tx.conn())
    .await?;
    let mut running = Decimal::ZERO;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let dr: Decimal = r.try_get("debit_base")?;
        let cr: Decimal = r.try_get("credit_base")?;
        running += dr - cr;
        out.push(AccountLedgerRowDto {
            document_id: DocumentId::from_uuid(r.try_get("document_id")?),
            document_code: r.try_get("document_code")?,
            document_date: r.try_get("document_date")?,
            description: r.try_get("description")?,
            debit_base: BaseMoney::from_decimal(dr),
            credit_base: BaseMoney::from_decimal(cr),
            running_balance_base: BaseMoney::from_decimal(running),
        });
    }
    Ok(out)
}

/// Lists product/service categories inside a tenant transaction.
pub async fn list_categories(tx: &mut TenantTx<'_>) -> Result<Vec<CategoryDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, parent_id, name FROM categories WHERE business_id = $1 ORDER BY name ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let parent: Option<Uuid> = r.try_get("parent_id")?;
        out.push(CategoryDto {
            id: CategoryId::from_uuid(r.try_get("id")?),
            parent_id: parent.map(CategoryId::from_uuid),
            name: r.try_get("name")?,
        });
    }
    Ok(out)
}

/// Creates a product/service category inside a tenant transaction.
pub async fn create_category(
    tx: &mut TenantTx<'_>,
    dto: &CategoryDto,
) -> Result<CategoryDto, DbError> {
    sqlx::query(
        "INSERT INTO categories (id, business_id, parent_id, name) VALUES ($1, $2, $3, $4)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.parent_id.map(|p| p.as_uuid()))
    .bind(dto.name.trim())
    .execute(tx.conn())
    .await?;
    Ok(dto.clone())
}

/// Lists person groups inside a tenant transaction.
pub async fn list_person_groups(tx: &mut TenantTx<'_>) -> Result<Vec<PersonGroupDto>, DbError> {
    let rows =
        sqlx::query("SELECT id, name FROM person_groups WHERE business_id = $1 ORDER BY name ASC")
            .bind(tx.business_id().as_uuid())
            .fetch_all(tx.conn())
            .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(PersonGroupDto {
            id: PersonGroupId::from_uuid(r.try_get("id")?),
            name: r.try_get("name")?,
        });
    }
    Ok(out)
}

/// Creates a person group inside a tenant transaction.
pub async fn create_person_group(
    tx: &mut TenantTx<'_>,
    dto: &PersonGroupDto,
) -> Result<PersonGroupDto, DbError> {
    sqlx::query("INSERT INTO person_groups (id, business_id, name) VALUES ($1, $2, $3)")
        .bind(dto.id.as_uuid())
        .bind(tx.business_id().as_uuid())
        .bind(dto.name.trim())
        .execute(tx.conn())
        .await?;
    Ok(dto.clone())
}

/// Lists bank accounts inside a tenant transaction.
pub async fn list_bank_accounts(tx: &mut TenantTx<'_>) -> Result<Vec<BankAccountDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, currency_id, code, name, account_number, sheba_number, card_number, is_active
         FROM bank_accounts WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(BankAccountDto {
            id: BankAccountId::from_uuid(r.try_get("id")?),
            currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            account_number: r.try_get("account_number")?,
            sheba_number: r.try_get("sheba_number")?,
            card_number: r.try_get("card_number")?,
            is_active: r.try_get("is_active")?,
        });
    }
    Ok(out)
}

/// Creates a bank account inside a tenant transaction.
pub async fn create_bank_account(
    tx: &mut TenantTx<'_>,
    dto: &BankAccountDto,
) -> Result<BankAccountDto, DbError> {
    sqlx::query(
        "INSERT INTO bank_accounts (id, business_id, currency_id, code, name, account_number, sheba_number, card_number, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.currency_id.as_uuid())
    .bind(dto.code.trim())
    .bind(dto.name.trim())
    .bind(dto.account_number.as_deref())
    .bind(dto.sheba_number.as_deref())
    .bind(dto.card_number.as_deref())
    .bind(dto.is_active)
    .execute(tx.conn())
    .await?;
    Ok(dto.clone())
}

/// Lists cash registers inside a tenant transaction.
pub async fn list_cash_registers(tx: &mut TenantTx<'_>) -> Result<Vec<CashRegisterDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, currency_id, code, name, is_active FROM cash_registers WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(CashRegisterDto {
            id: CashRegisterId::from_uuid(r.try_get("id")?),
            currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            is_active: r.try_get("is_active")?,
        });
    }
    Ok(out)
}

/// Creates a cash register inside a tenant transaction.
pub async fn create_cash_register(
    tx: &mut TenantTx<'_>,
    dto: &CashRegisterDto,
) -> Result<CashRegisterDto, DbError> {
    sqlx::query(
        "INSERT INTO cash_registers (id, business_id, currency_id, code, name, is_active) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.currency_id.as_uuid())
    .bind(dto.code.trim())
    .bind(dto.name.trim())
    .bind(dto.is_active)
    .execute(tx.conn())
    .await?;
    Ok(dto.clone())
}

/// Lists petty cash funds inside a tenant transaction.
pub async fn list_petty_cash(tx: &mut TenantTx<'_>) -> Result<Vec<PettyCashDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, currency_id, code, name, is_active FROM petty_cash WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(PettyCashDto {
            id: PettyCashId::from_uuid(r.try_get("id")?),
            currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            is_active: r.try_get("is_active")?,
        });
    }
    Ok(out)
}

/// Creates a petty cash fund inside a tenant transaction.
pub async fn create_petty_cash(
    tx: &mut TenantTx<'_>,
    dto: &PettyCashDto,
) -> Result<PettyCashDto, DbError> {
    sqlx::query(
        "INSERT INTO petty_cash (id, business_id, currency_id, code, name, is_active) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.currency_id.as_uuid())
    .bind(dto.code.trim())
    .bind(dto.name.trim())
    .bind(dto.is_active)
    .execute(tx.conn())
    .await?;
    Ok(dto.clone())
}

/// Lists Sayad checks inside a tenant transaction.
pub async fn list_checks(tx: &mut TenantTx<'_>) -> Result<Vec<CheckDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, direction, check_number, sayad_code, person_id, bank_account_id, issue_date, due_date, amount, status
         FROM checks WHERE business_id = $1 ORDER BY due_date ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let dir_s: String = r.try_get("direction")?;
        let st_s: String = r.try_get("status")?;
        let amt: Decimal = r.try_get("amount")?;
        let pid: Option<Uuid> = r.try_get("person_id")?;
        let bid: Option<Uuid> = r.try_get("bank_account_id")?;
        out.push(CheckDto {
            id: CheckId::from_uuid(r.try_get("id")?),
            direction: serde_json::from_value::<CheckDirection>(serde_json::Value::String(dir_s))?,
            check_number: r.try_get("check_number")?,
            sayad_code: r.try_get("sayad_code")?,
            person_id: pid.map(PersonId::from_uuid),
            bank_account_id: bid.map(BankAccountId::from_uuid),
            issue_date: r.try_get("issue_date")?,
            due_date: r.try_get("due_date")?,
            amount: Money::from_decimal(amt),
            status: serde_json::from_value::<CheckStatus>(serde_json::Value::String(st_s))?,
        });
    }
    Ok(out)
}

/// Creates a Sayad check inside a tenant transaction.
pub async fn create_check(tx: &mut TenantTx<'_>, dto: &CheckDto) -> Result<CheckDto, DbError> {
    let dir_s = serde_json::to_value(dto.direction)?
        .as_str()
        .unwrap_or("receivable")
        .to_owned();
    let st_s = serde_json::to_value(dto.status)?
        .as_str()
        .unwrap_or("in_hand")
        .to_owned();
    sqlx::query(
        "INSERT INTO checks (id, business_id, direction, check_number, sayad_code, person_id, bank_account_id, issue_date, due_date, amount, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dir_s)
    .bind(dto.check_number.trim())
    .bind(dto.sayad_code.as_deref())
    .bind(dto.person_id.map(|p| p.as_uuid()))
    .bind(dto.bank_account_id.map(|b| b.as_uuid()))
    .bind(dto.issue_date)
    .bind(dto.due_date)
    .bind(dto.amount.value())
    .bind(st_s)
    .execute(tx.conn())
    .await?;
    Ok(dto.clone())
}

/// Updates a Sayad check status inside a tenant transaction.
pub async fn update_check_status(
    tx: &mut TenantTx<'_>,
    check_id: CheckId,
    status: CheckStatus,
) -> Result<bool, DbError> {
    let st_s = serde_json::to_value(status)?
        .as_str()
        .unwrap_or("in_hand")
        .to_owned();
    let res = sqlx::query(
        "UPDATE checks SET status = $3, updated_at = NOW() WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(check_id.as_uuid())
    .bind(st_s)
    .execute(tx.conn())
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Lists warehouse documents inside a tenant transaction.
pub async fn list_warehouse_documents(
    tx: &mut TenantTx<'_>,
    limit: i64,
) -> Result<Vec<WarehouseDocDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, fiscal_year_id, code, provisional_code, document_date, doc_type, status, warehouse_id_from, warehouse_id_to
         FROM warehouse_documents WHERE business_id = $1 ORDER BY document_date DESC, created_at DESC LIMIT $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(limit.clamp(1, 200))
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let doc_id: Uuid = r.try_get("id")?;
        let dt_s: String = r.try_get("doc_type")?;
        let st_s: String = r.try_get("status")?;
        let wf: Option<Uuid> = r.try_get("warehouse_id_from")?;
        let wt: Option<Uuid> = r.try_get("warehouse_id_to")?;
        let line_rows = sqlx::query(
            "SELECT product_id, quantity, unit_cost_base FROM warehouse_document_lines WHERE business_id = $1 AND warehouse_document_id = $2",
        )
        .bind(tx.business_id().as_uuid())
        .bind(doc_id)
        .fetch_all(tx.conn())
        .await?;
        let mut lines = Vec::with_capacity(line_rows.len());
        for lr in line_rows {
            let qty: Decimal = lr.try_get("quantity")?;
            let cost: Option<Decimal> = lr.try_get("unit_cost_base")?;
            lines.push(WarehouseDocLineDto {
                product_id: ProductId::from_uuid(lr.try_get("product_id")?),
                quantity: Quantity::from_decimal(qty),
                unit_cost_base: cost.map(BaseMoney::from_decimal),
            });
        }
        out.push(WarehouseDocDto {
            id: WarehouseDocumentId::from_uuid(doc_id),
            fiscal_year_id: FiscalYearId::from_uuid(r.try_get("fiscal_year_id")?),
            code: Some(r.try_get("code")?),
            provisional_code: r.try_get("provisional_code")?,
            document_date: r.try_get("document_date")?,
            doc_type: serde_json::from_value::<WarehouseDocType>(serde_json::Value::String(dt_s))?,
            status: serde_json::from_value::<WarehouseDocStatus>(serde_json::Value::String(st_s))?,
            warehouse_id_from: wf.map(WarehouseId::from_uuid),
            warehouse_id_to: wt.map(WarehouseId::from_uuid),
            lines,
        });
    }
    Ok(out)
}

/// Creates a warehouse document and lines inside a tenant transaction.
pub async fn create_warehouse_document(
    tx: &mut TenantTx<'_>,
    user_id: UserId,
    dto: &WarehouseDocDto,
) -> Result<WarehouseDocDto, DbError> {
    let dt_s = serde_json::to_value(dto.doc_type)?
        .as_str()
        .unwrap_or("receipt")
        .to_owned();
    let st_s = serde_json::to_value(dto.status)?
        .as_str()
        .unwrap_or("posted")
        .to_owned();
    let code = allocate_next_code(tx, "warehouse_doc", dto.document_date).await?;
    sqlx::query(
        "INSERT INTO warehouse_documents (id, business_id, fiscal_year_id, code, provisional_code, document_date, status, doc_type, warehouse_id_from, warehouse_id_to, created_by_user_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.fiscal_year_id.as_uuid())
    .bind(&code)
    .bind(dto.provisional_code.as_deref())
    .bind(dto.document_date)
    .bind(st_s)
    .bind(dt_s)
    .bind(dto.warehouse_id_from.map(|w| w.as_uuid()))
    .bind(dto.warehouse_id_to.map(|w| w.as_uuid()))
    .bind(user_id.as_uuid())
    .execute(tx.conn())
    .await?;
    for l in &dto.lines {
        sqlx::query(
            "INSERT INTO warehouse_document_lines (id, business_id, warehouse_document_id, product_id, quantity, unit_cost_base)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(Uuid::now_v7())
        .bind(tx.business_id().as_uuid())
        .bind(dto.id.as_uuid())
        .bind(l.product_id.as_uuid())
        .bind(l.quantity.value())
        .bind(l.unit_cost_base.map(|c| c.value()))
        .execute(tx.conn())
        .await?;
    }
    let mut created = dto.clone();
    created.code = Some(code);
    Ok(created)
}

/// Computes Profit & Loss report from posted `document_lines` using exact `Decimal`.
pub async fn pnl_report(tx: &mut TenantTx<'_>) -> Result<PnlReportDto, DbError> {
    let row = sqlx::query(
        "SELECT
            COALESCE(SUM(CASE WHEN a.account_type = 'revenue' THEN dl.credit_base - dl.debit_base ELSE 0 END), 0) AS revenue_base,
            COALESCE(SUM(CASE WHEN a.account_type = 'expense' THEN dl.debit_base - dl.credit_base ELSE 0 END), 0) AS expenses_base
         FROM document_lines dl
         JOIN documents d ON d.business_id = dl.business_id AND d.id = dl.document_id
         JOIN accounts a ON a.business_id = dl.business_id AND a.id = dl.account_id
         WHERE dl.business_id = $1 AND d.status = 'posted'",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_one(tx.conn())
    .await?;
    let rev: Decimal = row.try_get("revenue_base")?;
    let exp: Decimal = row.try_get("expenses_base")?;
    Ok(PnlReportDto {
        revenue_base: BaseMoney::from_decimal(rev),
        expenses_base: BaseMoney::from_decimal(exp),
        net_profit_base: BaseMoney::from_decimal(rev - exp),
    })
}

/// Computes Balance Sheet summary report from posted `document_lines` using exact `Decimal`.
pub async fn balance_sheet_report(tx: &mut TenantTx<'_>) -> Result<BalanceSheetReportDto, DbError> {
    let row = sqlx::query(
        "SELECT
            COALESCE(SUM(CASE WHEN a.account_type = 'asset' THEN dl.debit_base - dl.credit_base ELSE 0 END), 0) AS assets_base,
            COALESCE(SUM(CASE WHEN a.account_type = 'liability' THEN dl.credit_base - dl.debit_base ELSE 0 END), 0) AS liabilities_base,
            COALESCE(SUM(CASE WHEN a.account_type = 'equity' THEN dl.credit_base - dl.debit_base ELSE 0 END), 0) AS equity_base,
            COALESCE(SUM(CASE WHEN a.account_type = 'revenue' THEN dl.credit_base - dl.debit_base ELSE 0 END), 0) -
            COALESCE(SUM(CASE WHEN a.account_type = 'expense' THEN dl.debit_base - dl.credit_base ELSE 0 END), 0) AS net_profit_base
         FROM document_lines dl
         JOIN documents d ON d.business_id = dl.business_id AND d.id = dl.document_id
         JOIN accounts a ON a.business_id = dl.business_id AND a.id = dl.account_id
         WHERE dl.business_id = $1 AND d.status = 'posted'",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_one(tx.conn())
    .await?;
    let assets: Decimal = row.try_get("assets_base")?;
    let liab: Decimal = row.try_get("liabilities_base")?;
    let eq: Decimal = row.try_get("equity_base")?;
    let np: Decimal = row.try_get("net_profit_base")?;
    Ok(BalanceSheetReportDto {
        assets_base: BaseMoney::from_decimal(assets),
        liabilities_base: BaseMoney::from_decimal(liab),
        equity_base: BaseMoney::from_decimal(eq + np),
    })
}

fn map_delete_err(entity: &str, err: sqlx::Error) -> DbError {
    if DbError::is_fk_violation(&err) {
        DbError::Conflict(format!("{entity} is referenced by existing records"))
    } else {
        DbError::Sqlx(err)
    }
}

fn map_write_err(entity: &str, err: sqlx::Error) -> DbError {
    if DbError::is_unique_violation(&err) {
        DbError::Conflict(format!("{entity} unique constraint conflict"))
    } else if DbError::is_fk_violation(&err) {
        DbError::Conflict(format!("{entity} references missing record"))
    } else {
        DbError::Sqlx(err)
    }
}

/// Persists structured metadata (`taxable_base`, `output_vat_base`, `input_vat_base`) on a document.
pub async fn update_document_extra_info(
    tx: &mut TenantTx<'_>,
    doc_id: DocumentId,
    extra_info: &serde_json::Value,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE documents SET extra_info = $3, updated_at = NOW() WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(doc_id.as_uuid())
    .bind(extra_info)
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Fetches a single Chart of Accounts entry inside a tenant transaction.
pub async fn get_account(
    tx: &mut TenantTx<'_>,
    id: AccountId,
) -> Result<Option<AccountDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, parent_id, code, name, account_type, version FROM accounts WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let parent_id: Option<Uuid> = r.try_get("parent_id")?;
    let at_s: String = r.try_get("account_type")?;
    Ok(Some(AccountDto {
        id: AccountId::from_uuid(r.try_get("id")?),
        parent_id: parent_id.map(AccountId::from_uuid),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        account_type: serde_json::from_value(serde_json::Value::String(at_s))?,
        version: r.try_get("version")?,
    }))
}

/// Updates an existing account inside a tenant transaction.
pub async fn update_account(
    tx: &mut TenantTx<'_>,
    id: AccountId,
    parent_id: Option<AccountId>,
    code: &str,
    name: &str,
    account_type: AccountType,
    hlc: Hlc,
) -> Result<Option<AccountDto>, DbError> {
    let at_s = enum_to_snake(&account_type)?;
    let row = sqlx::query(
        "UPDATE accounts SET parent_id = $3, code = $4, name = $5, account_type = $6,
         version = version + 1, hlc_ms = $7, hlc_logical = $8, hlc_node = $9, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING id, parent_id, code, name, account_type, version",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(parent_id.map(|p| p.as_uuid()))
    .bind(code.trim())
    .bind(name.trim())
    .bind(at_s)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("account", e))?;
    let Some(r) = row else { return Ok(None) };
    let parent_id: Option<Uuid> = r.try_get("parent_id")?;
    let at_out: String = r.try_get("account_type")?;
    let version: i64 = r.try_get("version")?;
    let dto = AccountDto {
        id: AccountId::from_uuid(r.try_get("id")?),
        parent_id: parent_id.map(AccountId::from_uuid),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        account_type: serde_json::from_value(serde_json::Value::String(at_out))?,
        version,
    };
    let payload = serde_json::to_value(&dto)?;
    append_event(
        tx,
        "account",
        dto.id.as_uuid(),
        SyncOpKind::UpdateFields,
        version,
        hlc,
        &payload,
    )
    .await?;
    Ok(Some(dto))
}

/// Deletes an account if unreferenced by journal lines or child accounts.
pub async fn delete_account(tx: &mut TenantTx<'_>, id: AccountId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM accounts WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("account", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a single person record inside a tenant transaction.
pub async fn get_person(tx: &mut TenantTx<'_>, id: PersonId) -> Result<Option<PersonDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, person_group_id, code, alias_name, person_types, phone, email, address, national_id, version
         FROM persons WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let pg_id: Option<Uuid> = r.try_get("person_group_id")?;
    let raw_types: Vec<String> = r.try_get("person_types")?;
    let mut person_types = Vec::with_capacity(raw_types.len());
    for t in raw_types {
        person_types.push(serde_json::from_value(serde_json::Value::String(t))?);
    }
    Ok(Some(PersonDto {
        id: PersonId::from_uuid(r.try_get("id")?),
        person_group_id: pg_id.map(PersonGroupId::from_uuid),
        code: r.try_get("code")?,
        alias_name: r.try_get("alias_name")?,
        person_types,
        phone: r.try_get("phone")?,
        email: r.try_get("email")?,
        address: r.try_get("address")?,
        national_id: r.try_get("national_id")?,
        version: r.try_get("version")?,
    }))
}

/// Updates a person record inside a tenant transaction.
pub async fn update_person(
    tx: &mut TenantTx<'_>,
    dto: &PersonDto,
    hlc: Hlc,
) -> Result<Option<PersonDto>, DbError> {
    let mut types_str = Vec::with_capacity(dto.person_types.len());
    for t in &dto.person_types {
        types_str.push(enum_to_snake(t)?);
    }
    let row = sqlx::query(
        "UPDATE persons SET person_group_id = $3, code = $4, alias_name = $5, person_types = $6,
         phone = $7, email = $8, address = $9, national_id = $10, version = version + 1,
         hlc_ms = $11, hlc_logical = $12, hlc_node = $13, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING version",
    )
    .bind(tx.business_id().as_uuid())
    .bind(dto.id.as_uuid())
    .bind(dto.person_group_id.map(|g| g.as_uuid()))
    .bind(dto.code.trim())
    .bind(dto.alias_name.trim())
    .bind(&types_str)
    .bind(dto.phone.as_deref())
    .bind(dto.email.as_deref())
    .bind(dto.address.as_deref())
    .bind(dto.national_id.as_deref())
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("person", e))?;
    let Some(r) = row else { return Ok(None) };
    let mut updated = dto.clone();
    updated.version = r.try_get("version")?;
    let payload = serde_json::to_value(&updated)?;
    append_event(
        tx,
        "person",
        updated.id.as_uuid(),
        SyncOpKind::UpdateFields,
        updated.version,
        hlc,
        &payload,
    )
    .await?;
    Ok(Some(updated))
}

/// Deletes a person record inside a tenant transaction.
pub async fn delete_person(tx: &mut TenantTx<'_>, id: PersonId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM persons WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("person", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a single product/service record inside a tenant transaction.
pub async fn get_product(
    tx: &mut TenantTx<'_>,
    id: ProductId,
) -> Result<Option<ProductDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, category_id, code, name, item_type, sale_price, purchase_price, barcode, unit, version
         FROM products WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let cat: Option<Uuid> = r.try_get("category_id")?;
    let it_s: String = r.try_get("item_type")?;
    let sale: Decimal = r.try_get("sale_price")?;
    let buy: Decimal = r.try_get("purchase_price")?;
    Ok(Some(ProductDto {
        id: ProductId::from_uuid(r.try_get("id")?),
        category_id: cat.map(CategoryId::from_uuid),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        item_type: serde_json::from_value(serde_json::Value::String(it_s))?,
        sale_price: Money::from_decimal(sale),
        purchase_price: Money::from_decimal(buy),
        barcode: r.try_get("barcode")?,
        unit: r.try_get("unit")?,
        version: r.try_get("version")?,
    }))
}

/// Updates a product/service record inside a tenant transaction.
pub async fn update_product(
    tx: &mut TenantTx<'_>,
    dto: &ProductDto,
    hlc: Hlc,
) -> Result<Option<ProductDto>, DbError> {
    let it_s = enum_to_snake(&dto.item_type)?;
    let row = sqlx::query(
        "UPDATE products SET category_id = $3, code = $4, name = $5, item_type = $6,
         sale_price = $7, purchase_price = $8, barcode = $9, unit = $10, version = version + 1,
         hlc_ms = $11, hlc_logical = $12, hlc_node = $13, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING version",
    )
    .bind(tx.business_id().as_uuid())
    .bind(dto.id.as_uuid())
    .bind(dto.category_id.map(|c| c.as_uuid()))
    .bind(dto.code.trim())
    .bind(dto.name.trim())
    .bind(it_s)
    .bind(dto.sale_price.value())
    .bind(dto.purchase_price.value())
    .bind(dto.barcode.as_deref())
    .bind(dto.unit.trim())
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("product", e))?;
    let Some(r) = row else { return Ok(None) };
    let mut updated = dto.clone();
    updated.version = r.try_get("version")?;
    let payload = serde_json::to_value(&updated)?;
    append_event(
        tx,
        "product",
        updated.id.as_uuid(),
        SyncOpKind::UpdateFields,
        updated.version,
        hlc,
        &payload,
    )
    .await?;
    Ok(Some(updated))
}

/// Deletes a product/service record inside a tenant transaction.
pub async fn delete_product(tx: &mut TenantTx<'_>, id: ProductId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM products WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("product", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a single warehouse record.
pub async fn get_warehouse(
    tx: &mut TenantTx<'_>,
    id: WarehouseId,
) -> Result<Option<WarehouseDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, code, name, is_active, version FROM warehouses WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(WarehouseDto {
        id: WarehouseId::from_uuid(r.try_get("id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
        version: r.try_get("version")?,
    }))
}

/// Updates a warehouse record.
pub async fn update_warehouse(
    tx: &mut TenantTx<'_>,
    id: WarehouseId,
    code: &str,
    name: &str,
    is_active: bool,
    hlc: Hlc,
) -> Result<Option<WarehouseDto>, DbError> {
    let row = sqlx::query(
        "UPDATE warehouses SET code = $3, name = $4, is_active = $5, version = version + 1,
         hlc_ms = $6, hlc_logical = $7, hlc_node = $8, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING version",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(is_active)
    .bind(i64::try_from(hlc.physical_ms).unwrap_or(0))
    .bind(i32::from(hlc.logical))
    .bind(i64::from_ne_bytes(hlc.node_id.to_ne_bytes()))
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("warehouse", e))?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(WarehouseDto {
        id,
        code: code.trim().to_owned(),
        name: name.trim().to_owned(),
        is_active,
        version: r.try_get("version")?,
    }))
}

/// Deletes a warehouse if unreferenced.
pub async fn delete_warehouse(tx: &mut TenantTx<'_>, id: WarehouseId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM warehouses WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("warehouse", e))?;
    Ok(res.rows_affected() > 0)
}

/// Updates a product category.
pub async fn update_category(
    tx: &mut TenantTx<'_>,
    id: CategoryId,
    parent_id: Option<CategoryId>,
    name: &str,
) -> Result<Option<CategoryDto>, DbError> {
    let row = sqlx::query(
        "UPDATE categories SET parent_id = $3, name = $4 WHERE business_id = $1 AND id = $2
         RETURNING id, parent_id, name",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(parent_id.map(|p| p.as_uuid()))
    .bind(name.trim())
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("category", e))?;
    let Some(r) = row else { return Ok(None) };
    let pid: Option<Uuid> = r.try_get("parent_id")?;
    Ok(Some(CategoryDto {
        id: CategoryId::from_uuid(r.try_get("id")?),
        parent_id: pid.map(CategoryId::from_uuid),
        name: r.try_get("name")?,
    }))
}

/// Deletes a product category.
pub async fn delete_category(tx: &mut TenantTx<'_>, id: CategoryId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM categories WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("category", e))?;
    Ok(res.rows_affected() > 0)
}

/// Updates a person group.
pub async fn update_person_group(
    tx: &mut TenantTx<'_>,
    id: PersonGroupId,
    name: &str,
) -> Result<Option<PersonGroupDto>, DbError> {
    let row = sqlx::query(
        "UPDATE person_groups SET name = $3 WHERE business_id = $1 AND id = $2 RETURNING id, name",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(name.trim())
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("person_group", e))?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(PersonGroupDto {
        id: PersonGroupId::from_uuid(r.try_get("id")?),
        name: r.try_get("name")?,
    }))
}

/// Deletes a person group.
pub async fn delete_person_group(
    tx: &mut TenantTx<'_>,
    id: PersonGroupId,
) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM person_groups WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("person_group", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a single bank account.
pub async fn get_bank_account(
    tx: &mut TenantTx<'_>,
    id: BankAccountId,
) -> Result<Option<BankAccountDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, currency_id, code, name, account_number, sheba_number, card_number, is_active
         FROM bank_accounts WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(BankAccountDto {
        id: BankAccountId::from_uuid(r.try_get("id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        account_number: r.try_get("account_number")?,
        sheba_number: r.try_get("sheba_number")?,
        card_number: r.try_get("card_number")?,
        is_active: r.try_get("is_active")?,
    }))
}

/// Updates a bank account.
#[allow(clippy::too_many_arguments)]
pub async fn update_bank_account(
    tx: &mut TenantTx<'_>,
    id: BankAccountId,
    code: &str,
    name: &str,
    account_number: Option<&str>,
    sheba_number: Option<&str>,
    card_number: Option<&str>,
    is_active: bool,
) -> Result<Option<BankAccountDto>, DbError> {
    let row = sqlx::query(
        "UPDATE bank_accounts SET code = $3, name = $4, account_number = $5, sheba_number = $6,
         card_number = $7, is_active = $8, version = version + 1, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING id, currency_id, code, name, account_number, sheba_number, card_number, is_active",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(account_number)
    .bind(sheba_number)
    .bind(card_number)
    .bind(is_active)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("bank_account", e))?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(BankAccountDto {
        id: BankAccountId::from_uuid(r.try_get("id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        account_number: r.try_get("account_number")?,
        sheba_number: r.try_get("sheba_number")?,
        card_number: r.try_get("card_number")?,
        is_active: r.try_get("is_active")?,
    }))
}

/// Deletes a bank account if unreferenced.
pub async fn delete_bank_account(
    tx: &mut TenantTx<'_>,
    id: BankAccountId,
) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM bank_accounts WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("bank_account", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a single cash register.
pub async fn get_cash_register(
    tx: &mut TenantTx<'_>,
    id: CashRegisterId,
) -> Result<Option<CashRegisterDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, currency_id, code, name, is_active FROM cash_registers WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(CashRegisterDto {
        id: CashRegisterId::from_uuid(r.try_get("id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
    }))
}

/// Updates a cash register.
pub async fn update_cash_register(
    tx: &mut TenantTx<'_>,
    id: CashRegisterId,
    code: &str,
    name: &str,
    is_active: bool,
) -> Result<Option<CashRegisterDto>, DbError> {
    let row = sqlx::query(
        "UPDATE cash_registers SET code = $3, name = $4, is_active = $5, version = version + 1, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING id, currency_id, code, name, is_active",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(is_active)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("cash_register", e))?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(CashRegisterDto {
        id: CashRegisterId::from_uuid(r.try_get("id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
    }))
}

/// Deletes a cash register if unreferenced.
pub async fn delete_cash_register(
    tx: &mut TenantTx<'_>,
    id: CashRegisterId,
) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM cash_registers WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("cash_register", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a single petty cash fund.
pub async fn get_petty_cash(
    tx: &mut TenantTx<'_>,
    id: PettyCashId,
) -> Result<Option<PettyCashDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, currency_id, code, name, is_active FROM petty_cash WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(PettyCashDto {
        id: PettyCashId::from_uuid(r.try_get("id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
    }))
}

/// Updates a petty cash fund.
pub async fn update_petty_cash(
    tx: &mut TenantTx<'_>,
    id: PettyCashId,
    code: &str,
    name: &str,
    is_active: bool,
) -> Result<Option<PettyCashDto>, DbError> {
    let row = sqlx::query(
        "UPDATE petty_cash SET code = $3, name = $4, is_active = $5, version = version + 1, updated_at = NOW()
         WHERE business_id = $1 AND id = $2
         RETURNING id, currency_id, code, name, is_active",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(code.trim())
    .bind(name.trim())
    .bind(is_active)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| map_write_err("petty_cash", e))?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(PettyCashDto {
        id: PettyCashId::from_uuid(r.try_get("id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        code: r.try_get("code")?,
        name: r.try_get("name")?,
        is_active: r.try_get("is_active")?,
    }))
}

/// Deletes a petty cash fund if unreferenced.
pub async fn delete_petty_cash(tx: &mut TenantTx<'_>, id: PettyCashId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM petty_cash WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("petty_cash", e))?;
    Ok(res.rows_affected() > 0)
}

/// Fetches a full accounting document together with all journal lines.
pub async fn get_document_full(
    tx: &mut TenantTx<'_>,
    id: DocumentId,
) -> Result<Option<DocumentDto>, DbError> {
    let row = sqlx::query(
        "SELECT id, fiscal_year_id, currency_id, project_id, code, provisional_code,
                document_date, document_type, status, is_proforma, description
         FROM documents WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let dt_s: String = r.try_get("document_type")?;
    let st_s: String = r.try_get("status")?;
    let proj: Option<Uuid> = r.try_get("project_id")?;

    let line_rows = sqlx::query(
        "SELECT id, account_id, person_id, product_id, bank_account_id, cash_register_id,
                petty_cash_id, check_id, quantity, debit, credit, exchange_rate, debit_base, credit_base, description
         FROM document_lines WHERE business_id = $1 AND document_id = $2 ORDER BY id ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_all(tx.conn())
    .await?;

    let mut lines = Vec::with_capacity(line_rows.len());
    for lr in line_rows {
        let p: Option<Uuid> = lr.try_get("person_id")?;
        let pr: Option<Uuid> = lr.try_get("product_id")?;
        let ba: Option<Uuid> = lr.try_get("bank_account_id")?;
        let cr: Option<Uuid> = lr.try_get("cash_register_id")?;
        let pc: Option<Uuid> = lr.try_get("petty_cash_id")?;
        let ck: Option<Uuid> = lr.try_get("check_id")?;
        let q: Option<Decimal> = lr.try_get("quantity")?;
        lines.push(DocumentLineDto {
            id: DocumentLineId::from_uuid(lr.try_get("id")?),
            account_id: AccountId::from_uuid(lr.try_get("account_id")?),
            person_id: p.map(PersonId::from_uuid),
            product_id: pr.map(ProductId::from_uuid),
            bank_account_id: ba.map(BankAccountId::from_uuid),
            cash_register_id: cr.map(CashRegisterId::from_uuid),
            petty_cash_id: pc.map(PettyCashId::from_uuid),
            check_id: ck.map(CheckId::from_uuid),
            quantity: q.map(Quantity::from_decimal),
            debit: Money::from_decimal(lr.try_get("debit")?),
            credit: Money::from_decimal(lr.try_get("credit")?),
            exchange_rate: ExchangeRate::from_decimal(lr.try_get("exchange_rate")?),
            debit_base: BaseMoney::from_decimal(lr.try_get("debit_base")?),
            credit_base: BaseMoney::from_decimal(lr.try_get("credit_base")?),
            description: lr.try_get("description")?,
        });
    }

    Ok(Some(DocumentDto {
        id: DocumentId::from_uuid(r.try_get("id")?),
        fiscal_year_id: FiscalYearId::from_uuid(r.try_get("fiscal_year_id")?),
        currency_id: CurrencyId::from_uuid(r.try_get("currency_id")?),
        project_id: proj.map(ProjectId::from_uuid),
        code: Some(r.try_get("code")?),
        provisional_code: r.try_get("provisional_code")?,
        document_date: r.try_get("document_date")?,
        document_type: serde_json::from_value(serde_json::Value::String(dt_s))?,
        status: serde_json::from_value(serde_json::Value::String(st_s))?,
        is_proforma: r.try_get("is_proforma")?,
        description: r.try_get("description")?,
        lines,
    }))
}

/// Posts an immutable reversal document with flipped debits/credits and marks the original `reversed`.
pub async fn reverse_document(
    tx: &mut TenantTx<'_>,
    original_id: DocumentId,
    user_id: UserId,
    reversal_date: Option<NaiveDate>,
    reason: Option<&str>,
    hlc: Hlc,
) -> Result<(DocumentId, String, i64), DbError> {
    let orig = get_document_full(tx, original_id)
        .await?
        .ok_or_else(|| DbError::NotFound("document not found".to_owned()))?;
    if orig.status != DocumentStatus::Posted {
        return Err(DbError::Conflict(
            "only posted documents can be reversed".to_owned(),
        ));
    }
    let rev_id = DocumentId::new_v7();
    let rev_lines: Vec<DocumentLine> = orig
        .lines
        .iter()
        .map(|l| DocumentLine {
            id: DocumentLineId::new_v7(),
            account_id: l.account_id,
            person_id: l.person_id,
            product_id: l.product_id,
            bank_account_id: l.bank_account_id,
            cash_register_id: l.cash_register_id,
            petty_cash_id: l.petty_cash_id,
            check_id: l.check_id,
            quantity: l.quantity.map(|q| Quantity::from_decimal(-q.value())),
            debit: l.credit,
            credit: l.debit,
            exchange_rate: l.exchange_rate,
            debit_base: l.credit_base,
            credit_base: l.debit_base,
            description: l.description.clone(),
        })
        .collect();
    let rev_doc = JournalDocument {
        id: rev_id,
        business_id: tx.business_id(),
        fiscal_year_id: orig.fiscal_year_id,
        currency_id: orig.currency_id,
        created_by_user_id: user_id,
        project_id: orig.project_id,
        code: None,
        provisional_code: None,
        document_date: reversal_date.unwrap_or(orig.document_date),
        registered_at: Utc::now(),
        document_type: DocumentType::Reversal,
        status: DocumentStatus::Posted,
        is_proforma: false,
        description: Some(format!(
            "Reversal of {}{}",
            orig.code.unwrap_or_else(|| original_id.to_string()),
            reason.map(|r| format!(": {r}")).unwrap_or_default()
        )),
        lines: rev_lines,
    };
    let (rev_code, seq) = insert_posted_document(tx, &rev_doc, hlc).await?;
    sqlx::query(
        "UPDATE documents SET status = 'reversed', version = version + 1, updated_at = NOW()
         WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(original_id.as_uuid())
    .execute(tx.conn())
    .await?;
    Ok((rev_id, rev_code, seq))
}

/// Fetches the tenant's negative inventory policy and active fiscal year valuation method.
pub async fn get_inventory_policy_and_method(
    tx: &mut TenantTx<'_>,
) -> Result<(InventoryNegativePolicy, InventoryValuationMethod), DbError> {
    let pol_s: String =
        sqlx::query_scalar("SELECT inventory_negative_policy FROM businesses WHERE id = $1")
            .bind(tx.business_id().as_uuid())
            .fetch_one(tx.conn())
            .await?;
    let neg_policy: InventoryNegativePolicy =
        serde_json::from_value(serde_json::Value::String(pol_s))?;
    let method_opt: Option<String> = sqlx::query_scalar(
        "SELECT inventory_valuation_method FROM fiscal_years
         WHERE business_id = $1 ORDER BY is_closed ASC, end_date DESC LIMIT 1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let method = match method_opt {
        Some(m) => serde_json::from_value(serde_json::Value::String(m))?,
        None => InventoryValuationMethod::Fifo,
    };
    Ok((neg_policy, method))
}

/// Acquires a row-level `FOR UPDATE` lock on a product inside the tenant transaction
/// to serialize concurrent outbound inventory deductions and prevent overselling.
pub async fn lock_product_for_stock(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
) -> Result<(), DbError> {
    sqlx::query("SELECT id FROM products WHERE business_id = $1 AND id = $2 FOR UPDATE")
        .bind(tx.business_id().as_uuid())
        .bind(product_id.as_uuid())
        .fetch_optional(tx.conn())
        .await?;
    Ok(())
}

/// Lists chronological stock movements from posted `warehouse_documents` for a product.
pub async fn list_product_stock_movements(
    tx: &mut TenantTx<'_>,
    product_id: ProductId,
    warehouse_filter: Option<WarehouseId>,
) -> Result<Vec<StockMovement>, DbError> {
    let rows = sqlx::query(
        "SELECT wd.document_date, wd.code, wd.doc_type, wd.warehouse_id_from, wd.warehouse_id_to,
                wl.quantity, wl.unit_cost_base
         FROM warehouse_document_lines wl
         JOIN warehouse_documents wd
           ON wd.business_id = wl.business_id AND wd.id = wl.warehouse_document_id
         WHERE wl.business_id = $1 AND wl.product_id = $2 AND wd.status = 'posted'
         ORDER BY wd.document_date ASC, wd.created_at ASC, wd.code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .bind(product_id.as_uuid())
    .fetch_all(tx.conn())
    .await?;

    let mut out = Vec::new();
    for r in rows {
        let doc_date: NaiveDate = r.try_get("document_date")?;
        let code: String = r.try_get("code")?;
        let dt_s: String = r.try_get("doc_type")?;
        let wf: Option<Uuid> = r.try_get("warehouse_id_from")?;
        let wt: Option<Uuid> = r.try_get("warehouse_id_to")?;
        let qty: Decimal = r.try_get("quantity")?;
        let cost: Option<Decimal> = r.try_get("unit_cost_base")?;
        let delta = match (dt_s.as_str(), warehouse_filter.map(|w| w.as_uuid())) {
            ("receipt" | "production_in" | "adjustment", None) => qty,
            ("receipt" | "production_in" | "adjustment", Some(w)) if wt == Some(w) => qty,
            ("issue" | "production_out", None) => -qty,
            ("issue" | "production_out", Some(w)) if wf == Some(w) => -qty,
            ("transfer", Some(w)) if wf == Some(w) && wt != Some(w) => -qty,
            ("transfer", Some(w)) if wt == Some(w) && wf != Some(w) => qty,
            _ => continue,
        };
        out.push(StockMovement {
            date: doc_date,
            product_id,
            quantity_delta: Quantity::from_decimal(delta),
            unit_cost_base: cost.map(BaseMoney::from_decimal),
            reference: code,
        });
    }
    Ok(out)
}

/// Lists all tangible products (`item_type = 'product'`) for batch inventory valuation.
pub async fn list_tangible_products(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<(ProductId, String, String, String)>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, name, unit FROM products
         WHERE business_id = $1 AND item_type = 'product' ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push((
            ProductId::from_uuid(r.try_get("id")?),
            r.try_get("code")?,
            r.try_get("name")?,
            r.try_get("unit")?,
        ));
    }
    Ok(out)
}

/// Lists configured tenant tax/VAT rates.
pub async fn list_tax_rates(tx: &mut TenantTx<'_>) -> Result<Vec<TaxRateDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, code, name, rate_percent, mode, is_default, is_active
         FROM tax_rates WHERE business_id = $1 ORDER BY is_default DESC, code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let mode_s: String = r.try_get("mode")?;
        out.push(TaxRateDto {
            id: TaxRateId::from_uuid(r.try_get("id")?),
            code: r.try_get("code")?,
            name: r.try_get("name")?,
            rate_percent: r.try_get("rate_percent")?,
            mode: serde_json::from_value(serde_json::Value::String(mode_s))?,
            is_default: r.try_get("is_default")?,
            is_active: r.try_get("is_active")?,
        });
    }
    Ok(out)
}

/// Creates a tenant tax/VAT rate.
pub async fn create_tax_rate(
    tx: &mut TenantTx<'_>,
    dto: &TaxRateDto,
) -> Result<TaxRateDto, DbError> {
    let mode_s = enum_to_snake(&dto.mode)?;
    if dto.is_default {
        sqlx::query("UPDATE tax_rates SET is_default = FALSE WHERE business_id = $1")
            .bind(tx.business_id().as_uuid())
            .execute(tx.conn())
            .await?;
    }
    sqlx::query(
        "INSERT INTO tax_rates (id, business_id, code, name, rate_percent, mode, is_default, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(dto.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(dto.code.trim())
    .bind(dto.name.trim())
    .bind(dto.rate_percent)
    .bind(mode_s)
    .bind(dto.is_default)
    .bind(dto.is_active)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("tax_rate", e))?;
    Ok(dto.clone())
}

/// Deletes a tenant tax/VAT rate.
pub async fn delete_tax_rate(tx: &mut TenantTx<'_>, id: TaxRateId) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM tax_rates WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Computes exact seasonal VAT summary from posted invoices' `extra_info` metadata.
pub async fn vat_period_summary(
    tx: &mut TenantTx<'_>,
    from_date: NaiveDate,
    to_date: NaiveDate,
) -> Result<VatPeriodSummary, DbError> {
    let rows = sqlx::query(
        "SELECT document_type, extra_info FROM documents
         WHERE business_id = $1 AND status = 'posted'
           AND document_date >= $2 AND document_date <= $3
           AND document_type IN ('invoice_sales', 'invoice_sales_return', 'invoice_purchase', 'invoice_purchase_return')",
    )
    .bind(tx.business_id().as_uuid())
    .bind(from_date)
    .bind(to_date)
    .fetch_all(tx.conn())
    .await?;

    let mut sales_base = Decimal::ZERO;
    let mut output_vat = Decimal::ZERO;
    let mut purch_base = Decimal::ZERO;
    let mut input_vat = Decimal::ZERO;

    let parse_field = |v: &serde_json::Value, key: &str| -> Decimal {
        v.get(key)
            .and_then(serde_json::Value::as_str)
            .and_then(|s| s.parse::<Decimal>().ok())
            .unwrap_or(Decimal::ZERO)
    };

    for r in &rows {
        let dt: String = r.try_get("document_type")?;
        let extra: serde_json::Value = r.try_get("extra_info")?;
        let sign = match dt.as_str() {
            "invoice_sales_return" | "invoice_purchase_return" => -Decimal::ONE,
            _ => Decimal::ONE,
        };
        match dt.as_str() {
            "invoice_sales" | "invoice_sales_return" => {
                sales_base += sign * parse_field(&extra, "taxable_base");
                output_vat += sign * parse_field(&extra, "output_vat_base");
            }
            "invoice_purchase" | "invoice_purchase_return" => {
                purch_base += sign * parse_field(&extra, "taxable_base");
                input_vat += sign * parse_field(&extra, "input_vat_base");
            }
            _ => {}
        }
    }

    Ok(summarize_vat(
        from_date,
        to_date,
        BaseMoney::from_decimal(sales_base),
        BaseMoney::from_decimal(output_vat),
        BaseMoney::from_decimal(purch_base),
        BaseMoney::from_decimal(input_vat),
        i64::try_from(rows.len()).unwrap_or(0),
    ))
}

/// Internal payment gateway record containing secrets for outbound API signing.
#[derive(Debug, Clone)]
pub struct PaymentGatewaySecretRow {
    /// Gateway ID.
    pub id: PaymentGatewayId,
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Display name.
    pub display_name: String,
    /// Raw merchant ID / terminal ID.
    pub merchant_id: String,
    /// Optional raw API secret.
    pub api_secret: Option<String>,
    /// Callback base URL.
    pub callback_base_url: String,
    /// Optional webhook secret.
    pub webhook_secret: Option<String>,
    /// Sandbox flag.
    pub is_sandbox: bool,
    /// Active flag.
    pub is_active: bool,
    /// Optional GL settlement account.
    pub settlement_account_id: Option<AccountId>,
}

fn mask_merchant_id(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() <= 6 {
        return "****".to_owned();
    }
    let prefix: String = chars.iter().take(4).collect();
    let suffix: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{prefix}****{suffix}")
}

/// Lists configured payment gateways with masked merchant IDs and stripped secrets.
pub async fn list_payment_gateways(
    tx: &mut TenantTx<'_>,
) -> Result<Vec<PaymentGatewayDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, provider, display_name, merchant_id, callback_base_url, is_sandbox, is_active, settlement_account_id, created_at
         FROM payment_gateways WHERE business_id = $1 ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let p_s: String = r.try_get("provider")?;
        let mid: String = r.try_get("merchant_id")?;
        let sa: Option<Uuid> = r.try_get("settlement_account_id")?;
        out.push(PaymentGatewayDto {
            id: PaymentGatewayId::from_uuid(r.try_get("id")?),
            provider: serde_json::from_value(serde_json::Value::String(p_s))?,
            display_name: r.try_get("display_name")?,
            merchant_id_masked: mask_merchant_id(&mid),
            callback_base_url: r.try_get("callback_base_url")?,
            is_sandbox: r.try_get("is_sandbox")?,
            is_active: r.try_get("is_active")?,
            settlement_account_id: sa.map(AccountId::from_uuid),
            created_at: r.try_get("created_at")?,
        });
    }
    Ok(out)
}

/// Fetches a payment gateway with secrets strictly for outbound server-side verification.
pub async fn get_payment_gateway_secret(
    tx: &mut TenantTx<'_>,
    id: PaymentGatewayId,
) -> Result<Option<PaymentGatewaySecretRow>, DbError> {
    let row = sqlx::query(
        "SELECT id, provider, display_name, merchant_id, api_secret, callback_base_url, webhook_secret,
                is_sandbox, is_active, settlement_account_id
         FROM payment_gateways WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else { return Ok(None) };
    let p_s: String = r.try_get("provider")?;
    let sa: Option<Uuid> = r.try_get("settlement_account_id")?;
    Ok(Some(PaymentGatewaySecretRow {
        id: PaymentGatewayId::from_uuid(r.try_get("id")?),
        provider: serde_json::from_value(serde_json::Value::String(p_s))?,
        display_name: r.try_get("display_name")?,
        merchant_id: r.try_get("merchant_id")?,
        api_secret: r.try_get("api_secret")?,
        callback_base_url: r.try_get("callback_base_url")?,
        webhook_secret: r.try_get("webhook_secret")?,
        is_sandbox: r.try_get("is_sandbox")?,
        is_active: r.try_get("is_active")?,
        settlement_account_id: sa.map(AccountId::from_uuid),
    }))
}

/// Parameters for storing a tenant payment gateway configuration.
pub struct NewPaymentGateway<'a> {
    /// Gateway ID.
    pub id: PaymentGatewayId,
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Display name.
    pub display_name: &'a str,
    /// Merchant/terminal ID.
    pub merchant_id: &'a str,
    /// Optional API secret.
    pub api_secret: Option<&'a str>,
    /// Public callback base URL.
    pub callback_base_url: &'a str,
    /// Optional webhook secret.
    pub webhook_secret: Option<&'a str>,
    /// Sandbox mode flag.
    pub is_sandbox: bool,
    /// Optional GL settlement account.
    pub settlement_account_id: Option<AccountId>,
}

/// Creates a tenant payment gateway configuration.
pub async fn create_payment_gateway(
    tx: &mut TenantTx<'_>,
    gw: &NewPaymentGateway<'_>,
) -> Result<PaymentGatewayDto, DbError> {
    let created_at = Utc::now();
    sqlx::query(
        "INSERT INTO payment_gateways (
            id, business_id, provider, display_name, merchant_id, api_secret, callback_base_url,
            webhook_secret, is_sandbox, is_active, settlement_account_id, created_at, updated_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,TRUE,$10,$11,$11)",
    )
    .bind(gw.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(gw.provider.as_str())
    .bind(gw.display_name.trim())
    .bind(gw.merchant_id.trim())
    .bind(gw.api_secret)
    .bind(gw.callback_base_url.trim())
    .bind(gw.webhook_secret)
    .bind(gw.is_sandbox)
    .bind(gw.settlement_account_id.map(|a| a.as_uuid()))
    .bind(created_at)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("payment_gateway", e))?;
    Ok(PaymentGatewayDto {
        id: gw.id,
        provider: gw.provider,
        display_name: gw.display_name.trim().to_owned(),
        merchant_id_masked: mask_merchant_id(gw.merchant_id.trim()),
        callback_base_url: gw.callback_base_url.trim().to_owned(),
        is_sandbox: gw.is_sandbox,
        is_active: true,
        settlement_account_id: gw.settlement_account_id,
        created_at,
    })
}

/// Deletes a payment gateway configuration if unreferenced by payment intents.
pub async fn delete_payment_gateway(
    tx: &mut TenantTx<'_>,
    id: PaymentGatewayId,
) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM payment_gateways WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| map_delete_err("payment_gateway", e))?;
    Ok(res.rows_affected() > 0)
}

/// Parameters for persisting a payment intent and its callback routing index.
pub struct NewPaymentIntent<'a> {
    /// Intent ID.
    pub id: PaymentIntentId,
    /// Gateway ID.
    pub gateway_id: PaymentGatewayId,
    /// Provider kind.
    pub provider: PaymentGatewayProvider,
    /// Amount in Rials.
    pub amount_rial: Money,
    /// Provider authority / track ID.
    pub authority: &'a str,
    /// SHA-256 hex digest of the random callback token.
    pub callback_token_sha256: &'a str,
    /// Redirect URL for the customer.
    pub payment_url: &'a str,
    /// Full callback URL handed to the provider.
    pub callback_url: &'a str,
    /// Description.
    pub description: &'a str,
    /// Optional linked document.
    pub document_id: Option<DocumentId>,
    /// Optional payer person.
    pub person_id: Option<PersonId>,
    /// Optional fiscal year for automatic receipt posting.
    pub fiscal_year_id: Option<FiscalYearId>,
    /// Optional currency for automatic receipt posting.
    pub currency_id: Option<CurrencyId>,
    /// Optional counterparty account for automatic receipt posting.
    pub counterparty_account_id: Option<AccountId>,
    /// Creator user ID.
    pub created_by_user_id: UserId,
}

/// Inserts a payment intent and registers its global callback route atomically inside `tx`.
pub async fn insert_payment_intent(
    tx: &mut TenantTx<'_>,
    input: &NewPaymentIntent<'_>,
) -> Result<PaymentIntentDto, DbError> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO payment_intents (
            id, business_id, gateway_id, provider, amount_rial, authority, callback_token_sha256,
            status, payment_url, callback_url, description, document_id, person_id, fiscal_year_id,
            currency_id, counterparty_account_id, created_by_user_id, created_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,'pending',$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)",
    )
    .bind(input.id.as_uuid())
    .bind(tx.business_id().as_uuid())
    .bind(input.gateway_id.as_uuid())
    .bind(input.provider.as_str())
    .bind(input.amount_rial.value())
    .bind(input.authority)
    .bind(input.callback_token_sha256)
    .bind(input.payment_url)
    .bind(input.callback_url)
    .bind(input.description)
    .bind(input.document_id.map(|d| d.as_uuid()))
    .bind(input.person_id.map(|p| p.as_uuid()))
    .bind(input.fiscal_year_id.map(|f| f.as_uuid()))
    .bind(input.currency_id.map(|c| c.as_uuid()))
    .bind(input.counterparty_account_id.map(|a| a.as_uuid()))
    .bind(input.created_by_user_id.as_uuid())
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("payment_intent", e))?;

    sqlx::query(
        "INSERT INTO payment_callback_routes (provider, authority, business_id, intent_id, callback_token_sha256, created_at)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(input.provider.as_str())
    .bind(input.authority)
    .bind(tx.business_id().as_uuid())
    .bind(input.id.as_uuid())
    .bind(input.callback_token_sha256)
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| map_write_err("payment_callback_route", e))?;

    Ok(PaymentIntentDto {
        id: input.id,
        gateway_id: input.gateway_id,
        provider: input.provider,
        amount_rial: input.amount_rial,
        authority: input.authority.to_owned(),
        status: PaymentIntentStatus::Pending,
        ref_id: None,
        card_pan_masked: None,
        payment_url: input.payment_url.to_owned(),
        callback_url: input.callback_url.to_owned(),
        settled_document_id: None,
        description: input.description.to_owned(),
        created_at: now,
        verified_at: None,
    })
}

/// Full payment intent row including optional accounting settlement fields.
#[derive(Debug, Clone)]
pub struct PaymentIntentRecord {
    /// Public DTO fields.
    pub dto: PaymentIntentDto,
    /// Optional linked invoice document.
    pub document_id: Option<DocumentId>,
    /// Optional payer person.
    pub person_id: Option<PersonId>,
    /// Optional fiscal year for settlement voucher.
    pub fiscal_year_id: Option<FiscalYearId>,
    /// Optional currency for settlement voucher.
    pub currency_id: Option<CurrencyId>,
    /// Optional counterparty GL account.
    pub counterparty_account_id: Option<AccountId>,
    /// User who initiated the intent.
    pub created_by_user_id: UserId,
}

fn map_intent_row(r: &sqlx::postgres::PgRow) -> Result<PaymentIntentRecord, DbError> {
    let p_s: String = r.try_get("provider")?;
    let st_s: String = r.try_get("status")?;
    let doc_id: Option<Uuid> = r.try_get("document_id")?;
    let person_id: Option<Uuid> = r.try_get("person_id")?;
    let fy_id: Option<Uuid> = r.try_get("fiscal_year_id")?;
    let cur_id: Option<Uuid> = r.try_get("currency_id")?;
    let cp_id: Option<Uuid> = r.try_get("counterparty_account_id")?;
    let settled: Option<Uuid> = r.try_get("settled_document_id")?;
    Ok(PaymentIntentRecord {
        dto: PaymentIntentDto {
            id: PaymentIntentId::from_uuid(r.try_get("id")?),
            gateway_id: PaymentGatewayId::from_uuid(r.try_get("gateway_id")?),
            provider: serde_json::from_value(serde_json::Value::String(p_s))?,
            amount_rial: Money::from_decimal(r.try_get("amount_rial")?),
            authority: r.try_get("authority")?,
            status: serde_json::from_value(serde_json::Value::String(st_s))?,
            ref_id: r.try_get("ref_id")?,
            card_pan_masked: r.try_get("card_pan_masked")?,
            payment_url: r.try_get("payment_url")?,
            callback_url: r.try_get("callback_url")?,
            settled_document_id: settled.map(DocumentId::from_uuid),
            description: r.try_get("description")?,
            created_at: r.try_get("created_at")?,
            verified_at: r.try_get("verified_at")?,
        },
        document_id: doc_id.map(DocumentId::from_uuid),
        person_id: person_id.map(PersonId::from_uuid),
        fiscal_year_id: fy_id.map(FiscalYearId::from_uuid),
        currency_id: cur_id.map(CurrencyId::from_uuid),
        counterparty_account_id: cp_id.map(AccountId::from_uuid),
        created_by_user_id: UserId::from_uuid(r.try_get("created_by_user_id")?),
    })
}

/// Lists payment intents inside a tenant transaction.
pub async fn list_payment_intents(
    tx: &mut TenantTx<'_>,
    limit: i64,
) -> Result<Vec<PaymentIntentDto>, DbError> {
    let rows = sqlx::query(
        "SELECT id, gateway_id, provider, amount_rial, authority, status, ref_id, card_pan_masked,
                payment_url, callback_url, description, document_id, person_id, fiscal_year_id,
                currency_id, counterparty_account_id, settled_document_id, created_by_user_id,
                created_at, verified_at
         FROM payment_intents WHERE business_id = $1 ORDER BY created_at DESC LIMIT $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(limit.clamp(1, 200))
    .fetch_all(tx.conn())
    .await?;
    rows.iter()
        .map(|r| map_intent_row(r).map(|rec| rec.dto))
        .collect()
}

/// Fetches a full payment intent record inside a tenant transaction.
pub async fn get_payment_intent(
    tx: &mut TenantTx<'_>,
    id: PaymentIntentId,
) -> Result<Option<PaymentIntentRecord>, DbError> {
    let row = sqlx::query(
        "SELECT id, gateway_id, provider, amount_rial, authority, status, ref_id, card_pan_masked,
                payment_url, callback_url, description, document_id, person_id, fiscal_year_id,
                currency_id, counterparty_account_id, settled_document_id, created_by_user_id,
                created_at, verified_at
         FROM payment_intents WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    row.as_ref().map(map_intent_row).transpose()
}

/// Resolves `(business_id, intent_id, callback_token_sha256)` for an inbound callback/webhook.
pub async fn lookup_payment_callback_route(
    pool: &PgPool,
    provider: PaymentGatewayProvider,
    authority: &str,
) -> Result<Option<(BusinessId, PaymentIntentId, String)>, DbError> {
    let row = sqlx::query(
        "SELECT business_id, intent_id, callback_token_sha256 FROM payment_callback_routes
         WHERE provider = $1 AND authority = $2",
    )
    .bind(provider.as_str())
    .bind(authority.trim())
    .fetch_optional(pool)
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some((
        BusinessId::from_uuid(r.try_get("business_id")?),
        PaymentIntentId::from_uuid(r.try_get("intent_id")?),
        r.try_get("callback_token_sha256")?,
    )))
}

/// Marks a payment intent as verified and stores its reference ID, masked PAN, and optional receipt document.
pub async fn mark_payment_intent_verified(
    tx: &mut TenantTx<'_>,
    id: PaymentIntentId,
    ref_id: &str,
    card_pan_masked: Option<&str>,
    settled_document_id: Option<DocumentId>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE payment_intents SET status = 'verified', ref_id = $3, card_pan_masked = $4,
         settled_document_id = $5, verified_at = NOW()
         WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id.as_uuid())
    .bind(ref_id)
    .bind(card_pan_masked)
    .bind(settled_document_id.map(|d| d.as_uuid()))
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Marks a payment intent as failed or cancelled.
pub async fn mark_payment_intent_status(
    tx: &mut TenantTx<'_>,
    id: PaymentIntentId,
    status: PaymentIntentStatus,
) -> Result<(), DbError> {
    sqlx::query("UPDATE payment_intents SET status = $3 WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id.as_uuid())
        .bind(status.as_str())
        .execute(tx.conn())
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// White-label branding repositories (instance-wide & per-business RLS)
// ---------------------------------------------------------------------------

/// Stored branding row containing display name and optional raster logo bytes.
#[derive(Debug, Clone)]
pub struct BrandingRow {
    /// Custom brand display name.
    pub brand_name: String,
    /// Validated MIME type (`image/png`, `image/jpeg`, or `image/webp`).
    pub logo_mime: Option<String>,
    /// Validated raster logo bytes.
    pub logo_bytes: Option<Vec<u8>>,
    /// Last update timestamp (UTC).
    pub updated_at: DateTime<Utc>,
}

/// Loads instance-wide branding from `instance_branding`, if configured.
pub async fn get_instance_branding(pool: &sqlx::PgPool) -> Result<Option<BrandingRow>, DbError> {
    let row = sqlx::query(
        "SELECT brand_name, logo_mime, logo_bytes, updated_at
         FROM instance_branding WHERE id = 1",
    )
    .fetch_optional(pool)
    .await?;
    match row {
        Some(r) => Ok(Some(BrandingRow {
            brand_name: r.try_get("brand_name")?,
            logo_mime: r.try_get("logo_mime")?,
            logo_bytes: r.try_get("logo_bytes")?,
            updated_at: r.try_get("updated_at")?,
        })),
        None => Ok(None),
    }
}

/// Upserts instance-wide branding on singleton row `id = 1`.
pub async fn upsert_instance_branding(
    pool: &sqlx::PgPool,
    brand_name: &str,
    logo: Option<(&str, &[u8])>,
    keep_existing_logo: bool,
) -> Result<BrandingRow, DbError> {
    let logo_mime = logo.map(|(m, _)| m);
    let logo_bytes = logo.map(|(_, b)| b);
    let r = sqlx::query(
        "INSERT INTO instance_branding (id, brand_name, logo_mime, logo_bytes, updated_at)
         VALUES (1, $1, $2, $3, NOW())
         ON CONFLICT (id) DO UPDATE SET
             brand_name = EXCLUDED.brand_name,
             logo_mime = CASE WHEN $4 THEN instance_branding.logo_mime ELSE EXCLUDED.logo_mime END,
             logo_bytes = CASE WHEN $4 THEN instance_branding.logo_bytes ELSE EXCLUDED.logo_bytes END,
             updated_at = NOW()
         RETURNING brand_name, logo_mime, logo_bytes, updated_at",
    )
    .bind(brand_name)
    .bind(logo_mime)
    .bind(logo_bytes)
    .bind(keep_existing_logo)
    .fetch_one(pool)
    .await?;
    Ok(BrandingRow {
        brand_name: r.try_get("brand_name")?,
        logo_mime: r.try_get("logo_mime")?,
        logo_bytes: r.try_get("logo_bytes")?,
        updated_at: r.try_get("updated_at")?,
    })
}

/// Loads per-business branding override inside the active tenant RLS transaction.
pub async fn get_business_branding(tx: &mut TenantTx<'_>) -> Result<Option<BrandingRow>, DbError> {
    let row = sqlx::query(
        "SELECT brand_name, logo_mime, logo_bytes, updated_at
         FROM business_branding WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    match row {
        Some(r) => Ok(Some(BrandingRow {
            brand_name: r.try_get("brand_name")?,
            logo_mime: r.try_get("logo_mime")?,
            logo_bytes: r.try_get("logo_bytes")?,
            updated_at: r.try_get("updated_at")?,
        })),
        None => Ok(None),
    }
}

/// Upserts per-business branding override inside the active tenant RLS transaction.
pub async fn upsert_business_branding(
    tx: &mut TenantTx<'_>,
    brand_name: &str,
    logo: Option<(&str, &[u8])>,
    keep_existing_logo: bool,
) -> Result<BrandingRow, DbError> {
    let logo_mime = logo.map(|(m, _)| m);
    let logo_bytes = logo.map(|(_, b)| b);
    let r = sqlx::query(
        "INSERT INTO business_branding (business_id, brand_name, logo_mime, logo_bytes, updated_at)
         VALUES ($1, $2, $3, $4, NOW())
         ON CONFLICT (business_id) DO UPDATE SET
             brand_name = EXCLUDED.brand_name,
             logo_mime = CASE WHEN $5 THEN business_branding.logo_mime ELSE EXCLUDED.logo_mime END,
             logo_bytes = CASE WHEN $5 THEN business_branding.logo_bytes ELSE EXCLUDED.logo_bytes END,
             updated_at = NOW()
         RETURNING brand_name, logo_mime, logo_bytes, updated_at",
    )
    .bind(tx.business_id().as_uuid())
    .bind(brand_name)
    .bind(logo_mime)
    .bind(logo_bytes)
    .bind(keep_existing_logo)
    .fetch_one(tx.conn())
    .await?;
    Ok(BrandingRow {
        brand_name: r.try_get("brand_name")?,
        logo_mime: r.try_get("logo_mime")?,
        logo_bytes: r.try_get("logo_bytes")?,
        updated_at: r.try_get("updated_at")?,
    })
}

// ---------------------------------------------------------------------------
// Per-client sync status / authoritative last_sync_at tracking (RLS-scoped)
// ---------------------------------------------------------------------------

/// Input heartbeat recorded whenever a client pushes, pulls, or bootstraps.
#[derive(Debug, Clone)]
pub struct SyncClientHeartbeat<'a> {
    /// Client device UUIDv7.
    pub device_id: DeviceId,
    /// Authenticated caller user ID.
    pub user_id: UserId,
    /// Optional client label/short code.
    pub client_name: Option<&'a str>,
    /// Optional platform identifier (`android`, `linux`, `windows`, `macos`, `web`).
    pub platform: Option<&'a str>,
    /// Highest changelog sequence observed by the client in this sync exchange.
    pub server_seq: i64,
    /// Whether this heartbeat comes from a `/sync/push`.
    pub is_push: bool,
    /// Whether this heartbeat comes from a `/sync/pull` or `/sync/bootstrap`.
    pub is_pull: bool,
}

/// Upserts a client device's authoritative server-side `last_sync_at` timestamp and returns it.
pub async fn record_sync_client_heartbeat(
    tx: &mut TenantTx<'_>,
    hb: SyncClientHeartbeat<'_>,
) -> Result<DateTime<Utc>, DbError> {
    let last_sync_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO sync_clients (
             business_id, device_id, user_id, client_name, platform,
             last_sync_at, last_push_at, last_pull_at, last_server_seq, updated_at
         )
         VALUES (
             $1, $2, $3, $4, $5,
             NOW(),
             CASE WHEN $6 THEN NOW() ELSE NULL END,
             CASE WHEN $7 THEN NOW() ELSE NULL END,
             GREATEST($8, 0),
             NOW()
         )
         ON CONFLICT (business_id, device_id) DO UPDATE SET
             user_id = EXCLUDED.user_id,
             client_name = COALESCE(EXCLUDED.client_name, sync_clients.client_name),
             platform = COALESCE(EXCLUDED.platform, sync_clients.platform),
             last_sync_at = NOW(),
             last_push_at = CASE WHEN $6 THEN NOW() ELSE sync_clients.last_push_at END,
             last_pull_at = CASE WHEN $7 THEN NOW() ELSE sync_clients.last_pull_at END,
             last_server_seq = GREATEST(sync_clients.last_server_seq, EXCLUDED.last_server_seq),
             updated_at = NOW()
         RETURNING last_sync_at",
    )
    .bind(tx.business_id().as_uuid())
    .bind(hb.device_id.as_uuid())
    .bind(hb.user_id.as_uuid())
    .bind(hb.client_name)
    .bind(hb.platform)
    .bind(hb.is_push)
    .bind(hb.is_pull)
    .bind(hb.server_seq)
    .fetch_one(tx.conn())
    .await?;
    Ok(last_sync_at)
}

/// Lists all synced client devices for the active business ordered by `last_sync_at DESC`.
pub async fn list_sync_clients(tx: &mut TenantTx<'_>) -> Result<Vec<SyncClientStatusDto>, DbError> {
    let head = head_seq(tx).await?;
    let rows = sqlx::query(
        "SELECT device_id, user_id, client_name, platform,
                last_sync_at, last_push_at, last_pull_at, last_server_seq
         FROM sync_clients
         WHERE business_id = $1
         ORDER BY last_sync_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let last_seq: i64 = r.try_get("last_server_seq")?;
        let user_opt: Option<Uuid> = r.try_get("user_id")?;
        out.push(SyncClientStatusDto {
            device_id: DeviceId::from_uuid(r.try_get("device_id")?),
            user_id: user_opt.map(UserId::from_uuid),
            client_name: r.try_get("client_name")?,
            platform: r.try_get("platform")?,
            last_sync_at: r.try_get("last_sync_at")?,
            last_push_at: r.try_get("last_push_at")?,
            last_pull_at: r.try_get("last_pull_at")?,
            last_server_seq: last_seq,
            head_seq: head,
            lag_events: (head - last_seq).max(0),
        });
    }
    Ok(out)
}

/// Fetches a single client device's authoritative sync status inside the active tenant.
pub async fn get_sync_client(
    tx: &mut TenantTx<'_>,
    device_id: DeviceId,
) -> Result<Option<SyncClientStatusDto>, DbError> {
    let head = head_seq(tx).await?;
    let row = sqlx::query(
        "SELECT device_id, user_id, client_name, platform,
                last_sync_at, last_push_at, last_pull_at, last_server_seq
         FROM sync_clients
         WHERE business_id = $1 AND device_id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(device_id.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let last_seq: i64 = r.try_get("last_server_seq")?;
    let user_opt: Option<Uuid> = r.try_get("user_id")?;
    Ok(Some(SyncClientStatusDto {
        device_id: DeviceId::from_uuid(r.try_get("device_id")?),
        user_id: user_opt.map(UserId::from_uuid),
        client_name: r.try_get("client_name")?,
        platform: r.try_get("platform")?,
        last_sync_at: r.try_get("last_sync_at")?,
        last_push_at: r.try_get("last_push_at")?,
        last_pull_at: r.try_get("last_pull_at")?,
        last_server_seq: last_seq,
        head_seq: head,
        lag_events: (head - last_seq).max(0),
    }))
}
