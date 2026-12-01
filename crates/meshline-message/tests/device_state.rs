// SPDX-License-Identifier: GPL-3.0-or-later
//! 设备授权状态与失败发送：吊销、过期、以及「发不出去也不该白烧一把会话钥匙」。

mod common;

use common::{Hub, Node, Policy, establish};
use meshline_core::MessageId;
use meshline_message::{Conversation, DirectChat, MessageError};
use std::sync::Arc;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn a_revoked_device_can_neither_receive_nor_be_trusted() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    // bob 吊销了自己的设备，并把新的登记簿交给联系人（传播细节见规格 §9#5）。
    let revocation = meshline_crypto::Revocation::issue_with_nonce(
        &bob.identity,
        bob.device_public().descriptor(),
        2,
        common::NOW,
        [5u8; 16],
    );
    bob.registry
        .revoke(&revocation, bob.identity.public())
        .expect("revoke the lost device");
    alice.know(&bob);

    let error = alice
        .service
        .send(&mut chat, message(1), b"too late", None, common::NOW)
        .err();
    assert!(matches!(error, Some(MessageError::Crypto(_))));
    assert!(alice.ledger.commits().is_empty());
}

#[tokio::test]
async fn an_expired_device_authorization_stops_new_traffic() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    // 90 天有效期过后，同一台设备不再被接受（ADR-0006）。
    let much_later = common::NOW + 120 * DAY_MS;
    let error = alice
        .service
        .send(&mut chat, message(2), b"stale", None, much_later)
        .err();
    assert!(matches!(
        error,
        Some(MessageError::Crypto(
            meshline_crypto::CryptoError::AuthorizationExpired { .. }
        ))
    ));
}

#[tokio::test]
async fn a_failed_send_does_not_consume_a_session_counter() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    // 过期设备让这一发在加密之前就被拦下：会话计数器不该被动过。
    let much_later = common::NOW + 120 * DAY_MS;
    let error = alice
        .service
        .send(&mut chat, message(3), b"refused", None, much_later)
        .err();
    assert!(matches!(
        error,
        Some(MessageError::Crypto(
            meshline_crypto::CryptoError::AuthorizationExpired { .. }
        ))
    ));

    // 同一把会话接着发：计数器仍在零，对端解得开。
    let id = message(4);
    alice
        .service
        .send(&mut chat, id, b"second try", None, common::NOW)
        .expect("send at a valid time");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &common::addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(meshline_message::Received::Message { message, .. }) => {
            assert_eq!(message.body(), b"second try")
        }
        other => panic!("the recipient must be able to decrypt, got {other:?}"),
    }
}

#[tokio::test]
async fn a_direct_session_only_addresses_the_device_it_was_established_with() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    alice.know(&bob);

    // bob 的第二台设备也登记进 alice 的联系人簿，并被他自己的登记簿授权。
    let laptop = meshline_crypto::DeviceKeys::from_seed(&meshline_crypto::Seed::from_bytes(
        [77; meshline_crypto::Seed::LEN],
    ));
    bob.registry
        .authorize(
            &meshline_crypto::device::DeviceAuthorization::issue_with_nonce(
                &bob.identity,
                laptop.public().descriptor(),
                "laptop",
                2,
                common::NOW,
                [8u8; 16],
            )
            .expect("label fits"),
            bob.identity.public(),
            common::NOW,
        )
        .expect("authorize the laptop");
    alice
        .service
        .trust_device(bob.public(), laptop.public().clone(), bob.registry.clone());

    let conversation = Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine).expect("chat");

    let id = message(4);
    alice
        .service
        .send(&mut chat, id, b"phone only", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    let sent = alice
        .service
        .dispatch(&id, &alice.peer, &common::addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    // 会话把两**台**设备绑在一起，所以只封给会话里的那一台，而不是同一身份的所有设备。
    assert_eq!(sent, 1);
}
