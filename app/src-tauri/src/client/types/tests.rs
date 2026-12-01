//! 线上形状的契约测试：字段名与枚举取值必须与 `ui/src/api/types.ts` 一致。

use super::*;

fn json<T: Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("序列化 DTO")
}

#[test]
fn provenance_uses_the_two_names_the_ui_knows() {
    assert_eq!(json(&Provenance::Node), serde_json::json!("node"));
    assert_eq!(json(&Provenance::StandIn), serde_json::json!("stand-in"));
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
