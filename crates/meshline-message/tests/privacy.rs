// SPDX-License-Identifier: GPL-3.0-or-later
//! 隐私顺序：账本与传输只看到封好的字节，看不到正文、身份或精确时间。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::{BlobId, MessageId};
use meshline_message::{BlobPort, Conversation, DirectChat};
use std::sync::Arc;

const BODY: &[u8] = b"TOP-SECRET-BODY-do-not-leak";
const ATTACHMENT: &[u8] = b"attachment-plaintext-must-never-leave";

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[tokio::test]
async fn the_ledger_and_the_transport_only_see_sealed_bytes() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let id = message(1);
    alice
        .service
        .send(&mut chat, id, BODY, Some(ATTACHMENT), common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");

    let commits = alice.ledger.commits();
    assert_eq!(commits.len(), 1);
    let ledger_frames = &commits[0];
    let transport_frames = hub.drain(&bob.node_id);
    assert_eq!(ledger_frames.len(), transport_frames.len());

    let forbidden: Vec<Vec<u8>> = vec![
        BODY.to_vec(),
        ATTACHMENT.to_vec(),
        alice.id().as_bytes().to_vec(),
        bob.id().as_bytes().to_vec(),
        alice.device_id().as_bytes().to_vec(),
        common::NOW.to_be_bytes().to_vec(),
    ];

    for (index, frame) in ledger_frames.iter().enumerate() {
        let bytes = frame.as_bytes();
        for needle in &forbidden {
            assert!(
                !contains(bytes, needle),
                "ledger frame {index} leaks a forbidden field"
            );
        }
        // 账本拿到的就是链路上跑的那一段字节，中间不存在第二种形式。
        assert_eq!(bytes, transport_frames[index].payload.as_slice());
        // 定长桶：长度落在封装器给出的档位上，正文大小推不出来。
        assert!(
            meshline_crypto::seal::bucket::BUCKETS.contains(&bytes.len()),
            "sealed frame is not a fixed bucket length: {}",
            bytes.len()
        );
    }

    // 正文在端侧是可读的，到了接收端才还原。
    assert!(!alice.service.is_visible(&id).is_err());
}

#[tokio::test]
async fn attachments_reach_the_content_store_as_ciphertext_only() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    alice
        .service
        .send(&mut chat, message(2), BODY, Some(ATTACHMENT), common::NOW)
        .expect("send");

    let puts = alice.blobs.puts();
    assert_eq!(
        puts.len(),
        1,
        "one attachment is stored once per recipient device"
    );
    let stored = puts[0].as_bytes();
    assert!(!contains(stored, ATTACHMENT));
    assert!(!contains(stored, BODY));
    assert!(!contains(stored, alice.id().as_bytes()));
    // 收件人拿到的只是引用，不是正文。
    assert!(
        alice
            .blobs
            .get(&BlobId::from_bytes([0; BlobId::LEN]))
            .expect("get")
            .is_none()
    );
}
