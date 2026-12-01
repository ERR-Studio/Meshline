// SPDX-License-Identifier: GPL-3.0-or-later
//! 乱序：会话计数器拒绝跳号，状态机只等重传，不会因为顺序错乱而误判已投递。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageState, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn reordering_is_refused_by_the_session_layer_and_heals_on_retransmission() {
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
    let peers = addresses(&[&alice, &bob]);
    let first = message(3);
    let second = message(4);
    for (id, body) in [(first, b"one".as_slice()), (second, b"two".as_slice())] {
        alice
            .service
            .send(&mut chat, id, body, None, common::NOW)
            .expect("send");
        alice.service.commit(&id).expect("commit");
        alice
            .service
            .dispatch(&id, &alice.peer, &peers)
            .await
            .expect("dispatch");
    }

    // 顺序反了：会话计数器拒绝第二条，状态机本身不受影响。
    hub.swap(&bob.node_id, 0, 1);
    assert!(bob.service.receive(&bob.peer, common::NOW).await.is_err());
    assert_eq!(
        alice.service.state(&first).expect("state"),
        MessageState::OnChainPendingDelivery
    );
    assert_eq!(
        alice.service.state(&second).expect("state"),
        MessageState::OnChainPendingDelivery
    );

    // 第一条按序到达。
    match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message { message, .. }) => assert_eq!(message.id(), first),
        other => panic!("expected the first message, got {other:?}"),
    }

    // 两帧一起重发：第一条命中重复缓存（原样再确认），第二条这才按序被接受。
    let _ = hub.drain(&bob.node_id);
    for id in [first, second] {
        alice
            .service
            .dispatch(&id, &alice.peer, &peers)
            .await
            .expect("redispatched");
    }
    let mut acks = Vec::new();
    for _ in 0..2 {
        match bob.service.receive(&bob.peer, common::NOW).await {
            Ok(Received::Message {
                acknowledgement, ..
            })
            | Ok(Received::Duplicate {
                acknowledgement, ..
            }) => acks.extend(acknowledgement),
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
    for ack in &acks {
        bob.hand(ack).await.expect("hand ack");
    }
    for _ in 0..acks.len() {
        let _ = alice.service.receive(&alice.peer, common::NOW).await;
    }
    for id in [first, second] {
        assert_eq!(
            alice.service.state(&id).expect("state"),
            MessageState::Delivered
        );
    }
}
