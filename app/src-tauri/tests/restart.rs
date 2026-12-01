// SPDX-License-Identifier: GPL-3.0-or-later
//! 对端重启之后：旧会话上发出去的那条到不了，也不会被假装成已投递；下一条重新握手后到达。
//!
//! B 用同一个身份、同一份配置文件重新起一个节点——会话在它的内存里没了。A 这边仍然是旧会话，这正是
//! 真实用户会遇到的顺序（对面的应用重启了，你的窗口还开着）。

mod support;

use std::time::Duration;

use meshline_app::client::NodeClientApi;
use meshline_app::client::api::ClientApi;
use meshline_app::client::types::{ExchangeMode, MessageState};
use support::{NodeDir, eventually};

#[test]
fn a_peer_that_restarted_is_reached_again_and_the_stale_send_is_not_faked() {
    let _slot = support::slot();
    let dir_a = NodeDir::new("a");
    let dir_b = NodeDir::new("b");
    let a = NodeClientApi::with_config(dir_a.prepare());
    let config_b = dir_b.prepare();

    let first_b = NodeClientApi::with_config(&config_b);
    let card_b = first_b.contact_card().expect("b's contact card");
    let card_a = a.contact_card().expect("a's contact card");
    let contact_b = a
        .add_contact(ExchangeMode::Qr, &card_b)
        .expect("a learns b");
    let contact_a = first_b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");
    let first = a
        .send_message(&contact_b.id, "第一次")
        .expect("a sends to the original b");
    eventually("the original b to hold it", || {
        let messages = first_b.messages(&contact_a.id).ok()?;
        (!messages.is_empty()).then_some(messages)
    });
    // 等发送端也看到「已投递」再拆 B：否则那条确认可能还在路上，第二次发送会因为「没确认」而去
    // 重新握手，测试就变成了在赌时序。
    eventually("a to see 第一次 delivered before b is torn down", || {
        let messages = a.messages(&contact_b.id).ok()?;
        messages
            .iter()
            .any(|message| message.id == first.id && message.state == MessageState::Delivered)
            .then_some(messages)
    });

    // B 重启：同一个身份、新的进程状态（会话在内存里没了），地址也可能换了。
    drop(first_b);
    let second_b = NodeClientApi::with_config(&config_b);
    let fresh_card = second_b.contact_card().expect("the restarted b's card");
    let same = a
        .add_contact(ExchangeMode::Qr, &fresh_card)
        .expect("a learns the new endpoint");
    assert_eq!(same.id, contact_b.id, "the same identity came back");

    // 用旧会话发出去的那条到不了：它不该被显示成已投递。
    let stale = a
        .send_message(&contact_b.id, "第二次")
        .expect("the send itself is accepted");
    std::thread::sleep(Duration::from_millis(1500));
    eprintln!(
        "b2 transcript: {:?}",
        second_b.messages(&contact_a.id).map(|m| m
            .iter()
            .map(|m| (m.body.clone(), m.state))
            .collect::<Vec<_>>())
    );
    eprintln!(
        "a transcript: {:?}",
        a.messages(&contact_b.id).map(|m| m
            .iter()
            .map(|m| (m.body.clone(), m.state))
            .collect::<Vec<_>>())
    );
    let still_pending = a
        .messages(&contact_b.id)
        .expect("a's transcript")
        .into_iter()
        .find(|message| message.id == stale.id)
        .expect("the stale message is still listed");
    assert_eq!(
        still_pending.state,
        MessageState::OnChainPendingDelivery,
        "an unconfirmed send is never shown as delivered"
    );

    // 下一条会因为上一条没被确认而重新握手，于是到了。
    let recovered = a
        .send_message(&contact_b.id, "第三次")
        .expect("a sends after re-handshaking");
    let delivered = eventually("the restarted b to hold the third message", || {
        let messages = second_b.messages(&contact_a.id).ok()?;
        messages
            .iter()
            .any(|message| message.body == "第三次")
            .then_some(messages)
    });
    assert!(
        delivered.iter().all(|message| message.body != "第二次"),
        "the message sent on the dead session never reached b"
    );
    // 「已投递」由节点写在历史里，等它把对端的确认处理完再看：b 手里有了这条消息，不代表 a 已经收到确认。
    let state = eventually("a to record 已投递 for the third message", || {
        let messages = a.messages(&contact_b.id).ok()?;
        let message = messages.iter().find(|message| message.id == recovered.id)?;
        (message.state == MessageState::Delivered).then_some(message.state)
    });
    assert_eq!(state, MessageState::Delivered);
}
