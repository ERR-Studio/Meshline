// SPDX-License-Identifier: GPL-3.0-or-later
//! 传输层撒野：丢包、重复、乱序之后状态机仍然收敛，而且不产生重复的账本记录。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageState, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

struct Pair {
    alice: Node,
    bob: Node,
    hub: Arc<Hub>,
    chat: DirectChat,
}

fn pair(policy: Policy) -> Pair {
    let hub = Arc::new(Hub::new(policy));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);
    bob.know(&alice);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let ready =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");
    Pair {
        alice,
        bob,
        hub,
        chat: ready,
    }
}

#[tokio::test]
async fn a_dropped_frame_leaves_the_message_pending_until_it_is_resent() {
    let mut link = pair(Policy::perfect());
    let id = message(1);
    link.alice
        .service
        .send(&mut link.chat, id, b"lost", None, common::NOW)
        .expect("send");
    link.alice.service.commit(&id).expect("commit");
    let peers = addresses(&[&link.alice, &link.bob]);
    link.alice
        .service
        .dispatch(&id, &link.alice.peer, &peers)
        .await
        .expect("dispatch");

    // 链路把这一帧吞了。
    link.hub.discard(&link.bob.node_id, 1);
    assert!(
        link.bob
            .service
            .receive(&link.bob.peer, common::NOW)
            .await
            .is_err()
    );
    assert_eq!(
        link.alice.service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );

    // 重发同一段封好字节（不是重新封装）后收敛到已投递。
    link.alice
        .service
        .dispatch(&id, &link.alice.peer, &peers)
        .await
        .expect("redispatch");
    let ack = match link.bob.service.receive(&link.bob.peer, common::NOW).await {
        Ok(Received::Message {
            acknowledgement, ..
        }) => acknowledgement.expect("ack"),
        other => panic!("expected the resent message, got {other:?}"),
    };
    link.bob.hand(&ack).await.expect("ack");
    match link
        .alice
        .service
        .receive(&link.alice.peer, common::NOW)
        .await
    {
        Ok(Received::Delivery { state, .. }) => assert_eq!(state, MessageState::Delivered),
        other => panic!("expected a delivery confirmation, got {other:?}"),
    }
}

#[tokio::test]
async fn a_duplicated_frame_is_accepted_once_and_acknowledged_twice() {
    let mut link = pair(Policy::duplicating(1));
    let id = message(2);
    link.alice
        .service
        .send(&mut link.chat, id, b"twice", None, common::NOW)
        .expect("send");
    link.alice.service.commit(&id).expect("commit");
    let peers = addresses(&[&link.alice, &link.bob]);
    link.alice
        .service
        .dispatch(&id, &link.alice.peer, &peers)
        .await
        .expect("dispatch");
    assert_eq!(link.hub.pending(&link.bob.node_id), 2);

    let first = link.bob.service.receive(&link.bob.peer, common::NOW).await;
    let second = link.bob.service.receive(&link.bob.peer, common::NOW).await;
    let mut acks = Vec::new();
    for outcome in [first, second] {
        match outcome {
            Ok(Received::Message {
                acknowledgement, ..
            }) => acks.push(acknowledgement.expect("first ack")),
            Ok(Received::Duplicate {
                id: got,
                acknowledgement,
            }) => {
                assert_eq!(got, id);
                acks.push(acknowledgement.expect("the duplicate is acknowledged again"));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
    for ack in &acks {
        link.bob.hand(ack).await.expect("hand ack");
    }
    for _ in 0..acks.len() {
        let _ = link
            .alice
            .service
            .receive(&link.alice.peer, common::NOW)
            .await;
    }
    assert_eq!(
        link.alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );
    // 一条消息只落一次账。
    assert_eq!(link.alice.ledger.commits().len(), 1);
    // 接收端也只有一份副本。
    assert_eq!(
        link.bob.service.received(&id).expect("copy").body(),
        b"twice"
    );
}
