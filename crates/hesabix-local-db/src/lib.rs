//! Encrypted SQLCipher local storage, OS keystore integration, FTS5 search, and vault wipe.

#![forbid(unsafe_code)]

pub mod core_accounting;
pub mod error;
pub mod key_store;
pub mod parity_offline;
pub mod paths;
pub mod pool;
pub mod repo;
pub mod wipe;

pub use error::LocalDbError;
pub use key_store::{DbKeyProvider, MemoryKeyProvider, VaultDek, derive_dek_from_passphrase};
pub use pool::{LocalVault, init_cipher_conn};
