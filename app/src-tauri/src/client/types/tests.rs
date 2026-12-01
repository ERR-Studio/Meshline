// SPDX-License-Identifier: GPL-3.0-or-later
//! 线上形状的契约测试：字段名与枚举取值必须与 `ui/src/api/types.ts` 一致。

use super::*;

fn json<T: Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("序列化 DTO")
}

#[test]
fn provenance_uses_the_three_names_the_ui_knows() {
    assert_eq!(json(&Provenance::Node), serde_json::json!("node"));
    assert_eq!(json(&Provenance::StandIn), serde_json::json!("stand-in"));
    assert_eq!(
        json(&Provenance::Unavailable),
        serde_json::json!("unavailable")
    );
}

#[test]
fn a_startup_snapshot_carries_the_node_status_and_the_named_stand_ins() {
    let startup = Startup {
        role: RoleSnapshot {
            roles: vec!["client".to_owned()],
            public_address: None,
            profile_name: None,
            source: "/tmp/config.toml".to_owned(),
            origin: RoleOrigin::File,
        },
        capabilities: vec!["messaging".to_owned()],
        node_version: "0.0.0".to_owned(),
        provenance: Provenance::Node,
        node: NodeStatus {
            running: true,
            failure: None,
            failure_kind: None,
            vault_setup: false,
            identity: Some("MHL1-AAAA".to_owned()),
            node_id: Some("ab".to_owned()),
        },
        stand_ins: vec!["IncentiveClientStandIn".to_owned()],
    };
    let value = json(&startup);
    assert_eq!(value["provenance"], serde_json::json!("node"));
    assert_eq!(value["node"]["running"], serde_json::json!(true));
    assert_eq!(value["node"]["identity"], serde_json::json!("MHL1-AAAA"));
    assert_eq!(
        value["standIns"],
        serde_json::json!(["IncentiveClientStandIn"])
    );
    assert!(
        value["node"].get("failure").is_none(),
        "no empty failure key"
    );
}

#[test]
fn message_states_are_the_three_the_ui_renders() {
    for (state, expected) in [
        (MessageState::LocalPendingChain, "localPendingChain"),
        (
            MessageState::OnChainPendingDelivery,
            "onChainPendingDelivery",
        ),
        (MessageState::Delivered, "delivered"),
    ] {
        assert_eq!(json(&state), serde_json::json!(expected));
    }
}

#[test]
fn conversation_kinds_and_self_roles_are_lowercase_keys() {
    assert_eq!(
        json(&ConversationKind::Channel),
        serde_json::json!("channel")
    );
    assert_eq!(json(&SelfRole::Owner), serde_json::json!("owner"));
    assert_eq!(json(&SelfRole::Subscriber), serde_json::json!("subscriber"));
    assert_eq!(json(&RoleOrigin::Default), serde_json::json!("default"));
}

#[test]
fn the_views_use_camel_case_field_names() {
    let view = MessageView {
        id: "m1".to_owned(),
        conversation_id: "c1".to_owned(),
        sender_label: "riya".to_owned(),
        sent_at_ms: 1,
        state: MessageState::Delivered,
        from_self: false,
        body: "hi".to_owned(),
        seq: Some(1),
    };
    let value = json(&view);
    for key in [
        "conversationId",
        "senderLabel",
        "sentAtMs",
        "fromSelf",
        "state",
        "body",
    ] {
        assert!(value.get(key).is_some(), "missing {key}");
    }
}
