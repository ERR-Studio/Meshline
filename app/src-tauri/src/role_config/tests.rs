//! 角色配置解析的测试。文件系统只在 `load()` 里出现，解析本身可以逐个用例验证。

use super::*;
use crate::client::api::ClientApiErrorKind;
use crate::client::types::RoleOrigin;

#[test]
fn missing_file_means_the_client_default() {
    let snapshot = default_snapshot(Path::new("/tmp/none/config.toml"));
    assert_eq!(snapshot.roles, vec!["client".to_owned()]);
    assert_eq!(snapshot.public_ip, None);
    assert_eq!(snapshot.origin, RoleOrigin::Default);
}

#[test]
fn a_server_file_adds_relay_and_storage_without_shedding_the_client() {
    let snapshot = parse(
        "roles = [\"relay\", \"storage\"]\npublic_ip = \"203.0.113.7\"\n",
        "/tmp/config.toml",
    )
    .expect("valid server config");
    assert_eq!(snapshot.roles, vec!["client", "relay", "storage"]);
    assert_eq!(snapshot.public_ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(snapshot.origin, RoleOrigin::File);
}

#[test]
fn an_empty_file_is_still_the_client_role() {
    let snapshot = parse("", "/tmp/config.toml").expect("empty config");
    assert_eq!(snapshot.roles, vec!["client"]);
}

#[test]
fn roles_that_need_a_public_address_without_one_are_rejected() {
    let error = parse("roles = [\"relay\"]\n", "/tmp/config.toml").expect_err("no public ip");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
    assert!(error.detail.contains("public_ip"), "{}", error.detail);
}

#[test]
fn unknown_roles_keys_and_broken_toml_are_all_rejected() {
    for text in [
        "roles = [\"server\"]\n",
        "role = [\"client\"]\n",
        "roles = [\"client\"\n",
    ] {
        let error = parse(text, "/tmp/config.toml").expect_err(text);
        assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid, "{text}");
    }
}

#[test]
fn an_unparsable_public_ip_is_rejected() {
    let error = parse(
        "roles = [\"relay\"]\npublic_ip = \"not-an-ip\"\n",
        "/tmp/config.toml",
    )
    .expect_err("bad ip");
    assert_eq!(error.kind, ClientApiErrorKind::ConfigInvalid);
}
