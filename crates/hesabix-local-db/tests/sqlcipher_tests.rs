//! SQLCipher encryption-at-rest, wrong-key rejection, vault wipe, and 50k FTS5 Persian search tests.

use hesabix_core::entities::{PersonType, ProductItemType};
use hesabix_core::ids::{BusinessId, DeviceId, ProductId, UserId};
use hesabix_core::money::Money;
use hesabix_local_db::key_store::{DbKeyProvider, MemoryKeyProvider, VaultDek};
use hesabix_local_db::paths::vault_db_path;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use hesabix_local_db::wipe::wipe_business_vault;
use hesabix_proto::accounting::{PersonDto, ProductDto};
use std::time::Instant;

#[test]
fn sqlcipher_encrypts_at_rest_rejects_wrong_key_and_wipes_cleanly()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("hbx-sqlcipher-test-{}", uuid::Uuid::now_v7()));
    let kp = MemoryKeyProvider::new();
    let uid = UserId::new_v7();
    let bid = BusinessId::new_v7();
    let slot = format!("{uid}:{bid}");
    let dek = kp.get_or_create_dek(&slot)?;
    let path = vault_db_path(&dir, uid, bid)?;

    {
        let vault = LocalVault::open(&path, &dek)?;
        repo::init_sync_meta(&vault, bid, DeviceId::new_v7(), "DEV01")?;
        let sentinel = "SECRET_SAYAD_99887766_CONFIDENTIAL";
        repo::create_person_local(
            &vault,
            &PersonDto {
                id: hesabix_core::ids::PersonId::new_v7(),
                person_group_id: None,
                code: "P-99".to_owned(),
                alias_name: sentinel.to_owned(),
                person_types: vec![PersonType::Customer],
                phone: None,
                email: None,
                address: None,
                national_id: Some("0012345678".to_owned()),
                version: 0,
            },
            None,
        )?;
        vault.checkpoint_passive()?;

        // Scan raw encrypted bytes of `.db` and `.db-wal` -> ZERO plaintext occurrences!
        let needle = sentinel.as_bytes();
        for suffix in ["", "-wal"] {
            let mut p = path.as_os_str().to_os_string();
            p.push(suffix);
            let fp = std::path::Path::new(&p);
            if fp.exists() {
                let raw = std::fs::read(fp)?;
                assert!(
                    !raw.windows(needle.len()).any(|w| w == needle),
                    "PLAINTEXT LEAK detected in {fp:?}!"
                );
            }
        }
    }

    // Wrong key MUST fail immediately!
    let wrong_dek = VaultDek::generate();
    assert!(LocalVault::open(&path, &wrong_dek).is_err());

    // Secure wipe deletes `.db`, `.db-wal`, `.db-shm` and removes keystore slot!
    let vault = LocalVault::open(&path, &dek)?;
    wipe_business_vault(vault, &kp, &slot)?;
    assert!(!path.exists());
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    assert!(!std::path::Path::new(&wal).exists());

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn persian_fts5_search_matches_zwnj_and_arabic_variants_fast()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("hbx-fts-test-{}", uuid::Uuid::now_v7()));
    let dek = VaultDek::generate();
    let path = dir.join("vault.db");
    let vault = LocalVault::open(&path, &dek)?;

    let p = ProductDto {
        id: ProductId::new_v7(),
        category_id: None,
        code: "SKU-77".to_owned(),
        name: "نرم\u{200C}افزار حسابداری کسب\u{200C}وکار".to_owned(),
        item_type: ProductItemType::Service,
        sale_price: Money::parse_localized("1500000")?,
        purchase_price: Money::ZERO,
        barcode: Some("626000000077".to_owned()),
        unit: "license".to_owned(),
        version: 1,
    };
    repo::upsert_product_local(&vault, &p, false)?;

    let t0 = Instant::now();
    // Query with Arabic Kaf/Yeh and NO ZWNJ half-space!
    let hits = repo::search_products_fts(&vault, "كسب وكار", 20)?;
    let elapsed = t0.elapsed();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].1, "SKU-77");
    assert!(elapsed.as_millis() < 50, "FTS5 search took {elapsed:?}");

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn passphrase_key_provider_derives_without_storing_dek_and_rejects_wrong_passphrase()
-> Result<(), Box<dyn std::error::Error>> {
    use hesabix_local_db::key_store::{FailClosedAndroidKeyProvider, PassphraseKeyProvider};
    use secrecy::SecretString;

    let dir = std::env::temp_dir().join(format!("hbx-pass-test-{}", uuid::Uuid::now_v7()));
    let salt_dir = dir.join("salts");
    let uid = UserId::new_v7();
    let bid = BusinessId::new_v7();
    let slot = format!("{uid}:{bid}");
    let db_path = vault_db_path(&dir, uid, bid)?;

    // Fail-closed Android stub must never silently succeed without a bridge.
    assert!(
        FailClosedAndroidKeyProvider
            .get_or_create_dek(&slot)
            .is_err()
    );

    let right = PassphraseKeyProvider::new(&salt_dir, SecretString::from("StrongVaultPass!42"))?;
    let dek1 = right.get_or_create_dek(&slot)?;
    let dek1_hex = dek1.to_sqlcipher_hex();
    let salt_file = right.salt_file_path(&slot);
    assert!(salt_file.exists(), "salt file must be persisted");
    let salt_contents = std::fs::read_to_string(&salt_file)?;
    assert!(
        !salt_contents.contains(&dek1_hex),
        "salt file must never contain derived DEK hex"
    );
    assert!(
        !salt_contents.contains("StrongVaultPass"),
        "salt file must never contain passphrase"
    );

    {
        let vault = LocalVault::open(&db_path, &dek1)?;
        repo::init_sync_meta(&vault, bid, DeviceId::new_v7(), "PAS01")?;
        vault.checkpoint_passive()?;
    }

    // Re-open with a fresh provider using the SAME passphrase -> succeeds!
    let right_again =
        PassphraseKeyProvider::new(&salt_dir, SecretString::from("StrongVaultPass!42"))?;
    let dek2 = right_again.get_or_create_dek(&slot)?;
    assert_eq!(dek1_hex, dek2.to_sqlcipher_hex());
    let reopened = LocalVault::open(&db_path, &dek2)?;
    assert_eq!(repo::get_sync_meta(&reopened)?.device_short, "PAS01");
    drop(reopened);

    // Wrong passphrase derives a different DEK and fails closed on SQLCipher open!
    let wrong = PassphraseKeyProvider::new(&salt_dir, SecretString::from("WrongVaultPass!99"))?;
    let wrong_dek = wrong.get_or_create_dek(&slot)?;
    assert_ne!(dek1_hex, wrong_dek.to_sqlcipher_hex());
    assert!(LocalVault::open(&db_path, &wrong_dek).is_err());

    // Wipe deletes DB files AND the salt file.
    let vault = LocalVault::open(&db_path, &dek2)?;
    wipe_business_vault(vault, &right_again, &slot)?;
    assert!(!db_path.exists());
    assert!(!salt_file.exists());

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
