# Research: Encrypted Local Storage (SQLCipher, OS Keystores & Android 16KB Alignment)

## Decision Context

Offline-first Hesabix clients on **Android**, **Windows**, and **Linux** store full financial ledgers, customer/supplier PII, national IDs, bank account/Sheba/card numbers, Sayad check IDs, and unsynced invoice drafts (`ADR-006`). The local store must be **encrypted at rest**, crash-safe under abrupt mobile kills, fast for FTS5 search, and cleanly wipeable on logout/revocation.

## Crate Selection: `bundled-sqlcipher-vendored-openssl` vs SQLite3MC

| Criterion | `rusqlite` + `bundled-sqlcipher-vendored-openssl` *(primary)* | SQLite3MC (custom amalgamation) *(contingency)* |
|---|---|---|
| Cargo ergonomics | First-class feature flag in `rusqlite` / `libsqlite3-sys` (`0.30+`) | Requires custom `libsqlite3-sys` fork or build script wrapper |
| Crypto standard | Industry-standard SQLCipher 4 (AES-256-CBC, HMAC-SHA512 per page, PBKDF2-SHA512) | Multi-cipher amalgamation (AES-GCM/ChaCha20/SQLCipher-compat) |
| Linux build | Reliable; avoids host OpenSSL 1.1 vs 3.x mismatches | Reliable pure C build |
| Windows build | Reliable with MSVC + Perl/NASM available on `windows-latest` CI | Simpler (no OpenSSL dependency) |
| Android build | **Primary risk area**: requires `cargo-ndk` + NDK r27+ with proper OpenSSL target env vars & Perl | Easier cross-compile (no OpenSSL) |
| Binary footprint | Larger (embeds OpenSSL + SQLCipher) | Smaller |

**Decision**: Start with `rusqlite` + `bundled-sqlcipher-vendored-openssl` (per-user/per-business DB file, WAL mode). If Android NDK CI hits persistent OpenSSL build failures, switch to SQLite3MC via a superseding ADR — **never** fall back to plaintext SQLite.

## Mandatory Connection Initialization Sequence

Because SQLCipher reads the key per database connection (and pooling libraries do not automatically re-run setup pragmas on new connections unless hooked), `hesabix-local-db` MUST enforce this exact order on **every opened connection**:

```sql
PRAGMA key = "x'<64-hex-chars-256-bit-DEK>'";
PRAGMA cipher_compatibility = 4;
SELECT count(*) FROM sqlite_master;   -- fails immediately if DEK is wrong or file corrupted
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA secure_delete = ON;            -- zeroes freed pages so deleted PII/records do not linger
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;           -- prevents plaintext temp spill files on disk
```

**Why raw hex `x'...'`?** Passing a raw 256-bit CSPRNG key (`x'...'`) skips SQLCipher's PBKDF2 stretching on every connection open (avoiding 50–300 ms mobile cold-start lag) while preserving full 256-bit cryptographic entropy. When deriving from a user passphrase (headless Linux fallback), run **Argon2id** once on unlock and pass the derived 32-byte key as raw hex `x'...'`.

## Cross-Platform Key Management (`DbKeyProvider`)

One random 256-bit DEK is generated per `(user_id, business_id, device_id)` database:
- **Android**: Hardware-backed AES-256-GCM master key in **Android Keystore** (with optional biometric gate via `BiometricPrompt`); wrapped DEK stored in app-private `noBackupFilesDir` / excluded from Android Auto Backup (`android:allowBackup="false"`).
- **Windows**: **DPAPI** (`CryptProtectData` scoped to current OS user) or Windows Credential Manager; DB stored under `%LOCALAPPDATA%\Hesabix\vault\`.
- **Linux**: **Secret Service / KWallet** via D-Bus (`oo7` / `keyring`); DB stored under `$XDG_DATA_HOME/hesabix/vault/` with mode `0700` dir / `0600` files. If no keyring daemon is available (e.g., headless tiling WM), require a user-entered **local app passphrase** (Argon2id-derived key) — **never** write an unencrypted key file next to the database.

## Android 16KB Page Size Alignment

Google Play mandates **16KB memory page-size alignment** for native `.so` libraries on Android 15+. CI builds MUST use **Android NDK r27+** with `-Wl,-z,max-page-size=16384` (verified with `readelf -l` and `zipalign -c -P 16 4` in Plan 010).

## Primary Sources

- `rusqlite` / `libsqlite3-sys` SQLCipher features: `https://github.com/rusqlite/rusqlite`, `https://docs.rs/libsqlite3-sys/` (`bundled-sqlcipher`, `bundled-sqlcipher-vendored-openssl`).
- SQLCipher 16KB Android page size guidance: `https://www.zetetic.net/`.
- RustSec SQLite/SQLCipher advisories: `https://rustsec.org/` (WAL uninitialized-memory disclosure tracking for `sqlcipher-src` / `libsqlite3-sys`).
- `cargo-ndk` Android cross-compilation: `https://crates.io/crates/cargo-ndk`.
- Upstream `hesabix/arc`: confirms no existing local DB in `hesabixUI/hesabix_ui/pubspec.yaml` (only `shared_preferences` and `flutter_secure_storage`).

## Semantic Traps & Pitfalls

1. **Setting `PRAGMA key` after `PRAGMA journal_mode = WAL`**: Fails with `file is not a database` or silently initializes an incompatible header; `PRAGMA key` MUST be statement #1.
2. **Using SQLite `REAL` for money**: Corrupts decimal cents/rials via IEEE-754. Store normalized decimal strings (`TEXT`) and compute math exclusively in `rust_decimal::Decimal`.
3. **Temp-file plaintext spill**: Complex `ORDER BY`/`GROUP BY` queries without `PRAGMA temp_store = MEMORY` can spill decrypted rows to `/tmp` or `%TEMP%`.
4. **WAL/SHM leftover files on logout**: Deleting only `vault.db` leaves `vault.db-wal` and `vault.db-shm` containing recent decrypted/encrypted deltas. Always checkpoint/close all handles, overwrite/delete `.db`, `.db-wal`, `.db-shm`, and delete the OS keystore DEK.
5. **Android Auto Backup / Cloud Backup leakage**: Leaving `android:allowBackup="true"` can upload encrypted DB files (or worse, preferences) to Google Drive without device keystore continuity. Set `allowBackup="false"` and exclude vault paths in `data_extraction_rules.xml`.
6. **RustSec WAL advisories**: Pin `rusqlite`/`libsqlite3-sys` to patched versions and run `cargo audit` on every PR so upstream SQLCipher/SQLite C fixes are picked up promptly.
7. **Single-writer SQLite lock contention**: Isolate all DB writes behind a dedicated serialized writer handle/actor while allowing bounded concurrent WAL readers, so UI frames and background sync never block on `SQLITE_BUSY`.
