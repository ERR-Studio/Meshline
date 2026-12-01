// SPDX-License-Identifier: GPL-3.0-or-later
//! 软删除：本端隐藏 + 链上墓碑；不撤回、不擦除、不通知对端。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageState, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn deleting_on_the_sender_never_reaches_the_recipient_copy() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);
    bob.know(&alice);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let id = message(1);
    alice
        .service
        .send(&mut chat, id, b"delete me", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    let ack = match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message {
            acknowledgement, ..
        }) => acknowledgement.expect("ack"),
        other => panic!("expected a message, got {other:?}"),
    };
    bob.hand(&ack).await.expect("ack");
    let _ = alice.service.receive(&alice.peer, common::NOW).await;
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );

    // 删除之前清空链路，才能断言删除本身不发任何报文。
    let _ = hub.drain(&alice.node_id);
    let _ = hub.drain(&bob.node_id);

    alice.service.soft_delete(&id).expect("soft delete");
    assert!(!alice.service.is_visible(&id).expect("visible"));
    // 状态不变：删除不改变「消息已经发出」这个事实。
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );
    // 对端的副本与可见性毫发无损。
    assert!(bob.service.is_visible(&id).expect("bob visible"));
    assert_eq!(
        bob.service.received(&id).expect("bob has it").body(),
        b"delete me"
    );
    // 删除没有在任何通道上产生报文。
    assert_eq!(hub.pending(&alice.node_id), 0);
    assert_eq!(hub.pending(&bob.node_id), 0);

    // 链上留痕：一条墓碑，且它推不回消息编号。
    let tombstones = alice.ledger.tombstones();
    assert_eq!(tombstones.len(), 1);
    assert_ne!(tombstones[0], *id.as_bytes());
    assert_eq!(alice.ledger.commits().len(), 1);

    // 幂等：再删一次不会多留一条痕。
    alice.service.soft_delete(&id).expect("idempotent");
    assert_eq!(alice.ledger.tombstones().len(), 1);
}

#[tokio::test]
async fn a_recipient_can_hide_its_own_copy_and_the_sender_copy_stays() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);
    bob.know(&alice);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let id = message(2);
    alice
        .service
        .send(&mut chat, id, b"keep me", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    let _ = bob.service.receive(&bob.peer, common::NOW).await;

    bob.service.soft_delete(&id).expect("bob hides his copy");
    assert!(!bob.service.is_visible(&id).expect("bob visible"));
    assert!(alice.service.is_visible(&id).expect("alice still sees it"));
    assert_eq!(bob.ledger.tombstones().len(), 1);
    assert!(alice.ledger.tombstones().is_empty());
}
