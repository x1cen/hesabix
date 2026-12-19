//! Strongly typed UUIDv7 entity identifiers (RFC 9562).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            /// Generates a new time-ordered UUIDv7 identifier.
            #[must_use]
            pub fn new_v7() -> Self {
                Self(Uuid::now_v7())
            }

            /// Wraps an existing UUID.
            #[must_use]
            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            /// Returns the inner UUID.
            #[must_use]
            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::from_str(s).map(Self)
            }
        }

        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }

        impl From<$name> for Uuid {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

define_id!(
    /// Tenant business identifier.
    BusinessId
);
define_id!(
    /// User account identifier.
    UserId
);
define_id!(
    /// Fiscal year identifier.
    FiscalYearId
);
define_id!(
    /// Chart of accounts entry identifier.
    AccountId
);
define_id!(
    /// Accounting journal document identifier.
    DocumentId
);
define_id!(
    /// Journal document line identifier.
    DocumentLineId
);
define_id!(
    /// Invoice item line identifier.
    InvoiceItemLineId
);
define_id!(
    /// Counterparty person identifier.
    PersonId
);
define_id!(
    /// Person group identifier.
    PersonGroupId
);
define_id!(
    /// Product or service identifier.
    ProductId
);
define_id!(
    /// Product category identifier.
    CategoryId
);
define_id!(
    /// Warehouse identifier.
    WarehouseId
);
define_id!(
    /// Warehouse stock document identifier.
    WarehouseDocumentId
);
define_id!(
    /// Warehouse document line identifier.
    WarehouseDocumentLineId
);
define_id!(
    /// Inventory valuation lot identifier.
    InventoryLotId
);
define_id!(
    /// Bank account identifier.
    BankAccountId
);
define_id!(
    /// Cash register identifier.
    CashRegisterId
);
define_id!(
    /// Petty cash fund identifier.
    PettyCashId
);
define_id!(
    /// Receivable or payable check identifier.
    CheckId
);
define_id!(
    /// Currency identifier.
    CurrencyId
);
define_id!(
    /// Project / cost-center identifier.
    ProjectId
);
define_id!(
    /// Sync outbox operation identifier.
    OpId
);
define_id!(
    /// Sync idempotency key identifier.
    IdempotencyKey
);
define_id!(
    /// Client device identifier.
    DeviceId
);
define_id!(
    /// Sync conflict record identifier.
    ConflictId
);
define_id!(
    /// Auth session family identifier.
    SessionFamilyId
);
define_id!(
    /// Personal or MCP API key identifier.
    ApiKeyId
);
define_id!(
    /// Price list identifier.
    PriceListId
);
define_id!(
    /// Tax / VAT rate identifier.
    TaxRateId
);
define_id!(
    /// Payment gateway configuration identifier.
    PaymentGatewayId
);
define_id!(
    /// Payment gateway transaction intent identifier.
    PaymentIntentId
);
