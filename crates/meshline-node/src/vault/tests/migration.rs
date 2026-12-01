// SPDX-License-Identifier: GPL-3.0-or-later
//! 明文迁移：保留每一条记录、可重复跑、失败时原文件仍在、孤儿密文不换钥匙。

use crate::vault::{Plan, Vault, VaultError, format, migrate};

#[test]
fn migrating_plaintext_preserves_every_file_and_is_idempotent() {
    let dir = super::temp("migrate");
    let vault = super::vault(&dir);
    let keystore = dir.join("identity.key");
    let contacts = dir.join("contacts.toml");
    std::fs::write(&keystore, b"schema_version = 1\n").expect("plaintext keystore");
    std::fs::write(&contacts, b"[[contact]]\nname = \"peer\"\n").expect("plaintext contacts");
    for (subdir, name) in [("groups", "4f2a.group"), ("channels", "9b1c.channel")] {
        std::fs::create_dir_all(dir.join(subdir)).expect("state dir");
        std::fs::write(dir.join(subdir).join(name), b"state").expect("plaintext state");
    }
    let plan = Plan {
        keystore: keystore.clone(),
        contacts: Some(contacts.clone()),
        data_dir: dir.clone(),
    };

    assert_eq!(migrate(vault.key(), &plan).expect("migrate"), 4);
    assert_eq!(
        vault.read(&keystore).expect("read").expect("exists"),
        b"schema_version = 1\n"
    );
    assert_eq!(
        vault.read(&contacts).expect("read").expect("exists"),
        b"[[contact]]\nname = \"peer\"\n"
    );
    assert_eq!(
        vault
            .read(&dir.join("groups/4f2a.group"))
            .expect("read")
            .expect("exists"),
        b"state"
    );
    assert!(format::is_sealed(&std::fs::read(&keystore).expect("read")));
    // 第二遍什么都不用做。
    assert_eq!(migrate(vault.key(), &plan).expect("migrate again"), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_migration_leaves_the_original_readable() {
    let dir = super::temp("migrate-fail");
    let vault = super::vault(&dir);
    let keystore = dir.join("identity.key");
    std::fs::write(&keystore, b"schema_version = 1\n").expect("plaintext keystore");
    // `groups` 是一个普通文件：列目录会失败，迁移停在这一步。
    std::fs::write(dir.join("groups"), b"not a directory").expect("blocker");
    let plan = Plan {
        keystore: keystore.clone(),
        contacts: None,
        data_dir: dir.clone(),
    };

    assert!(migrate(vault.key(), &plan).is_err());
    // 密钥文件已经换好了，仍然读得出来；失败的是目录，没有留下半份文件。
    assert_eq!(
        vault.read(&keystore).expect("read").expect("exists"),
        b"schema_version = 1\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sealed_state_without_metadata_never_mints_a_new_key() {
    let dir = super::temp("orphan");
    let vault = super::vault(&dir);
    vault
        .publish(&dir.join("4f2a.group"), b"state")
        .expect("publish");
    std::fs::remove_file(dir.join("vault.toml")).expect("drop the metadata");

    match Vault::unlock(&dir).err() {
        Some(VaultError::MetadataMissing { .. }) => {}
        other => panic!("orphan ciphertext must not be re-keyed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
