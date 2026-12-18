//! Data Encryption Key (DEK) management with zero plaintext fallback (`R-15`, `S4 I2`).

use crate::error::LocalDbError;
use argon2::password_hash::SaltString;
use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use rand::rngs::OsRng;
use secrecy::{ExposeSecret, SecretBox, SecretString};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zeroize::Zeroize;

/// 256-bit SQLCipher Data Encryption Key (zeroized automatically on drop).
pub struct VaultDek(SecretBox<[u8; 32]>);

impl Clone for VaultDek {
    fn clone(&self) -> Self {
        Self::from_bytes(*self.0.expose_secret())
    }
}

impl VaultDek {
    /// Generates a fresh 256-bit CSPRNG DEK.
    #[must_use]
    pub fn generate() -> Self {
        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        let box_key = SecretBox::new(Box::new(raw));
        raw.zeroize();
        Self(box_key)
    }

    /// Wraps raw 32 bytes into a `VaultDek`.
    #[must_use]
    pub fn from_bytes(mut bytes: [u8; 32]) -> Self {
        let box_key = SecretBox::new(Box::new(bytes));
        bytes.zeroize();
        Self(box_key)
    }

    /// Formats the key as SQLCipher raw-hex key literal (`x'<64-hex>'`) for `PRAGMA key`.
    #[must_use]
    pub fn to_sqlcipher_hex(&self) -> String {
        hex::encode(self.0.expose_secret())
    }
}

impl std::fmt::Debug for VaultDek {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultDek([REDACTED])")
    }
}

