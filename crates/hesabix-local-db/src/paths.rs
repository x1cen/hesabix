//! Isolated per-`(user_id, business_id)` encrypted vault file paths (`S4 I3`).

use crate::error::LocalDbError;
use hesabix_core::ids::{BusinessId, UserId};
use std::path::{Path, PathBuf};

/// Resolves the vault directory path under `base_dir` for `(user_id, business_id)` and
/// creates it with restrictive permissions (`0700` on Unix).
pub fn vault_db_path(
    base_dir: &Path,
    user_id: UserId,
    business_id: BusinessId,
) -> Result<PathBuf, LocalDbError> {
    let dir = base_dir
        .join(user_id.to_string())
        .join(business_id.to_string());
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir.join("vault.db"))
}

/// Returns the default OS-appropriate base directory for Hesabix encrypted vaults.
#[must_use]
pub fn default_vault_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Hesabix").join("vault");
        }
    }
    #[cfg(unix)]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("hesabix").join("vault");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("hesabix")
                .join("vault");
        }
    }
    PathBuf::from(".hesabix-vault")
}
