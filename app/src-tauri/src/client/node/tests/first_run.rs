// SPDX-License-Identifier: GPL-3.0-or-later
//! 第一次启动的两种形状：目录里还没有状态库（问口令），以及有状态库但没有身份（缺密钥）。
//!
//! 这两件事在界面上是两屏，所以在这里也分开钉住：把「缺状态库」报成「节点起不来」，界面就不会
//! 进解锁屏，那句本该建库的口令也就永远没人设得出来。

use super::Dir;
use crate::client::api::ClientApi;
use crate::client::errors::ClientApiErrorKind;
use crate::client::node::NodeClientApi;
use crate::client::startup::Provenance;

#[test]
fn a_config_without_a_vault_asks_for_the_first_passphrase() {
    // 安装之后的第一次启动：配置在、状态库还没建。界面要的是「锁着 → 问口令」这一条——报成
    // 「节点起不来」的话它不进解锁屏，那句口令就永远没人设得出来。
    let dir = Dir::new();
    let client = NodeClientApi::with_config(dir.config());

    let startup = client
        .startup()
        .expect("the role snapshot is still readable");
    assert_eq!(startup.provenance, Provenance::Unavailable);
    assert!(!startup.node.running);
    assert_eq!(
        startup.node.failure_kind,
        Some(ClientApiErrorKind::VaultLocked)
    );
    assert!(
        startup.node.vault_setup,
        "the first passphrase sets the vault"
    );
    let failure = startup.node.failure.expect("the reason is carried");
    assert!(failure.contains("口令"), "{failure}");
    assert_eq!(startup.stand_ins, vec!["IncentiveClientStandIn".to_owned()]);

    // 关键：不是空列表，而是一条真原因。
    let error = client
        .conversations()
        .expect_err("no node means no conversations");
    assert_eq!(error.kind, ClientApiErrorKind::VaultLocked);
}

#[test]
fn a_missing_identity_on_an_existing_vault_is_reported_as_node_unavailable() {
    // 状态库在、身份文件不在（升级上来的目录，或 identity.key 被删了）。这不是「锁着」：
    // 重输口令不会造出一把身份，界面要看到的是「缺密钥、去建一份」。
    let dir = Dir::new();
    let path = dir.config();
    meshline_node::vault::Vault::provision_with_passphrase(&dir.0, "test-only-passphrase")
        .expect("provision the vault without an identity");

    let client = NodeClientApi::with_config(path);
    let startup = client
        .startup()
        .expect("the role snapshot is still readable");
    assert_eq!(startup.provenance, Provenance::Unavailable);
    assert_eq!(
        startup.node.failure_kind,
        Some(ClientApiErrorKind::NodeUnavailable)
    );
    let failure = startup.node.failure.expect("the reason is carried");
    assert!(failure.contains("init-keystore"), "{failure}");
}

#[test]
fn a_directory_whose_metadata_was_lost_is_not_offered_as_a_first_run() {
    // 元数据丢了、密文还在：这一屏如果让人设口令，那句口令会生成一把新钥匙，把已有的密文
    // 永久锁死。外壳必须把这种目录报成起不来，而不是报成「还没建库」。
    let dir = Dir::new();
    let path = dir.config();
    let vault =
        meshline_node::vault::Vault::provision_with_passphrase(&dir.0, "test-only-passphrase")
            .expect("provision the vault");
    vault
        .publish(&dir.0.join("sealed-state"), b"what the old key protected")
        .expect("write sealed state");
    std::fs::remove_file(dir.0.join("vault.toml")).expect("lose the metadata");

    let client = NodeClientApi::with_config(path);
    let startup = client
        .startup()
        .expect("the role snapshot is still readable");
    assert!(!startup.node.running);
    assert!(
        !startup.node.vault_setup,
        "a directory with sealed state is never offered the setup screen"
    );
}
