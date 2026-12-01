// SPDX-License-Identifier: GPL-3.0-or-later
//! 群消息的已投递指「到达全部成员设备」：只到一个成员时仍是已上链待投递。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::SenderKey;
use meshline_message::{Group, GroupOutlet, MessageError, MessageState, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn a_group_message_needs_every_member_device_to_confirm() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let mut carol = Node::new(2, 3, &hub);
    alice.know(&bob);
    alice.know(&carol);
    bob.know(&alice);
    carol.know(&alice);

    let group = Group::create(&alice.public(), "team", [bob.id(), carol.id()]);
    let _to_bob = establish(&mut alice, &mut bob);
    let _to_carol = establish(&mut alice, &mut carol);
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
    carol
        .service
        .install_group_chain(
            alice.device_public().descriptor(),
            &distribution,
            group.id(),
        )
        .expect("carol installs the chain");
    // 收件端按成员名单拒绝非成员：名单由装配层登记。
    let members = [alice.id(), bob.id(), carol.id()];
    bob.service.install_group_members(group.id(), members);
    carol.service.install_group_members(group.id(), members);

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

    let id = message(2);
    alice
        .service
        .send(&mut outlet, id, b"all hands", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob, &carol]))
        .await
        .expect("dispatch");

    let bob_ack = first_ack(bob.service.receive(&bob.peer, common::NOW).await);
    bob.hand(&bob_ack).await.expect("bob acks");
    assert!(
        alice
            .service
            .receive(&alice.peer, common::NOW)
            .await
            .is_ok(),
        "the first acknowledgement must be accepted"
    );
    // 只有一个人确认：还没到已投递（群消息指到达全部成员设备）。
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::OnChainPendingDelivery
    );

    let carol_ack = first_ack(carol.service.receive(&carol.peer, common::NOW).await);
    carol.hand(&carol_ack).await.expect("carol acks");
    match alice.service.receive(&alice.peer, common::NOW).await {
        Ok(Received::Delivery { state, .. }) => assert_eq!(state, MessageState::Delivered),
        other => panic!("expected a delivery confirmation, got {other:?}"),
    }
    assert_eq!(
        alice.service.state(&id).expect("state"),
        MessageState::Delivered
    );
}

#[tokio::test]
async fn a_stale_sender_key_distribution_cannot_roll_a_chain_back() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let group = Group::create(&alice.public(), "team", [bob.id()]);
    let device = alice.device_public();
    let descriptor = device.descriptor();

    let mut sender_key = SenderKey::generate(group.id(), 0).expect("sender key");
    let epoch_zero = sender_key
        .distribution(&alice.public(), &alice.device, common::NOW)
        .expect("epoch 0 distribution");
    bob.service
        .install_group_chain(descriptor, &epoch_zero, group.id())
        .expect("first distribution");

    sender_key.advance_epoch().expect("next epoch");
    let epoch_one = sender_key
        .distribution(&alice.public(), &alice.device, common::NOW)
        .expect("epoch 1 distribution");
    bob.service
        .install_group_chain(descriptor, &epoch_one, group.id())
        .expect("the chain moves forward");

    // 重放旧纪元的分发记录必须被拒绝，否则接收端会被回滚到旧链。
    let replay = bob
        .service
        .install_group_chain(descriptor, &epoch_zero, group.id());
    assert!(matches!(
        replay,
        Err(MessageError::Crypto(
            meshline_crypto::CryptoError::StaleDistribution { .. }
        ))
    ));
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
