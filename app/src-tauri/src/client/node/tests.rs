// SPDX-License-Identifier: GPL-3.0-or-later
//! 没有节点时的真实失败：界面必须看到原因，而不是空会话列表。
//!
//! 这几条不需要网络、也不起 swarm：配置读不出来、密钥缺失、参数不合法都在节点起来之前就分出胜负。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::host::NodeHost;
use super::pump::UiEvent;
use super::{NodeClientApi, config};
use crate::client::api::ClientApi;
use crate::client::errors::ClientApiErrorKind;
use crate::client::startup::{Provenance, RoleOrigin};
use crate::client::types::{MessageState, MessageView};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 把路径渲染成 TOML 基本字符串能装下的内容：Windows 的反斜杠在 `"…"` 里是转义符，
/// `C:\Users\runner` 的 `\U` 不是合法转义，不转义整份配置就读不出来。
fn toml_path(path: &std::path::Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// 一个用完即删的临时目录。
struct Dir(std::path::PathBuf);

impl Dir {
    fn new() -> Self {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("meshline-app-node-{}-{index}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        Self(dir)
    }

    /// 写一份客户端配置，但**不**建密钥文件。
    fn config(&self) -> std::path::PathBuf {
        let path = self.0.join("config.toml");
        let text = format!(
            "schema_version = 1\n[node]\nroles = [\"client\"]\ndata_dir = \"{}\"\n",
            toml_path(&self.0)
        );
        std::fs::write(&path, text).expect("write the config");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_fresh_install_unlocks_its_vault_gets_an_identity_and_starts_a_node() {
    // 安装之后的第一次启动：目录里只有一份配置。口令换来状态库，状态库换来身份，身份换来节点。
    let dir = Dir::new();
    let config = dir.config();
    assert!(
        !dir.0.join("identity.key").exists(),
        "a fresh install has none"
    );

    let client = NodeClientApi::with_config(config);
    // 界面先读启动快照、再决定要不要问口令。这一刻必须报「锁着」并带上 vaultSetup：报成
    // 「节点起不来」的话界面不进解锁屏，用户就没有机会设那句口令（这条路径正是第一版踩的坑）。
    let before = client.startup().expect("the snapshot is still readable");
    assert_eq!(before.provenance, Provenance::Unavailable);
    assert_eq!(
        before.node.failure_kind,
        Some(ClientApiErrorKind::VaultLocked)
    );
    assert!(
        before.node.vault_setup,
        "the first passphrase sets the vault"
    );
    client
        .unlock("meshline-first-run-test-passphrase")
        .expect("the first passphrase provisions the vault");
    let startup = client.startup().expect("a provisioned node starts");
    assert_eq!(startup.provenance, Provenance::Node);
    assert!(startup.node.running);
    assert_eq!(startup.role.origin, RoleOrigin::File);
    assert_eq!(startup.role.roles, vec!["client".to_owned()]);
    // 身份落在配置指的目录里，下一次启动不再走这条路。
    assert!(
        dir.0.join("identity.key").is_file(),
        "the identity was created"
    );
}

#[test]
fn a_broken_config_is_reported_as_a_config_failure() {
    let dir = Dir::new();
    let path = dir.0.join("config.toml");
    std::fs::write(&path, "schema_version = 1\n[node]\nroles = [\"server\"]\n").expect("write");
    let client = NodeClientApi::with_config(path);
    let error = client.startup().expect_err("a broken config must fail");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
}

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
fn no_config_file_anywhere_is_reported_rather_than_guessed() {
    let client = NodeClientApi::with_config("/nonexistent/meshline/config.toml");
    let error = client.startup().expect_err("missing config");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
}

#[test]
fn bad_parameters_are_refused_before_the_node_is_touched() {
    let client = NodeClientApi::with_config("/nonexistent/meshline/config.toml");
    let empty = client
        .send_message("0".repeat(64).as_str(), "   ")
        .expect_err("an empty body is not a message");
    assert_eq!(empty.kind, ClientApiErrorKind::InvalidRequest);

    let bogus = client
        .messages("conv-direct-riya")
        .expect_err("a conversation id is an identity, not a sample id");
    assert_eq!(bogus.kind, ClientApiErrorKind::InvalidRequest);
}

#[test]
fn events_reach_the_sink_and_an_absent_sink_is_harmless() {
    let host = NodeHost::new(config::resolve());
    host.emit(UiEvent::State {
        conversation_id: "c1".to_owned(),
        message_id: "m1".to_owned(),
        state: MessageState::Delivered,
    });

    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorder = Arc::clone(&seen);
    host.set_sink(Arc::new(move |event: UiEvent| {
        if let UiEvent::Message(message) = event {
            if let Ok(mut seen) = recorder.lock() {
                seen.push(message.id);
            }
        }
    }));
    host.emit(UiEvent::Message(MessageView {
        id: "m2".to_owned(),
        conversation_id: "c1".to_owned(),
        sender_label: "x".to_owned(),
        sent_at_ms: 1,
        state: MessageState::Delivered,
        from_self: false,
        body: "hi".to_owned(),
        seq: Some(1),
    }));
    assert_eq!(
        seen.lock().map(|seen| seen.clone()).unwrap_or_default(),
        vec!["m2".to_owned()]
    );
}
