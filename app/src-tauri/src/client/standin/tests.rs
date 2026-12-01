// SPDX-License-Identifier: GPL-3.0-or-later
//! 替身实现的单元测试。**这些断言只证明替身自己的行为**，不证明产品路径：产品的后端是
//! `NodeClientApi`，它的端到端断言在 `tests/two_nodes.rs`。
//!
//! 标成「stand-in-only」的原因是规格只要求替身不假装成功；这条规矩值得一直钉住，所以测试留着。

use super::*;
use crate::client::errors::ClientApiErrorKind;

fn stand_in() -> StandInClientApi {
    StandInClientApi::new()
}

#[test]
fn stand_in_only_sends_are_refused_and_never_faked() {
    let error = stand_in()
        .send_message(catalogue::DIRECT, "你好")
        .expect_err("send must not succeed");
    assert_eq!(error.kind, ClientApiErrorKind::NodeNotWired);
    assert_eq!(error.operation, "sendMessage");
}

#[test]
fn stand_in_only_a_channel_send_is_refused_too() {
    let error = stand_in()
        .send_message(catalogue::CHANNEL, "订阅者不该有回复入口")
        .expect_err("channel send must not succeed");
    assert_eq!(error.kind, ClientApiErrorKind::NodeNotWired);
}

#[test]
fn stand_in_only_contacting_and_balance_are_refused() {
    for mode in [ExchangeMode::Qr, ExchangeMode::ShortCode] {
        let error = stand_in()
            .add_contact(mode, "abc")
            .expect_err("contact must fail");
        assert_eq!(error.kind, ClientApiErrorKind::NodeNotWired);
    }
    let card = stand_in()
        .contact_card()
        .expect_err("the stand-in has no card of its own");
    assert_eq!(card.kind, ClientApiErrorKind::NodeNotWired);
    let error = stand_in().coin_balance().expect_err("balance must fail");
    assert_eq!(error.kind, ClientApiErrorKind::NodeNotWired);
}

#[test]
fn stand_in_only_reads_answer_with_the_stand_in_catalogue() {
    let conversations = stand_in().conversations().expect("conversations");
    assert_eq!(conversations.len(), 4);
    let messages = stand_in().messages(catalogue::DIRECT).expect("messages");
    assert_eq!(messages.len(), 3);
    let missing = stand_in().messages("conv-nope").expect_err("missing");
    assert_eq!(missing.kind, ClientApiErrorKind::NotFound);
}

#[test]
fn stand_in_only_startup_names_the_stand_in_and_never_claims_a_node() {
    let startup = stand_in().startup().expect("startup");
    assert_eq!(
        startup.provenance,
        crate::client::startup::Provenance::StandIn
    );
    assert_eq!(startup.stand_ins, vec!["StandInClientApi".to_owned()]);
    assert!(!startup.node.running, "the stand-in never starts a node");
    assert_eq!(startup.capabilities.len(), Capability::COMPILED_IN.len());
    assert!(startup.role.roles.contains(&"client".to_owned()));
}
