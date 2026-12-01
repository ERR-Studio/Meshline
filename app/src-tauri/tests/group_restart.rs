// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个成员重启之后群还能接着说：群状态从盘上重放，成员的发送链彼此再要一次。
//!
//! 重启丢掉的是进程内的东西（会话、棘轮、发送链），不是盘上的东西（群、历史、联系人、密钥）。

mod support;

use meshline_app::client::NodeClientApi;
use meshline_app::client::api::ClientApi;
use meshline_app::client::types::{ExchangeMode, SelfRole};
use support::{NodeDir, eventually};

#[test]
fn a_group_keeps_working_after_a_member_restarts() {
    let _slot = support::slot();
    let dir_a = NodeDir::new("a");
    let dir_b = NodeDir::new("b");
    let a = NodeClientApi::with_config(dir_a.prepare());
    let config_b = dir_b.prepare();
    let b = NodeClientApi::with_config(&config_b);

    let card_b = b.contact_card().expect("b's contact card");
    let card_a = a.contact_card().expect("a's contact card");
    let contact_b = a
        .add_contact(ExchangeMode::Qr, &card_b)
        .expect("a learns b");
    let _contact_a = b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");

    let group = a
        .create_group("海图小组", std::slice::from_ref(&contact_b.id))
        .expect("a creates the group");
    // 重启之前两个方向各说一句：a 手上有 b 的链，b 手上有 a 的。
    b.send_message(&group.id, "重启之前")
        .expect("b sends before its restart");
    eventually("a to hold the pre-restart group message", || {
        let messages = a.messages(&group.id).ok()?;
        messages
            .iter()
            .any(|message| message.body == "重启之前")
            .then_some(())
    });

    // B 整个丢掉再起一个新的：进程内的会话、棘轮与发送链都没了，盘上的群与历史还在。
    drop(b);
    let restarted = NodeClientApi::with_config(&config_b);
    let fresh_card = restarted.contact_card().expect("the restarted b's card");
    let same = a
        .add_contact(ExchangeMode::Qr, &fresh_card)
        .expect("a learns the new endpoint");
    assert_eq!(same.id, contact_b.id, "the same identity came back");
    restarted
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("the restarted b learns a again");

    // 群还在列表里，历史也还在：群状态与日志都在盘上。
    let listed = eventually("the restarted client to list the group", || {
        restarted
            .conversations()
            .ok()?
            .into_iter()
            .find(|conversation| conversation.id == group.id)
    });
    assert_eq!(listed.self_role, SelfRole::Member);
    assert!(!listed.locked, "群可以重放，不需要重新拿钥匙");
    let kept = restarted.messages(&group.id).expect("b's group history");
    assert!(
        kept.iter().any(|message| message.body == "重启之前"),
        "重启之前的那条还在"
    );

    // 重启之后群主再发一条：b 的棘轮重来了，但 a 的发送链它要向成员要一次——要得到才解得开。
    let after = a
        .send_message(&group.id, "重启之后")
        .expect("the owner sends into the group");
    let arrived = eventually("the restarted b to hold the new group message", || {
        let messages = restarted.messages(&group.id).ok()?;
        messages
            .iter()
            .find(|message| message.body == "重启之后")
            .map(|message| message.id.clone())
    });
    assert_eq!(arrived, after.id);
}
