// SPDX-License-Identifier: GPL-3.0-or-later
//! 落盘加密在节点这一层的两件事：
//!
//! 1. 旧版本留下的明文状态，在升级之后的第一次启动里被封盘，身份与历史都还在。
//! 2. 一份被复制的 `data_dir` 里没有消息正文的明文，也没有哪条路能在没有口令的情况下读回它。

mod support;

use std::path::Path;
use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::RoleName;
use meshline_node::conversation::ConversationRef;
use meshline_node::vault::{StateKey, Vault};
use support::{Pair, eventually, session};

const BUDGET: Duration = Duration::from_secs(90);

/// 旧版本 `identity.key` 的明文形状：只写种子，没有任何可直接使用的签名密钥。
fn write_plaintext_keystore(path: &Path) {
    let text = format!(
        "schema_version = 1\n\
         identity_seed = \"{}\"\n\
         device_seed = \"{}\"\n\
         node_seed = \"{}\"\n\
         device_label = \"legacy\"\n\
         device_issued_at_ms = 0\n\
         device_nonce = \"{}\"\n",
        "11".repeat(32),
        "22".repeat(32),
        "33".repeat(32),
        "44".repeat(16),
    );
    std::fs::write(path, text).expect("write a plaintext keystore");
    // 0600 只在 Unix 上成立；Windows 上那份明文文件就用默认 ACL（与本 crate 的 0600 欠账同一处）。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("chmod 600");
    }
}

#[tokio::test]
async fn plaintext_state_is_sealed_on_the_first_start_and_the_identity_survives() {
    tokio::time::timeout(BUDGET, async {
        let workspace = support::Workspace::new();
        let config = workspace.config("legacy", &[RoleName::Client], false, false);
        let key_path = workspace.path().join("legacy/identity.key");
        write_plaintext_keystore(&key_path);
        let plaintext = std::fs::read(&key_path).expect("the legacy keystore exists");

        let node = Node::start_with_vault(&config, workspace.vault("legacy"), None)
            .await
            .expect("the upgraded node starts on the legacy data directory");
        let identity = node.identity();
        node.shutdown().await.expect("clean shutdown");

        let sealed = std::fs::read(&key_path).expect("the keystore is still there");
        assert!(
            sealed.starts_with(b"MSHLVLT1"),
            "the keystore is sealed now"
        );
        assert!(
            !sealed.windows(16).any(|window| window == &plaintext[..16]),
            "no plaintext survived at the head of the file"
        );

        // 第二次启动读的是同一份密文：身份不变，迁移不再动任何东西。
        let again = Node::start_with_vault(&config, workspace.vault("legacy"), None)
            .await
            .expect("the node restarts from the sealed keystore");
        assert_eq!(
            again.identity(),
            identity,
            "the identity survived the migration"
        );
        again.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_first_passphrase_provisions_a_vault_for_a_legacy_profile() {
    tokio::time::timeout(BUDGET, async {
        // 升级上来的老配置：明文身份文件、没有 vault.toml，本机也没有可用的 OS 密钥库。
        let workspace = support::Workspace::new();
        let config = workspace.config("legacy", &[RoleName::Client], false, false);
        let dir = workspace.path().join("legacy");
        write_plaintext_keystore(&dir.join("identity.key"));
        assert!(!dir.join("vault.toml").exists());

        let vault =
            Vault::unlock_or_provision_with_passphrase(&dir, "meshline-test-only-passphrase-1")
                .expect("the first passphrase provisions the vault");
        assert!(dir.join("vault.toml").exists(), "metadata is written");
        let node = Node::start_with_vault(&config, vault, None)
            .await
            .expect("the node starts and seals the legacy state");
        let identity = node.identity();
        node.shutdown().await.expect("clean shutdown");

        let again = Vault::unlock_with_passphrase(&dir, "meshline-test-only-passphrase-1")
            .expect("the same passphrase opens the vault next time");
        let restarted = Node::start_with_vault(&config, again, None)
            .await
            .expect("the node restarts on the sealed state");
        assert_eq!(restarted.identity(), identity);
        restarted.shutdown().await.expect("clean shutdown");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_copied_data_dir_holds_no_plaintext_and_does_not_open_elsewhere() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;
        let secret = b"a line only the two ends may read";
        pair.a
            .send_direct(pair.b.identity(), secret, None)
            .await
            .expect("send");
        let peer = ConversationRef::Direct(pair.a.identity());
        eventually("b to store the message", || async {
            let page = pair.b.history_page(peer, None, 10).await.ok()?;
            (page.entries.len() == 1).then_some(())
        })
        .await;
        pair.b.shutdown().await.expect("b stops");

        let source = pair.workspace.path().join("b");
        let files = files_under(&source);
        assert!(!files.is_empty(), "b wrote state to its data directory");
        for path in &files {
            let bytes = std::fs::read(path).expect("read a state file");
            assert!(
                !support::contains(&bytes, secret),
                "{} carries the message body in the clear",
                path.display()
            );
        }

        // 整目录拷到别处：vault.toml 一起带走也不够。
        let copy = std::env::temp_dir().join(format!("meshline-vault-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&copy);
        copy_tree(&source, &copy);
        assert!(Vault::unlock_with_passphrase(&copy, "meshline-test-only-passphrase-9").is_err());
        let stranger = Vault::with_key(&copy, StateKey::from_bytes([0x77; StateKey::LEN]));
        let log = copy.join("history").join(format!(
            "{}.log",
            ConversationRef::Direct(pair.a.identity()).key()
        ));
        assert!(
            stranger.read(&log).is_err(),
            "the copied history must not open under another key"
        );
        let _ = std::fs::remove_dir_all(&copy);
    })
    .await
    .expect("bounded");
}

fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else if path.is_file() {
            out.push(path);
        }
    }
    out
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create the copy");
    for entry in std::fs::read_dir(from).expect("list").flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy a file");
        }
    }
}
