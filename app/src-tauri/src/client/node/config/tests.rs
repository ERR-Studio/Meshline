// SPDX-License-Identifier: GPL-3.0-or-later
//! 配置读取的测试：外壳接受与拒绝的，正好是节点接受与拒绝的那一套。
//!
//! 这些用例以前写在 `role_config` 里，测的是外壳自己的解析器；现在测的是 `NodeConfig` 本身。
//! 「外壳不认识某个键就放行」那条旧测试被删掉了——节点用 `deny_unknown_fields` 拒绝它，外壳跟着拒绝，
//! 这正是「一份文件只有一套判定」的意思。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::client::errors::ClientApiErrorKind;
use crate::client::startup::RoleOrigin;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 一个用完即删的临时目录。
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "meshline-app-config-{}-{index}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        Self(dir)
    }

    fn write(&self, text: &str) -> PathBuf {
        let path = self.0.join("config.toml");
        std::fs::write(&path, text).expect("write the config");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SERVER_CONFIG: &str = r#"
schema_version = 1
profile_name = "home-server"

[node]
roles = ["client", "relay", "storage"]
data_dir = "/var/lib/meshline"

[network]
public_addresses = ["/ip4/203.0.113.7/tcp/4001", "/ip4/203.0.113.7/udp/4001/quic-v1"]
"#;

#[test]
fn a_server_config_keeps_every_role_and_the_first_public_address() {
    let dir = Dir::new();
    let profile = read(&dir.write(SERVER_CONFIG)).expect("valid server config");
    assert_eq!(profile.snapshot.roles, vec!["client", "relay", "storage"]);
    assert_eq!(
        profile.snapshot.public_address.as_deref(),
        Some("/ip4/203.0.113.7/tcp/4001")
    );
    assert_eq!(
        profile.snapshot.profile_name.as_deref(),
        Some("home-server")
    );
    assert_eq!(profile.snapshot.origin, RoleOrigin::File);
    // 按 `join` 的结果比：分隔符由平台决定，写死带斜杠的字面量只测到了 Unix。
    assert_eq!(
        profile.contacts_path(),
        Some(Path::new("/var/lib/meshline").join("contacts.toml"))
    );
}

#[test]
fn a_relay_without_a_public_address_is_refused_by_the_nodes_own_rule() {
    let dir = Dir::new();
    let error = read(
        &dir.write("schema_version = 1\n[node]\nroles = [\"relay\"]\ndata_dir = \"/tmp/x\"\n"),
    )
    .expect_err("no public address");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
    assert!(
        error.detail.contains("public_addresses"),
        "{}",
        error.detail
    );
}

#[test]
fn a_key_the_node_does_not_model_is_refused_here_too() {
    let dir = Dir::new();
    let text =
        "schema_version = 1\n[node]\nroles = [\"client\"]\ndata_dir = \"/tmp/x\"\ngpu = true\n";
    let error = read(&dir.write(text)).expect_err("unknown key");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
}

#[test]
fn an_unknown_schema_version_is_refused_rather_than_guessed() {
    let dir = Dir::new();
    let text = "schema_version = 2\n[node]\nroles = [\"client\"]\ndata_dir = \"/tmp/x\"\n";
    let error = read(&dir.write(text)).expect_err("unknown schema");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
    assert!(error.detail.contains("schema_version"), "{}", error.detail);
}

#[test]
fn a_config_that_is_not_there_is_an_error_not_an_empty_role() {
    let error = read(Path::new("/nonexistent/meshline/config.toml")).expect_err("missing file");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
}

#[test]
fn no_config_file_anywhere_means_the_client_default_and_no_node_path() {
    let profile = super::default_profile(Some(PathBuf::from("/tmp/none/config.toml")));
    assert_eq!(profile.snapshot.roles, vec!["client"]);
    assert_eq!(profile.snapshot.origin, RoleOrigin::Default);
    assert!(profile.config.is_none());
    let error = profile.config_path().expect_err("no config path");
    assert_eq!(error.kind, ClientApiErrorKind::NodeUnavailable);
}