/// Derives a 256-bit `VaultDek` from a user passphrase using Argon2id (headless Linux fallback).
pub fn derive_dek_from_passphrase(
    passphrase: &SecretString,
    salt_b64: &str,
) -> Result<VaultDek, LocalDbError> {
    let salt = SaltString::from_b64(salt_b64)
        .map_err(|e| LocalDbError::KeyUnavailable(format!("invalid salt: {e}")))?;
    let mut salt_bytes = [0u8; 32];
    let decoded = salt
        .decode_b64(&mut salt_bytes)
        .map_err(|e| LocalDbError::KeyUnavailable(format!("salt decode failed: {e}")))?;
    let params = Params::new(19_456, 2, 1, Some(32))
        .map_err(|e| LocalDbError::KeyUnavailable(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    argon
        .hash_password_into(passphrase.expose_secret().as_bytes(), decoded, &mut out)
        .map_err(|e| LocalDbError::KeyUnavailable(e.to_string()))?;
    Ok(VaultDek::from_bytes(out))
}

/// Platform keystore abstraction (`Android Keystore`, `macOS Keychain`, `Windows DPAPI`,
/// `Linux Secret Service`, or mandatory Argon2id passphrase prompt on headless Linux).
pub trait DbKeyProvider: Send + Sync {
    /// Retrieves an existing DEK or generates & stores a new one under `slot`.
    fn get_or_create_dek(&self, slot: &str) -> Result<VaultDek, LocalDbError>;

    /// Deletes the DEK for `slot` on logout or membership revocation (`R-19`).
    fn delete_dek(&self, slot: &str) -> Result<(), LocalDbError>;
}

/// In-memory key provider for unit/integration tests and ephemeral sessions.
#[derive(Default)]
pub struct MemoryKeyProvider {
    slots: Mutex<HashMap<String, [u8; 32]>>,
}

impl MemoryKeyProvider {
    /// Creates an empty in-memory key provider.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl DbKeyProvider for MemoryKeyProvider {
    fn get_or_create_dek(&self, slot: &str) -> Result<VaultDek, LocalDbError> {
        let mut map = self
            .slots
            .lock()
            .map_err(|_| LocalDbError::KeyUnavailable("keystore mutex poisoned".to_owned()))?;
        if let Some(existing) = map.get(slot) {
            return Ok(VaultDek::from_bytes(*existing));
        }
        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        map.insert(slot.to_owned(), raw);
        Ok(VaultDek::from_bytes(raw))
    }

    fn delete_dek(&self, slot: &str) -> Result<(), LocalDbError> {
        let mut map = self
            .slots
            .lock()
            .map_err(|_| LocalDbError::KeyUnavailable("keystore mutex poisoned".to_owned()))?;
        if let Some(mut v) = map.remove(slot) {
            v.zeroize();
        }
        Ok(())
    }
}

/// Headless/passphrase-backed DEK provider storing **only** per-slot random Argon2id salts on disk.
///
/// Neither the passphrase nor the derived 256-bit DEK is ever persisted to disk (`R-15`, `S4 I2`).
pub struct PassphraseKeyProvider {
    salt_dir: PathBuf,
    passphrase: SecretString,
    cache: Mutex<HashMap<String, [u8; 32]>>,
}

impl PassphraseKeyProvider {
    /// Creates a new passphrase key provider storing random salts under `salt_dir`.
    pub fn new(
        salt_dir: impl Into<PathBuf>,
        passphrase: SecretString,
    ) -> Result<Self, LocalDbError> {
        let dir = salt_dir.into();
        std::fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        Ok(Self {
            salt_dir: dir,
            passphrase,
            cache: Mutex::new(HashMap::new()),
        })
    }

    fn salt_path(&self, slot: &str) -> PathBuf {
        let digest = Sha256::digest(slot.as_bytes());
        self.salt_dir.join(format!("{}.salt", hex::encode(digest)))
    }

    /// Returns the salt file path for `slot` (exposed for auditing/verification).
    #[must_use]
    pub fn salt_file_path(&self, slot: &str) -> PathBuf {
        self.salt_path(slot)
    }

    /// Zeroizes and evicts all derived DEKs currently cached in memory.
    pub fn lock_all(&self) {
        if let Ok(mut map) = self.cache.lock() {
            for v in map.values_mut() {
                v.zeroize();
            }
            map.clear();
        }
    }
}

impl Drop for PassphraseKeyProvider {
    fn drop(&mut self) {
        self.lock_all();
    }
}

impl DbKeyProvider for PassphraseKeyProvider {
    fn get_or_create_dek(&self, slot: &str) -> Result<VaultDek, LocalDbError> {
        {
            let map = self
                .cache
                .lock()
                .map_err(|_| LocalDbError::KeyUnavailable("keystore mutex poisoned".to_owned()))?;
            if let Some(existing) = map.get(slot) {
                return Ok(VaultDek::from_bytes(*existing));
            }
        }

        let path = self.salt_path(slot);
        let salt_b64 = if path.exists() {
            std::fs::read_to_string(&path)?.trim().to_owned()
        } else {
            let salt = SaltString::generate(&mut OsRng);
            let s = salt.as_str().to_owned();
            write_restricted_file(&path, s.as_bytes())?;
            s
        };

        let dek = derive_dek_from_passphrase(&self.passphrase, &salt_b64)?;
        let mut raw = *dek.0.expose_secret();
        let mut map = self
            .cache
            .lock()
            .map_err(|_| LocalDbError::KeyUnavailable("keystore mutex poisoned".to_owned()))?;
        map.insert(slot.to_owned(), raw);
        raw.zeroize();
        Ok(dek)
    }

    fn delete_dek(&self, slot: &str) -> Result<(), LocalDbError> {
        if let Ok(mut map) = self.cache.lock()
            && let Some(mut v) = map.remove(slot)
        {
            v.zeroize();
        }
        let path = self.salt_path(slot);
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}

fn write_restricted_file(path: &Path, bytes: &[u8]) -> Result<(), LocalDbError> {
    std::fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Platform bridge trait implemented by Android Keystore JNI bindings when available.
pub trait AndroidKeystoreBridge: Send + Sync {
    /// Reads a hex-encoded 256-bit DEK from Android Keystore if present.
    fn load_dek_hex(&self, slot: &str) -> Result<Option<SecretString>, LocalDbError>;

    /// Stores a hex-encoded 256-bit DEK into Android Keystore.
    fn store_dek_hex(&self, slot: &str, dek_hex: &SecretString) -> Result<(), LocalDbError>;

    /// Deletes a DEK slot from Android Keystore.
    fn delete_dek(&self, slot: &str) -> Result<(), LocalDbError>;
}

/// Fail-closed Android Keystore stub used until a JNI `AndroidKeystoreBridge` is supplied.
///
/// Signals callers to prompt for a `PassphraseKeyProvider` rather than falling back to plaintext.
#[derive(Debug, Default)]
pub struct FailClosedAndroidKeyProvider;

impl DbKeyProvider for FailClosedAndroidKeyProvider {
    fn get_or_create_dek(&self, _slot: &str) -> Result<VaultDek, LocalDbError> {
        Err(LocalDbError::KeyUnavailable(
            "Android Keystore bridge not attached; use PassphraseKeyProvider".to_owned(),
        ))
    }

    fn delete_dek(&self, _slot: &str) -> Result<(), LocalDbError> {
        Ok(())
    }
}

/// Native OS keyring DEK provider backed by Linux Secret Service, Windows Credential Manager,
/// or macOS Keychain.
///
/// Fails closed if the OS keyring daemon is unavailable (zero plaintext fallback per `R-15`).
#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
pub struct OsKeyringProvider {
    service: String,
}

#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
impl OsKeyringProvider {
    /// Creates a provider scoped to the default Hesabix vault service identifier.
    #[must_use]
    pub fn new() -> Self {
        Self {
            service: "ir.hesabix.vault".to_owned(),
        }
    }

    /// Creates a provider scoped to a custom service identifier (useful for isolated tests).
    #[must_use]
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
impl Default for OsKeyringProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(
    feature = "os-keyring",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
impl DbKeyProvider for OsKeyringProvider {
    fn get_or_create_dek(&self, slot: &str) -> Result<VaultDek, LocalDbError> {
        let entry = keyring::Entry::new(&self.service, slot)
            .map_err(|e| LocalDbError::KeyUnavailable(format!("OS keyring entry error: {e}")))?;
        match entry.get_password() {
            Ok(mut hex_str) => {
                let decoded = hex::decode(hex_str.trim()).map_err(|_| {
                    hex_str.zeroize();
                    LocalDbError::KeyUnavailable("corrupt DEK hex in OS keyring".to_owned())
                })?;
                hex_str.zeroize();
                let mut raw: [u8; 32] = decoded.try_into().map_err(|_| {
                    LocalDbError::KeyUnavailable("invalid DEK length in OS keyring".to_owned())
                })?;
                let dek = VaultDek::from_bytes(raw);
                raw.zeroize();
                Ok(dek)
            }
            Err(keyring::Error::NoEntry) => {
                let dek = VaultDek::generate();
                let mut hex_str = dek.to_sqlcipher_hex();
                let res = entry.set_password(&hex_str);
                hex_str.zeroize();
                res.map_err(|e| {
                    LocalDbError::KeyUnavailable(format!("OS keyring store failed: {e}"))
                })?;
                Ok(dek)
            }
            Err(e) => Err(LocalDbError::KeyUnavailable(format!(
                "OS keyring unavailable: {e}"
            ))),
        }
    }

    fn delete_dek(&self, slot: &str) -> Result<(), LocalDbError> {
        let entry = keyring::Entry::new(&self.service, slot)
            .map_err(|e| LocalDbError::KeyUnavailable(format!("OS keyring entry error: {e}")))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(LocalDbError::KeyUnavailable(format!(
                "OS keyring delete failed: {e}"
            ))),
        }
    }
}
