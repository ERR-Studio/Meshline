// SPDX-License-Identifier: GPL-3.0-or-later
//! 两个节点、两个 `ClientApi`：A 加 B 的联系人卡片、发一条消息，B 的客户端把它显示出来，两边都看到
//! 「已投递」。
//!
//! 真东西：两份临时配置、两把真的密钥文件、两条真的 libp2p swarm 在 127.0.0.1 上用 TCP + Noise 互连、
//! 真的端侧加密与三态状态机。唯一的注入是存储面——两个节点各自只有自己一个候选节点，附件写入会明确
//! 失败（这是没有存储对端时的真实状态）。
//!
//! B 这一侧没有任何「刷新」动作：它在收到消息之前只调过 `startup` 与 `add_contact`，消息出现在
//! `messages` 里就是节点推过来、外壳记下来的结果。

mod support;

use meshline_app::client::api::ClientApi;
use meshline_app::client::types::{ExchangeMode, MessageState};
use meshline_app::client::{NodeClientApi, Provenance};
use support::{NodeDir, eventually};

const SECRET: &str = "潮水六点转向";

/// 会话标识的文本形式：三种会话共用一套命名空间，所以私聊也带 `direct:` 前缀。
/// 联系人标识仍然是裸的身份十六进制（那是身份，不是会话）。
fn direct(identity: &str) -> String {
    format!("direct:{identity}")
}

#[test]
fn a_sent_message_reaches_delivered_and_the_other_client_surfaces_it() {
    let _slot = support::slot();
    let dir_a = NodeDir::new("a");
    let dir_b = NodeDir::new("b");
    let a = NodeClientApi::with_config(dir_a.prepare());
    let b = NodeClientApi::with_config(dir_b.prepare());

    assert_eq!(
        a.startup().expect("a starts").provenance,
        Provenance::Node,
        "the client is backed by a real node"
    );
    assert_eq!(b.startup().expect("b starts").provenance, Provenance::Node);

    // 线下交换：两边都拿到对方的联系人卡片。
    let card_b = b.contact_card().expect("b's contact card");
    let card_a = a.contact_card().expect("a's contact card");
    let contact_b = a
        .add_contact(ExchangeMode::Qr, &card_b)
        .expect("a learns b");
    let contact_a = b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");

    // 会话列表来自节点自己的联系人簿，不是样本。
    let conversations = a.conversations().expect("a's conversations");
    assert_eq!(conversations.len(), 1, "exactly the one contact");
    assert_eq!(conversations[0].id, direct(&contact_b.id));
    assert_eq!(conversations[0].subtitle, contact_b.fingerprint);

    let sent = a
        .send_message(&contact_b.id, SECRET)
        .expect("a sends through the node");
    assert_eq!(sent.body, SECRET);
    assert!(sent.from_self);
    // 发送返回的状态只可能是三态之一：界面那边不造状态，节点说什么就是什么。这里不钉「一定是
    // 未投递」——回环上的确认可能比这次读取还快，那不是缺陷。「没确认就不显示已投递」由
    // `tests/restart.rs` 用一条对端真的够不着的消息来验，那一条是确定的。
    assert!(matches!(
        sent.state,
        MessageState::LocalPendingChain
            | MessageState::OnChainPendingDelivery
            | MessageState::Delivered
    ));

    // 发送端：节点把状态推到终点。
    let delivered = eventually("a to read 已投递", || {
        let messages = a.messages(&contact_b.id).ok()?;
        let delivered = messages
            .iter()
            .any(|message| message.id == sent.id && message.state == MessageState::Delivered);
        delivered.then_some(messages)
    });
    assert_eq!(delivered.len(), 1);

    // 接收端：什么都没刷新过，消息已经在记录里了（节点推过来的）。
    let received = eventually("b to surface the message", || {
        let messages = b.messages(&contact_a.id).ok()?;
        (!messages.is_empty()).then_some(messages)
    });
    assert_eq!(received.len(), 1, "one message, no duplicates");
    let message = &received[0];
    assert_eq!(message.body, SECRET);
    assert_eq!(message.id, sent.id);
    assert!(!message.from_self);
    assert_eq!(message.state, MessageState::Delivered);
    assert_eq!(message.conversation_id, direct(&contact_a.id));
    assert_eq!(
        message.sender_label, "app-test",
        "the sender's display name"
    );

    // 连发：每一条都重新握手（对端重启后旧会话会失效，缓存「已握过手」会让消息静默停在
    // 「已上链待投递」）。三条都要到，顺序不变。
    for body in ["第二条", "第三条"] {
        a.send_message(&contact_b.id, body).expect("a sends again");
    }
    let three = eventually("b to hold all three", || {
        let messages = b.messages(&contact_a.id).ok()?;
        (messages.len() == 3).then_some(messages)
    });
    let bodies: Vec<&str> = three.iter().map(|message| message.body.as_str()).collect();
    assert_eq!(bodies, vec![SECRET, "第二条", "第三条"]);

    // B 的会话列表也看得到这条会话，并带着最后一条消息的时间。
    let b_conversations = b.conversations().expect("b's conversations");
    assert_eq!(b_conversations.len(), 1);
    assert_eq!(b_conversations[0].id, direct(&contact_a.id));
    assert!(b_conversations[0].last_message_at_ms.is_some());
}
