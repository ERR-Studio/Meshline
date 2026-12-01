// SPDX-License-Identifier: GPL-3.0-or-later
//! 封盘与解封本身：回环、错钥、篡改、跨槽位搬用、口令错、目录被拷走。

use crate::vault::{StateKey, Vault, VaultError, format};

#[test]
fn every_state_file_round_trips_through_the_vault() {
    let dir = super::temp("roundtrip");
    let vault = super::vault(&dir);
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
    let dir = super::temp("wrongkey");
    let owner = super::vault(&dir);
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
    let dir = super::temp("tamper");
    let vault = super::vault(&dir);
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
    let dir = super::temp("swap");
    let vault = super::vault(&dir);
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
    let dir = super::temp("passphrase");
    let owner = super::vault(&dir);
    let path = dir.join("contacts.toml");
    owner.publish(&path, b"a contact").expect("publish");

    match Vault::unlock_with_passphrase(&dir, super::TEST_PASSPHRASE_WRONG).err() {
        Some(VaultError::WrongPassphrase { .. }) => {}
        other => panic!("a wrong passphrase must say so, got {other:?}"),
    }
    // 对的口令照常打开。
    let again = Vault::unlock_with_passphrase(&dir, super::TEST_PASSPHRASE).expect("unlock");
    assert_eq!(
        again.read(&path).expect("read").expect("exists"),
        b"a contact"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_copied_data_dir_is_useless_without_the_passphrase() {
    let original = super::temp("copied-from");
    let vault = super::vault(&original);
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
    let copied = super::temp("copied-to");
    for entry in std::fs::read_dir(&original).expect("list").flatten() {
        let path = entry.path();
        std::fs::copy(&path, copied.join(entry.file_name())).expect("copy");
    }
    assert!(Vault::unlock_with_passphrase(&copied, super::TEST_PASSPHRASE_WRONG).is_err());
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
fn a_passphrase_vault_is_refused_when_the_config_asks_for_the_keychain_only() {
    let dir = super::temp("os-only");
    let _ = super::vault(&dir);
    // `keystore = "os"` 的配置不认口令：这份目录绑的是口令，就不该被当成密钥库那份用起来。
    match Vault::unlock_keychain_only(&dir).err() {
        Some(VaultError::Keyring { .. }) => {}
        other => {
            panic!("a passphrase vault must be refused under keystore = \"os\", got {other:?}")
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
