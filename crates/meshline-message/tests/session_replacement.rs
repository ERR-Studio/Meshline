// SPDX-License-Identifier: GPL-3.0-or-later
//! 一次握手不该让已经在路上的字节变得解不开。
//!
//! 传输层一帧一条流，到达顺序不受保证；接收端每台设备也只留一条会话与一条封装密钥。如果重新
//! 握手把它们整个换掉，那么用旧密钥封好、还在路上的正文与确认就再也解不开——发送方那边会永远
//! 停在「已上链待投递」，而接收方其实已经看到了那条消息。下面两条断言的就是这条性质的两半。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageState, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn a_body_sealed_before_a_new_handshake_still_opens() {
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

    // 用它这条会话封好、发出去，但先不让它到 Bob 手上。
    let id = message(7);
    alice
        .service
        .send(&mut chat, id, "已经在路上".as_bytes(), None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");

    // 在它到达之前重新握手：接收端此时装的是新会话。
    let _again = establish(&mut alice, &mut bob);

    // 旧会话封好的这条正文仍然必须能解开。
    match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message { message, .. }) => {
            assert_eq!(message.id(), id);
            assert_eq!(message.body(), "已经在路上".as_bytes());
        }
        other => panic!("the body sealed under the replaced session was lost: {other:?}"),
    }
}

#[tokio::test]
async fn an_acknowledgement_sealed_before_a_new_handshake_still_opens() {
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

    let id = message(9);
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

    // Bob 收到并封好确认，但先不让它回到 Alice。
    let acknowledgement = match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message {
            acknowledgement, ..
        }) => acknowledgement.expect("a new message gets an acknowledgement"),
        other => panic!("expected a message, got {other:?}"),
    };

    // 在确认到达之前重新握手：发送端此时装的是新的封装密钥。
    let _again = establish(&mut alice, &mut bob);

    bob.hand(&acknowledgement).await.expect("hand the ack");
    match alice.service.receive(&alice.peer, common::NOW).await {
        Ok(Received::Delivery { id: got, state }) => {
            assert_eq!(got, id);
            assert_eq!(state, MessageState::Delivered);
        }
        other => panic!("the acknowledgement sealed under the replaced key was lost: {other:?}"),
    }
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );
}
