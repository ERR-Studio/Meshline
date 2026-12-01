// SPDX-License-Identifier: GPL-3.0-or-later
//! 非终端解锁：口令由调用方给（`--passphrase-fd`、systemd 凭据、界面），节点不弹终端提示。
//!
//! 要验证的是两件事：同一个口令拿到的确实是同一把设备密钥；错误口令在原路径上仍是
//! [`VaultError::WrongPassphrase`]，不会变成「读文件描述符失败」这种传输细节。

mod support;

use meshline_node::config::RoleName;
use meshline_node::error::NodeError;
use meshline_node::keystore::Keystore;
use meshline_node::vault::VaultError;
use meshline_node::vault::source::Source;
use meshline_node::{Node, NodeConfig};

const RIGHT: &str = "meshline-test-only-passphrase-1";
const WRONG: &str = "meshline-test-only-passphrase-2";

#[tokio::test]
async fn a_supplied_passphrase_opens_the_vault_and_a_wrong_one_is_wrong_passphrase() {
    let workspace = support::Workspace::new();
    let path = workspace.config("supplied", &[RoleName::Client], false, false);
    let config = NodeConfig::load(&path).expect("the config loads");
    let _ = workspace.vault("supplied");
    let probe = workspace.path().join("supplied/probe.txt");

    let vault = Node::unlock_vault_for_init_with_passphrase(&config, RIGHT)
        .expect("the supplied passphrase opens the vault");
    vault.publish(&probe, b"probe").expect("the vault writes");
    assert!(
        workspace
            .vault("supplied")
            .read(&probe)
            .expect("the vault reads")
            .is_some(),
        "同一把设备密钥：终端那条路读到的是同一条记录"
    );

    let Err(error) = Node::unlock_vault_for_init_with_passphrase(&config, WRONG) else {
        panic!("a wrong passphrase must not open the vault");
    };
    assert!(
        matches!(error, NodeError::Vault(VaultError::WrongPassphrase { .. })),
        "expected WrongPassphrase, got {error}"
    );

    // 启动入口把错误原样往上抛：CLI 与界面看到的是同一个 `WrongPassphrase`。身份文件先按
    // `init-keystore` 的方式造出来，否则「缺身份」会先于口令被判出来（那是更根本的原因）。
    let key_path = config
        .node
        .key_path()
        .expect("the config names a keystore path");
    Keystore::create(&vault, &key_path, "supplied", meshline_node::node::now_ms())
        .expect("the identity is created");
    let Err(error) = Node::start_with_passphrase(&path, WRONG).await else {
        panic!("a wrong passphrase must not start a node");
    };
    assert!(
        matches!(error, NodeError::Vault(VaultError::WrongPassphrase { .. })),
        "expected WrongPassphrase, got {error}"
    );

    // 界面的入口与 fd 的入口共用同一个枚举。
    let _ = Source::Supplied(RIGHT);
}
