// SPDX-License-Identifier: GPL-3.0-or-later
//! 发送端的边界：无效成员设备只从收件集合里剔除，正文过大在加密之前就被拒绝。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::{Revocation, SenderKey};
use meshline_message::{Group, GroupOutlet, MessageError, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn one_revoked_member_device_does_not_stop_a_group_send() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let mut carol = Node::new(2, 3, &hub);
    let _to_bob = establish(&mut alice, &mut bob);
    let _to_carol = establish(&mut alice, &mut carol);

    // carol 丢了一台设备并吊销了它；吊销记录经联系人簿传到 alice 这边。
    let revocation = Revocation::issue_with_nonce(
        &carol.identity,
        carol.device_public().descriptor(),
        2,
        common::NOW,
        [6u8; 16],
    );
    carol
        .registry
        .revoke(&revocation, carol.identity.public())
        .expect("carol revokes the lost device");
    alice.know(&carol);

    let group = Group::create(&alice.public(), "team", [bob.id(), carol.id()]);
    let sender_key = SenderKey::generate(group.id(), 0).expect("sender key");
    let distribution = sender_key
        .distribution(&alice.public(), &alice.device, common::NOW)
        .expect("distribution");
    bob.service
        .install_group_chain(
            alice.device_public().descriptor(),
            &distribution,
            group.id(),
        )
        .expect("bob installs the chain");
    // 收件端按成员名单拒绝非成员：名单由装配层登记。
    bob.service
        .install_group_members(group.id(), [alice.id(), bob.id(), carol.id()]);

    let publisher = group
        .conversation()
        .publisher(alice.id())
        .expect("member publishes");
    let mut outlet = GroupOutlet::new(
        group.conversation().clone(),
        publisher,
        sender_key,
        vec![bob.id(), carol.id()],
    )
    .expect("outlet");

    let id = message(1);
    alice
        .service
        .send(&mut outlet, id, b"still delivering", None, common::NOW)
        .expect("the revoked device is skipped, the rest still get it");
    alice.service.commit(&id).expect("commit");
    let sent = alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob, &carol]))
        .await
        .expect("dispatch");
    assert_eq!(
        sent, 1,
        "only the still-authorized member device is addressed"
    );

    match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message { message, .. }) => assert_eq!(message.body(), b"still delivering"),
        other => panic!("expected the active member to receive it, got {other:?}"),
    }
}

#[tokio::test]
async fn an_oversized_body_is_refused_before_the_session_key_is_spent() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);

    let conversation = meshline_message::Conversation::direct(alice.id(), bob.id());
    let mine = establish(&mut alice, &mut bob);
    let publisher = conversation.publisher(alice.id()).expect("publisher");
    let mut chat =
        meshline_message::DirectChat::new(conversation, publisher, bob.id(), bob.device_id(), mine)
            .expect("chat");

    let huge = vec![9u8; 5 * 1024 * 1024];
    let error = alice
        .service
        .send(&mut chat, message(2), &huge, None, common::NOW)
        .err();
    assert!(matches!(error, Some(MessageError::BodyTooLarge { .. })));

    // 会话计数器没被动过：同一把会话接下来照常发得出去。
    let id = message(3);
    alice
        .service
        .send(&mut chat, id, b"fits", None, common::NOW)
        .expect("a normal body still sends");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    match bob.service.receive(&bob.peer, common::NOW).await {
        Ok(Received::Message { message, .. }) => assert_eq!(message.body(), b"fits"),
        other => panic!("expected the message after the refusal, got {other:?}"),
    }
}
