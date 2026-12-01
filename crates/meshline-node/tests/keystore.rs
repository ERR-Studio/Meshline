// SPDX-License-Identifier: GPL-3.0-or-later
//! 身份落盘的三条硬规则：0600、缺失即报错、种子可重现。
//!
//! 这些是启动路径上的检查，所以用真实的 `Node::start` 验证，而不是只测 `Keystore` 的私有方法。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::RoleName;
use support::Workspace;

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

#[test]
fn a_created_keystore_is_0600_and_reopens_to_the_same_identity() {
    let workspace = Workspace::new();
    let path = workspace.keystore("solo");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&path)
        .expect("the keystore exists")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "the keystore is created private");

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
