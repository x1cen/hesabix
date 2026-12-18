//! Typed RBAC permissions and temporal membership verification.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Fine-grained permission flag inside a business tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionFlag {
    /// Membership grant required for any business access.
    Join,
    /// Manage business settings, currencies, fiscal years, and numbering.
    ManageBusiness,
    /// Manage business members and permissions.
    ManageMembers,
    /// Read chart of accounts and journal documents.
    ReadAccounting,
    /// Create/post/reverse journal documents and opening balances.
    WriteAccounting,
    /// Read persons and person groups.
    ReadPersons,
    /// Create/update persons and person groups.
    WritePersons,
    /// Read products, categories, warehouses, and Kardex.
    ReadInventory,
    /// Create/update catalog and post warehouse documents.
    WriteInventory,
    /// Read sales/purchase invoices and quick sales.
    ReadInvoices,
    /// Create/post sales/purchase invoices and returns.
    WriteInvoices,
    /// Read banks, cash registers, petty cash, and checks.
    ReadTreasury,
    /// Create/post receipts, payments, transfers, and checks.
    WriteTreasury,
    /// View financial reports and trial balances.
    ReadReports,
    /// Resolve offline sync conflicts and inspect sync queue.
    ManageSync,
}

/// Strongly typed permission set replacing legacy untyped JSON arrays/dicts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionSet {
    /// Granted flags.
    pub flags: BTreeSet<PermissionFlag>,
}

impl PermissionSet {
    /// Creates an empty permission set.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Creates a full owner permission set containing every core flag.
    #[must_use]
    pub fn owner() -> Self {
        let mut flags = BTreeSet::new();
        for flag in [
            PermissionFlag::Join,
            PermissionFlag::ManageBusiness,
            PermissionFlag::ManageMembers,
            PermissionFlag::ReadAccounting,
            PermissionFlag::WriteAccounting,
            PermissionFlag::ReadPersons,
            PermissionFlag::WritePersons,
            PermissionFlag::ReadInventory,
            PermissionFlag::WriteInventory,
            PermissionFlag::ReadInvoices,
            PermissionFlag::WriteInvoices,
            PermissionFlag::ReadTreasury,
            PermissionFlag::WriteTreasury,
            PermissionFlag::ReadReports,
            PermissionFlag::ManageSync,
        ] {
            flags.insert(flag);
        }
        Self { flags }
    }

    /// Constructs a permission set from an iterator of flags.
    #[must_use]
    pub fn from_flags(iter: impl IntoIterator<Item = PermissionFlag>) -> Self {
        Self {
            flags: iter.into_iter().collect(),
        }
    }

    /// Returns `true` if `flag` is granted.
    #[must_use]
    pub fn has(&self, flag: PermissionFlag) -> bool {
        self.flags.contains(&flag)
    }

    /// Returns `true` if membership `Join` flag is granted.
    #[must_use]
    pub fn can_join(&self) -> bool {
        self.has(PermissionFlag::Join)
    }
}

/// Checks whether a temporal membership is active at `now_utc`.
/// `None` means unlimited duration.
#[must_use]
pub fn membership_is_active(expires_at: Option<DateTime<Utc>>, now_utc: DateTime<Utc>) -> bool {
    match expires_at {
        None => true,
        Some(exp) => now_utc < exp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn owner_and_temporal_membership() {
        let owner = PermissionSet::owner();
        assert!(owner.can_join());
        assert!(owner.has(PermissionFlag::WriteInvoices));

        let now = Utc::now();
        assert!(membership_is_active(None, now));
        assert!(membership_is_active(Some(now + Duration::seconds(60)), now));
        assert!(!membership_is_active(Some(now), now));
        assert!(!membership_is_active(Some(now - Duration::seconds(1)), now));
    }
}
