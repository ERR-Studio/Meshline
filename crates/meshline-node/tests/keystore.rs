// SPDX-License-Identifier: GPL-3.0-or-later
//! 身份落盘的三条硬规则：0600、缺失即报错、种子可重现。
//!
//! 这些是启动路径上的检查，所以用真实的 `Node::start` 验证，而不是只测 `Keystore` 的私有方法。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::RoleName;
use support::Workspace;

/// 权限过宽的密钥文件在启动时被拒绝。
///
/// 只在 Unix 上成立：这条规则的前提是 POSIX 权限位，Windows 没有与之对应的概念，`permissions_mode`
/// 在那边恒返回 0600（`keystore/file.rs`），也就是**不做校验**——一份 ACL 上人人可读的密钥文件在
/// Windows 上会被接受。这是已记录的欠账，不是这条测试能覆盖的东西：Windows 的等价校验要读 ACL，
/// 需要平台绑定，尚未接入。
#[cfg(unix)]
#[tokio::test]
async fn a_world_readable_keystore_is_refused() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let config = workspace.config("solo", &[RoleName::Client], false, false);
        let key_path = workspace.keystore("solo");

        // 打开组与其他人的读权限，模拟一次手滑的 chmod。
        let mut permissions = std::fs::metadata(&key_path)
            .expect("the keystore exists")
            .permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o644);
        std::fs::set_permissions(&key_path, permissions).expect("chmod the keystore");

        let error = match Node::start_with_vault(&config, workspace.vault("solo"), None).await {
            Ok(_) => panic!("a world-readable keystore must be refused"),
            Err(error) => error,
        };
        let message = error.to_string();
        assert!(message.contains("mode"), "{message}");
        assert!(message.contains("chmod 600"), "{message}");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_missing_keystore_is_an_error_instead_of_a_new_identity() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let workspace = Workspace::new();
        let config = workspace.config("solo", &[RoleName::Client], false, false);

        let error = match Node::start_with_vault(&config, workspace.vault("solo"), None).await {
            Ok(_) => panic!("a missing keystore must not mint an identity"),
            Err(error) => error,
        };
        let message = error.to_string();
        assert!(message.contains("does not exist"), "{message}");
        assert!(message.contains("init-keystore"), "{message}");
        assert!(
            !workspace.path().join("solo").join("identity.key").exists(),
            "no key material was minted behind the operator's back"
        );
    })
    .await
    .expect("bounded");
}

/// 新建的密钥文件是 0600。
///
/// 与下面那条重开身份的测试分开：这一条问的是权限位，那条问的是种子可重现。Windows 上没有权限位
/// （见 `a_world_readable_keystore_is_refused` 的说明），所以只有这一条按平台分叉，可重现性两端都测。
#[cfg(unix)]
#[test]
fn a_created_keystore_is_0600() {
    let workspace = Workspace::new();
    let path = workspace.keystore("solo");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&path)
        .expect("the keystore exists")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "the keystore is created private");
}

#[test]
fn a_created_keystore_reopens_to_the_same_identity() {
    let workspace = Workspace::new();
    let path = workspace.keystore("solo");

    let vault = workspace.vault("solo");
    let first = meshline_node::keystore::Keystore::open(&vault, &path).expect("opens");
    let second = meshline_node::keystore::Keystore::open(&vault, &path).expect("opens again");
    assert_eq!(first.identity().id(), second.identity().id());
    assert_eq!(
        first.authorization().expect("authorization").signature(),
        second.authorization().expect("authorization").signature(),
        "the device authorization is rebuilt byte-identically"
    );
    assert_eq!(first.node_seed(), second.node_seed());
}
