//! Encrypted SQLCipher connection initializer & serialized vault handle (`R-15`, `S4 I1`).

use crate::error::LocalDbError;
use crate::key_store::VaultDek;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const INITIAL_SCHEMA: &str = include_str!("../migrations/0001_initial_local_schema.sql");
const CORE_ACCOUNTING_SCHEMA: &str = include_str!("../migrations/0002_full_core_accounting.sql");
const FULL_PARITY_SCHEMA: &str = include_str!("../migrations/0003_full_parity_offline.sql");

/// Executes mandatory SQLCipher initialization sequence on EVERY opened connection:
/// `PRAGMA key` MUST be statement #1 BEFORE `WAL` or any schema access (`R-15`, `S4 I1`).
pub fn init_cipher_conn(conn: &Connection, dek: &VaultDek) -> Result<(), LocalDbError> {
    let hex_key = dek.to_sqlcipher_hex();
    // Statement #1: Raw 256-bit hex key bypasses per-open PBKDF2 delay while preserving full entropy.
    conn.execute_batch(&format!(
        "PRAGMA key = \"x'{hex_key}'\";
         PRAGMA cipher_compatibility = 4;"
    ))?;

    // Sentinel query fails immediately if DEK is wrong or file is corrupted.
    let _count: i64 = conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get(0))?;

    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA secure_delete = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

/// Thread-safe handle to an encrypted per-`(user_id, business_id)` SQLCipher database.
#[derive(Clone)]
pub struct LocalVault {
    path: PathBuf,
    writer: Arc<Mutex<Connection>>,
}

impl LocalVault {
    /// Opens (or creates) an encrypted vault, initializes SQLCipher, and applies migrations.
    pub fn open(path: &Path, dek: &VaultDek) -> Result<Self, LocalDbError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        init_cipher_conn(&conn, dek)?;
        conn.execute_batch(INITIAL_SCHEMA)?;
        conn.execute_batch(CORE_ACCOUNTING_SCHEMA)?;
        conn.execute_batch(FULL_PARITY_SCHEMA)?;
        Ok(Self {
            path: path.to_owned(),
            writer: Arc::new(Mutex::new(conn)),
        })
    }

    /// Returns the filesystem path of `vault.db`.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Executes a closure with exclusive serialized access to the encrypted connection.
    pub fn with_conn<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T, LocalDbError>,
    ) -> Result<T, LocalDbError> {
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| LocalDbError::KeyUnavailable("vault mutex poisoned".to_owned()))?;
        f(&mut guard)
    }

    /// Runs a passive WAL checkpoint (recommended when mobile apps move to background).
    pub fn checkpoint_passive(&self) -> Result<(), LocalDbError> {
        self.with_conn(|conn| {
            conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);")?;
            Ok(())
        })
    }
}
