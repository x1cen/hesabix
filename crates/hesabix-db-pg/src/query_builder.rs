//! Safe parameterized allowlist helpers for pagination and sorting.

use crate::error::DbError;

/// Clamps pagination limit to `[1, 500]`.
#[must_use]
pub fn clamp_limit(limit: Option<i64>) -> i64 {
    limit.unwrap_or(50).clamp(1, 500)
}

/// Clamps pagination offset to `>= 0`.
#[must_use]
pub fn clamp_offset(offset: Option<i64>) -> i64 {
    offset.unwrap_or(0).max(0)
}

/// Validates a sort column against an explicit static allowlist.
pub fn validate_sort_column<'a>(
    candidate: Option<&'a str>,
    allowed: &[&'a str],
    default: &'a str,
) -> Result<&'a str, DbError> {
    match candidate {
        None => Ok(default),
        Some(col) if allowed.contains(&col) => Ok(col),
        Some(other) => Err(DbError::InvalidQuery(format!(
            "disallowed sort column: {other}"
        ))),
    }
}

/// Sort direction enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortDir {
    /// Ascending.
    Asc,
    /// Descending.
    #[default]
    Desc,
}

impl SortDir {
    /// Returns the static SQL direction keyword.
    #[must_use]
    pub const fn as_sql(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}
