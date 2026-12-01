// SPDX-License-Identifier: GPL-3.0-or-later
//! 附件只以引用进入消息；存储接缝只收到密封后的字节。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageError, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn the_message_carries_a_blob_reference_and_the_store_cannot_read_it() {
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
        .send(
            &mut chat,
            id,
            b"see attached",
            Some(b"quarterly-numbers"),
            common::NOW,
        )
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");

    let stored = alice.blobs.puts();
    assert_eq!(stored.len(), 1);
    assert!(
        !stored[0]
            .as_bytes()
            .windows(b"quarterly-numbers".len())
            .any(|window| window == b"quarterly-numbers")
    );

    let reference = match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message {
            message,
            acknowledgement,
        }) => {
            assert_eq!(message.body(), b"see attached");
            bob.hand(&acknowledgement.expect("ack")).await.expect("ack");
            message.attachment()
        }
        other => panic!("expected a message, got {other:?}"),
    };
    // 收件人拿到的只是一个引用：正文要从内容存放接缝另取。
    assert!(reference.is_some());
}

#[tokio::test]
async fn an_attachment_bigger_than_one_sealed_bucket_is_refused() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let huge = vec![7u8; 5 * 1024 * 1024];
    let error = alice
        .service
        .send(&mut chat, message(2), b"", Some(&huge), common::NOW)
        .err();
    assert!(matches!(
        error,
        Some(MessageError::AttachmentTooLarge { .. })
    ));
    assert!(alice.blobs.puts().is_empty());
}
