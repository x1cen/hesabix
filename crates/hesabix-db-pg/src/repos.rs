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
    ConflictId, CurrencyId, DeviceId, DocumentId, FiscalYearId, OpId, PersonGroupId, PersonId,
    PettyCashId, ProductId, SessionFamilyId, UserId, WarehouseDocumentId, WarehouseId,
};
use hesabix_core::ledger::{DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, CurrencyRounding, Money, Quantity};
use hesabix_core::rbac::{PermissionFlag, PermissionSet};
use hesabix_proto::accounting::{
    AccountDto, AccountLedgerRowDto, BalanceSheetReportDto, BankAccountDto, BusinessDto,
    CashRegisterDto, CategoryDto, CheckDto, CurrencyDto, DashboardSummaryDto, DocumentSummaryDto,
    FiscalYearDto, PersonDto, PersonGroupDto, PettyCashDto, PnlReportDto, ProductDto,
    TrialBalanceRowDto, WarehouseDocDto, WarehouseDocLineDto, WarehouseDto,
};
use hesabix_proto::sync::{ConflictReason, ConflictResolution, SyncConflictDto, SyncOpKind};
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
