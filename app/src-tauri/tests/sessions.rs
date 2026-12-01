// SPDX-License-Identifier: GPL-3.0-or-later
//! 三种会话都从真实节点来：一个群在两台机器上看到同一份成员名单，一个 Channel 的订阅者只读，
//! 消息历史落在数据目录里、重启之后仍然在。
//!
//! 真东西：两份临时配置、两把真的密钥文件、两条真的 libp2p swarm 在 127.0.0.1 上用 TCP + Noise 互连、
//! 真的群主签名记录与真的频道分发信封。

mod support;

use meshline_app::client::ClientApiErrorKind;
use meshline_app::client::NodeClientApi;
use meshline_app::client::api::ClientApi;
use meshline_app::client::types::{ConversationKind, ExchangeMode, MessageState, SelfRole};
use support::{NodeDir, eventually};

#[test]
fn a_group_and_a_channel_reach_both_clients_with_real_data() {
    let _slot = support::slot();
    let dir_a = NodeDir::new("a");
    let dir_b = NodeDir::new("b");
    let a = NodeClientApi::with_config(dir_a.prepare());
    let b = NodeClientApi::with_config(dir_b.prepare());

    let card_b = b.contact_card().expect("b's contact card");
    let card_a = a.contact_card().expect("a's contact card");
    let contact_b = a
        .add_contact(ExchangeMode::Qr, &card_b)
        .expect("a learns b");
    let contact_a = b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");

    // A 建群并把 B 加进来：成员名单由群主签名的记录给出，两台机器各读各的。
    let group = a
        .create_group("海图小组", std::slice::from_ref(&contact_b.id))
        .expect("a creates the group");
    assert_eq!(group.kind, ConversationKind::Group);
    assert_eq!(group.self_role, SelfRole::Owner);
    assert_eq!(group.members.len(), 2);

    let seen_by_b = eventually("b to see the group", || {
        b.conversations()
            .ok()?
            .into_iter()
            .find(|conversation| conversation.kind == ConversationKind::Group)
    });
    assert_eq!(seen_by_b.id, group.id);
    assert_eq!(seen_by_b.self_role, SelfRole::Member);
    let detail_b = b.conversation(&group.id).expect("b reads the members");
    assert_eq!(detail_b.members.len(), 2, "same member list on both sides");
    assert!(
        detail_b
            .members
            .iter()
            .any(|member| member.id == contact_a.id)
    );

    // 群消息：B 发一条，A 的历史里就有它——历史来自节点落盘的日志。
    let sent = b
        .send_message(&group.id, "群里的第一条")
        .expect("a member can send into the group");
    let received = eventually("a to hold b's group message", || {
        let messages = a.messages(&group.id).ok()?;
        messages
            .iter()
            .find(|message| message.body == "群里的第一条")
            .map(|message| (message.clone(), messages.len()))
    });
    assert_eq!(received.0.id, sent.id);
    assert!(!received.0.from_self);

    // Channel：A 建频道并分发密钥给 B，B 是订阅者——能读，但没有发送路径。
    let channel = a
        .create_channel("Meshline 公告", std::slice::from_ref(&contact_b.id))
        .expect("a creates the channel");
    assert_eq!(channel.kind, ConversationKind::Channel);
    assert_eq!(channel.self_role, SelfRole::Owner);
    let subscriber_view = eventually("b to hold the channel", || {
        b.conversations()
            .ok()?
            .into_iter()
            .find(|conversation| conversation.id == channel.id)
    });
    assert_eq!(subscriber_view.self_role, SelfRole::Subscriber);
    assert_eq!(
        b.send_message(&channel.id, "订阅者不该有回复入口")
            .expect_err("a subscriber has no send path")
            .kind,
        ClientApiErrorKind::InvalidRequest
    );

    let published = a
        .publish(&channel.id, "v1 今天发布")
        .expect("the owner publishes");
    assert!(published.from_self);
    let read = eventually("b to read the publication", || {
        b.messages(&channel.id)
            .ok()?
            .into_iter()
            .find(|message| message.body == "v1 今天发布")
    });
    assert_eq!(read.sender_label, "app-test", "the owner's display name");
}

#[test]
fn history_survives_a_client_restart() {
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
    let contact_a = b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");

    a.send_message(&contact_b.id, "重启之前").expect("a sends");
    eventually("b to hold the message", || {
        let messages = b.messages(&contact_a.id).ok()?;
        (!messages.is_empty()).then_some(())
    });

    // 整个客户端连同节点一起丢掉：会话、内存里的表都不在了。
    drop(b);
    let restarted = NodeClientApi::with_config(&config_b);

    // 历史在节点的数据目录里，所以重启之后仍然读得到，而且没有被记成两条。
    let messages = eventually("the restarted client to read its history", || {
        let messages = restarted.messages(&contact_a.id).ok()?;
        (!messages.is_empty()).then_some(messages)
    });
    assert_eq!(messages.len(), 1, "一条消息只记一次");
    assert_eq!(messages[0].body, "重启之前");
    assert_eq!(
        messages[0].conversation_id,
        format!("direct:{}", contact_a.id)
    );
    assert_eq!(
        messages[0].state,
        MessageState::Delivered,
        "状态推进也写了记录：重启之后仍是已投递"
    );
}
