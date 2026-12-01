// SPDX-License-Identifier: GPL-3.0-or-later
//! 投递确认驱动状态机：确认到达才叫已投递，而且确认里没有任何阅读信息。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageState, Received};

use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn the_receiver_acknowledgement_is_what_makes_a_message_delivered() {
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
        .send(&mut chat, id, b"ping", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");

    // 已经上链、也已经发到链路上，但接收方还没确认：仍然是第二态。
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );

    let acknowledgement = match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message {
            message,
            acknowledgement,
        }) => {
            assert_eq!(message.id(), id);
            assert_eq!(message.body(), b"ping");
            assert_eq!(message.sender(), alice.id());
            acknowledgement.expect("a new message gets an acknowledgement")
        }
        other => panic!("expected a message, got {other:?}"),
    };
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );

    bob.hand(&acknowledgement).await.expect("hand the ack");
    match alice.service.receive(&alice.peer, common::NOW).await {
        Ok(Received::Delivery { id: got, state }) => {
            assert_eq!(got, id);
            assert_eq!(state, MessageState::Delivered);
        }
        other => panic!("expected a delivery confirmation, got {other:?}"),
    }
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );
    // 投递确认不改可见性、不写墓碑，也没有任何可读的东西可记。
    assert!(alice.service.is_visible(&id).expect("visible"));
    assert!(alice.ledger.tombstones().is_empty());
}

#[tokio::test]
async fn a_duplicated_acknowledgement_is_idempotent() {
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

    let id = message(3);
    alice
        .service
        .send(&mut chat, id, b"once", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    let ack = first_ack(bob.service.receive(&bob.peer, common::NOW).await);
    bob.hand(&ack).await.expect("first ack");
    assert!(
        alice
            .service
            .receive(&alice.peer, common::NOW)
            .await
            .is_ok(),
        "the first acknowledgement must be accepted"
    );
    bob.hand(&ack).await.expect("duplicate ack");
    // 同一段确认字节第二次到达：要么被当作重复报文，要么被再受理一次——两种都不得改状态。
    match alice.service.receive(&alice.peer, common::NOW).await {
        Ok(Received::Delivery { state, .. }) => assert_eq!(state, MessageState::Delivered),
        Ok(Received::Duplicate { id: got, .. }) => assert_eq!(got, id),
        other => panic!("duplicate ack must be idempotent, got {other:?}"),
    }
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );
    assert_eq!(alice.ledger.commits().len(), 1);
}

/// 取出一条消息的投递确认。
fn first_ack(
    result: Result<Received, meshline_message::MessageError>,
) -> meshline_message::Delivery {
    match result {
        Ok(Received::Message {
            acknowledgement, ..
        }) => acknowledgement.expect("ack"),
        other => panic!("expected a message, got {other:?}"),
    }
}
