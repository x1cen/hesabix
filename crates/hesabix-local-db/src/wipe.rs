//! Secure vault wipe on logout or forced membership revocation (`R-19`, `S4 I4`).

use crate::error::LocalDbError;
use crate::key_store::DbKeyProvider;
use crate::pool::LocalVault;
use std::path::Path;

/// Removes the vault encryption key from the OS keystore and deletes `.db`, `.db-wal`, and `.db-shm`.
pub fn wipe_business_vault(
    vault: LocalVault,
    key_provider: &dyn DbKeyProvider,
    key_slot: &str,
) -> Result<(), LocalDbError> {
    let db_path = vault.path().to_owned();
    let _ = vault.checkpoint_passive();
    drop(vault);

    remove_sqlite_triplet(&db_path)?;
    key_provider.delete_dek(key_slot)?;
    Ok(())
}

/// Deletes `file`, `file-wal`, and `file-shm` if present.
pub fn remove_sqlite_triplet(db_path: &Path) -> Result<(), LocalDbError> {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = db_path.as_os_str().to_os_string();
        p.push(suffix);
        let path = Path::new(&p);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}
