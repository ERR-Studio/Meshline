//! 角色配置解析的测试。文件系统只在 `load()` 里出现，解析本身可以逐个用例验证。

use super::*;
use crate::client::api::ClientApiErrorKind;
use crate::client::types::RoleOrigin;

#[test]
fn missing_file_means_the_client_default() {
    let snapshot = default_snapshot(Path::new("/tmp/none/config.toml"));
    assert_eq!(snapshot.roles, vec!["client".to_owned()]);
    assert_eq!(snapshot.public_address, None);
    assert_eq!(snapshot.origin, RoleOrigin::Default);
}

#[test]
fn a_server_config_from_the_adr_adds_roles_without_shedding_the_client() {
    let text = r#"
schema_version = 1
profile_name = "home-server"

[node]
roles = ["relay", "storage"]
data_dir = "/var/lib/meshline"

[network]
public_addresses = ["/ip4/203.0.113.7/tcp/4001", "/ip4/203.0.113.7/udp/4001/quic-v1"]
announce_external = true
"#;
    let snapshot = parse(text, "/tmp/config.toml").expect("valid server config");
    assert_eq!(snapshot.roles, vec!["client", "relay", "storage"]);
    assert_eq!(
        snapshot.public_address.as_deref(),
        Some("/ip4/203.0.113.7/tcp/4001")
    );
    assert_eq!(snapshot.profile_name.as_deref(), Some("home-server"));
    assert_eq!(snapshot.origin, RoleOrigin::File);
}

#[test]
fn keys_the_shell_does_not_model_are_left_to_the_node() {
    // ADR-0013 的完整配置有几十个键；外壳按需读取，不得因为它不认识就把文件判成非法。
    let text = r#"
schema_version = 1

[node]
roles = ["client"]

[relay]
enabled = true
max_circuits = 64

[storage.erasure]
profile = "auto"
"#;
    let snapshot = parse(text, "/tmp/config.toml").expect("lenient on unknown sections");
    assert_eq!(snapshot.roles, vec!["client"]);
}

#[test]
fn an_empty_file_is_still_the_client_role() {
    let snapshot = parse("", "/tmp/config.toml").expect("empty config");
    assert_eq!(snapshot.roles, vec!["client"]);
}

#[test]
fn roles_that_need_a_public_address_without_one_are_rejected() {
    let text = "[node]\nroles = [\"relay\"]\n";
    let error = parse(text, "/tmp/config.toml").expect_err("no public address");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
    assert!(
        error.detail.contains("public_addresses"),
        "{}",
        error.detail
    );
}

#[test]
fn an_unknown_schema_version_is_rejected_rather_than_guessed() {
    let text = "schema_version = 2\n[node]\nroles = [\"client\"]\n";
    let error = parse(text, "/tmp/config.toml").expect_err("unknown schema");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
    assert!(error.detail.contains("schema_version"), "{}", error.detail);
}

#[test]
fn unknown_roles_and_broken_toml_are_rejected() {
    for text in [
        "[node]\nroles = [\"server\"]\n",
        "[node]\nroles = [\"client\"\n",
    ] {
        let error = parse(text, "/tmp/config.toml").expect_err(text);
        assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid, "{text}");
    }
}

#[test]
fn the_client_role_can_not_be_switched_off() {
    let snapshot = parse("[node]\nroles = []\n", "/tmp/config.toml").expect("empty roles");
    assert_eq!(snapshot.roles, vec!["client"]);
}
