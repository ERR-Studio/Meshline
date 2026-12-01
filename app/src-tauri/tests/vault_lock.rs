// SPDX-License-Identifier: GPL-3.0-or-later
//! 桌面端遇到的两种「打不开」：钥匙不对，和文件变了。
//!
//! 第一类要问一次口令、可以重输；第二类重输一百次也打不开，界面必须说成另一件事。这两条都在
//! `app/src-tauri` 这一侧成立（节点自己只说 `WrongPassphrase` / `Tampered`），所以测试也放在这里。

mod support;

use std::path::Path;

use meshline_app::client::NodeClientApi;
use meshline_app::client::api::{ClientApi, ClientApiErrorKind};
use meshline_app::client::startup::Provenance;
use support::NodeDir;

/// 翻掉密文的最后一个字节：这是「文件被改过」（tag 不再校验），不是「口令不对」。
fn flip_last_byte(path: &Path) {
    let mut bytes = std::fs::read(path).expect("read the sealed state file");
    let last = bytes.len().checked_sub(1).expect("a sealed file has bytes");
    bytes[last] ^= 0xff;
    std::fs::write(path, bytes).expect("write the tampered file back");
}

#[test]
fn a_locked_vault_asks_for_a_passphrase_and_opens_with_it() {
    let _slot = support::slot();
    let dir = NodeDir::new("vault-lock");
    let client = NodeClientApi::with_config(dir.prepare());

    // 起不来，但不是「坏了」：快照把类别也带出来，界面据此问口令而不是显示启动错误。
    let startup = client
        .startup()
        .expect("the role snapshot is still readable");
    assert!(!startup.node.running);
    assert_eq!(startup.provenance, Provenance::Unavailable);
    assert_eq!(
        startup.node.failure_kind,
        Some(ClientApiErrorKind::VaultLocked)
    );

    // 口令不对是可以重输的那一类。
    let wrong = client
        .unlock("certainly-not-the-test-passphrase")
        .expect_err("a wrong passphrase must not open the vault");
    assert_eq!(wrong.kind, ClientApiErrorKind::VaultLocked);
    // 口令本身不进失败值：界面把它原样显示出来，所以这里不能有任何副本。
    assert!(!wrong.detail.contains("certainly-not-the-test-passphrase"));

    // 对的口令交一次，节点随后就能起来。
    client
        .unlock(support::PASSPHRASE)
        .expect("the right passphrase opens the vault");
    let after = client.startup().expect("snapshot after unlocking");
    assert!(after.node.running);
    assert_eq!(after.node.failure_kind, None);
}

#[test]
fn a_tampered_state_file_is_not_reported_as_a_wrong_passphrase() {
    let _slot = support::slot();
    let dir = NodeDir::new("vault-tampered");
    let config = dir.prepare();
    let data_dir = config
        .parent()
        .expect("the config sits in the node's data directory")
        .to_path_buf();
    flip_last_byte(&data_dir.join("identity.key"));

    let client = NodeClientApi::with_config(config);
    // 口令本身是对的：`vault.toml` 的检查值还过得去，坏的是身份文件那份密文。
    client
        .unlock(support::PASSPHRASE)
        .expect("the metadata still authenticates");

    let startup = client
        .startup()
        .expect("the role snapshot is still readable");
    assert!(!startup.node.running);
    assert_eq!(
        startup.node.failure_kind,
        Some(ClientApiErrorKind::VaultTampered)
    );
    let failure = startup.node.failure.expect("the reason is carried");
    assert!(failure.contains("identity.key"), "{failure}");
    assert!(!failure.contains("init-keystore"), "{failure}");
}

#[test]
fn a_directory_without_metadata_is_reported_as_a_first_passphrase() {
    let _slot = support::slot();
    let dir = NodeDir::new("vault-legacy");
    let config = dir.prepare();
    let data_dir = config
        .parent()
        .expect("the config sits in the node's data directory")
        .to_path_buf();
    // 加密之前那一版留下的目录：身份文件是明文，`vault.toml` 还没有。解锁这一步只看这两件事。
    std::fs::remove_file(data_dir.join("vault.toml")).expect("drop the metadata");
    std::fs::write(
        data_dir.join("identity.key"),
        b"a plaintext identity written before the vault existed\n",
    )
    .expect("write a legacy identity");

    let client = NodeClientApi::with_config(config);
    let startup = client
        .startup()
        .expect("the role snapshot is still readable");
    assert_eq!(
        startup.node.failure_kind,
        Some(ClientApiErrorKind::VaultLocked)
    );
    // 这一条是界面问两遍口令的依据：这里给的口令会**成为**状态库的口令。
    assert!(startup.node.vault_setup);

    client
        .unlock(support::PASSPHRASE)
        .expect("the first passphrase creates the vault");
    let after = client.startup().expect("snapshot after provisioning");
    assert!(
        !after.node.vault_setup,
        "the vault exists now; this is no longer setup"
    );
}
