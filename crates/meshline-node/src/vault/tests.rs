//! 落盘加密的四件事：每份状态文件都能原样读回；拿错钥匙或被改过的文件一律失败；口令错了要能
//! 和「文件坏了」分开；明文迁移保留每一条记录、可以重复跑、失败时原文件仍在。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::VaultError;
use super::format;
use super::{Plan, StateKey, Vault, migrate};

/// 测试专用口令：明显是合成的，不是任何人可能在用的口令。
const TEST_PASSPHRASE: &str = "meshline-test-only-passphrase-1";

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "meshline-vault-{}-{}-{name}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn vault(dir: &Path) -> Vault {
    Vault::provision_with_passphrase(dir, TEST_PASSPHRASE).expect("a vault is provisioned")
}

#[test]
fn every_state_file_round_trips_through_the_vault() {
    let dir = temp("roundtrip");
    let vault = vault(&dir);
    let states = [
        (
            "identity.key",
            b"schema_version = 1\nidentity_seed = \"...\"\n".to_vec(),
        ),
        ("contacts.toml", b"[[contact]]\nname = \"peer\"\n".to_vec()),
        ("4f2a.group", vec![9_u8; 512]),
        ("9b1c.channel", vec![3_u8; 64]),
        ("direct-77.log", Vec::new()),
    ];
    for (name, plaintext) in &states {
        let path = dir.join(name);
        vault.publish(&path, plaintext).expect("publish");
        let read = vault.read(&path).expect("read").expect("the file exists");
        assert_eq!(&read, plaintext, "{name} round-trips");
        let on_disk = std::fs::read(&path).expect("the file exists");
        assert!(format::is_sealed(&on_disk), "{name} is sealed on disk");
        assert!(
            !on_disk
                .windows(plaintext.len().max(1))
                .any(|window| window == plaintext.as_slice()),
            "{name} carries no plaintext"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wrong_key_fails_closed() {
    let dir = temp("wrongkey");
    let owner = vault(&dir);
    let path = dir.join("history.log");
    owner
        .publish(&path, b"a message nobody else may read")
        .expect("publish");

    let stranger = Vault::with_key(&dir, StateKey::from_bytes([0x5a; StateKey::LEN]));
    match stranger.read(&path) {
        Err(VaultError::Tampered { .. }) => {}
        other => panic!("a wrong key must fail closed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_tampered_file_fails_closed_with_its_own_error() {
    let dir = temp("tamper");
    let vault = vault(&dir);
    let path = dir.join("9b1c.channel");
    vault.publish(&path, b"owner=alice").expect("publish");
    let mut bytes = std::fs::read(&path).expect("read the sealed file");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    std::fs::write(&path, &bytes).expect("write the flipped byte");

    match vault.read(&path) {
        Err(VaultError::Tampered { .. }) => {}
        other => panic!("a tampered file must fail closed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_ciphertext_cannot_be_moved_to_another_slot() {
    let dir = temp("swap");
    let vault = vault(&dir);
    let group = dir.join("4f2a.group");
    let channel = dir.join("4f2a.channel");
    vault.publish(&group, b"group state").expect("publish");
    let stolen = std::fs::read(&group).expect("read");
    std::fs::write(&channel, stolen).expect("write the moved ciphertext");

    match vault.read(&channel) {
        Err(VaultError::Tampered { .. }) => {}
        other => panic!("a moved ciphertext must not open, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wrong_passphrase_is_not_reported_as_corruption() {
    let dir = temp("passphrase");
    let owner = vault(&dir);
    let path = dir.join("contacts.toml");
    owner.publish(&path, b"a contact").expect("publish");

    match Vault::unlock_with_passphrase(&dir, "meshline-test-only-passphrase-2").err() {
        Some(VaultError::WrongPassphrase { .. }) => {}
        other => panic!("a wrong passphrase must say so, got {other:?}"),
    }
    // 对的口令照常打开。
    let again = Vault::unlock_with_passphrase(&dir, TEST_PASSPHRASE).expect("unlock");
    assert_eq!(
        again.read(&path).expect("read").expect("exists"),
        b"a contact"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_copied_data_dir_is_useless_without_the_passphrase() {
    let original = temp("copied-from");
    let vault = vault(&original);
    for (name, kind) in [
        ("direct-1.log", "history"),
        ("4f2a.group", "group"),
        ("9b1c.channel", "channel"),
    ] {
        vault
            .publish(&original.join(name), kind.as_bytes())
            .expect("publish");
    }
    // 整目录拷到别处：vault.toml 一起带走。
    let copied = temp("copied-to");
    for entry in std::fs::read_dir(&original).expect("list").flatten() {
        let path = entry.path();
        std::fs::copy(&path, copied.join(entry.file_name())).expect("copy");
    }
    assert!(Vault::unlock_with_passphrase(&copied, "meshline-test-only-passphrase-3").is_err());
    // 就算攻击者跳过口令，随便拿一把钥匙来也读不出这三份状态。
    let stranger = Vault::with_key(&copied, StateKey::from_bytes([0x11; StateKey::LEN]));
    for name in ["direct-1.log", "4f2a.group", "9b1c.channel"] {
        assert!(
            stranger.read(&copied.join(name)).is_err(),
            "{name} must not open on another machine"
        );
    }
    let _ = std::fs::remove_dir_all(&original);
    let _ = std::fs::remove_dir_all(&copied);
}

#[test]
fn migrating_plaintext_preserves_every_file_and_is_idempotent() {
    let dir = temp("migrate");
    let vault = vault(&dir);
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
    let dir = temp("migrate-fail");
    let vault = vault(&dir);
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
    let dir = temp("orphan");
    let vault = vault(&dir);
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
