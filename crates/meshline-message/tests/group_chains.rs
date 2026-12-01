// SPDX-License-Identifier: GPL-3.0-or-later
//! 群钥链的索引与前进规则：同一个发送设备在两个群里各有一条链，旧分发记录不许回滚。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::{GroupId, SenderKey};
use meshline_message::{Group, GroupOutlet, MessageError, Received, ReceivedScope};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn two_groups_shared_with_one_device_keep_separate_chains() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let _pair = establish(&mut alice, &mut bob);

    let research = Group::create(&alice.public(), "research", [bob.id()]);
    let ops = Group::create(&alice.public(), "ops", [bob.id()]);
    let device = alice.device_public();
    let peers = addresses(&[&alice, &bob]);

    for (group, key_seed) in [(&research, 11u8), (&ops, 22u8)] {
        let sender_key = SenderKey::generate(group.id(), 0).expect("sender key");
        let distribution = sender_key
            .distribution(&alice.public(), &alice.device, common::NOW)
            .expect("distribution");
        bob.service
            .install_group_chain(device.descriptor(), &distribution, group.id())
            .expect("bob installs the chain");
        // 收件端按成员名单拒绝非成员：名单由装配层登记，测试里就是这里。
        bob.service
            .install_group_members(group.id(), [alice.id(), bob.id()]);

        let publisher = group
            .conversation()
            .publisher(alice.id())
            .expect("member publishes");
        let mut outlet = GroupOutlet::new(
            group.conversation().clone(),
            publisher,
            sender_key,
            vec![bob.id()],
        )
        .expect("outlet");
        let id = message(key_seed);
        alice
            .service
            .send(&mut outlet, id, group.name().as_bytes(), None, common::NOW)
            .expect("send");
        alice.service.commit(&id).expect("commit");
        alice
            .service
            .dispatch(&id, &alice.peer, &peers)
            .await
            .expect("dispatch");
    }

    for (group, key_seed) in [(&research, 11u8), (&ops, 22u8)] {
        match bob.service.receive(&bob.peer, common::NOW).await {
            Ok(Received::Message { message, .. }) => {
                assert_eq!(message.body(), group.name().as_bytes());
                assert_eq!(message.scope(), ReceivedScope::Group(group.id()));
            }
            other => panic!("expected a group message, got {other:?}"),
        }
        let _ = key_seed;
    }
}

#[tokio::test]
async fn an_equal_epoch_distribution_cannot_roll_the_chain_back() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let _pair = establish(&mut alice, &mut bob);

    let group = Group::create(&alice.public(), "team", [bob.id()]);
    let device = alice.device_public();
    let sender_key = SenderKey::generate(group.id(), 0).expect("sender key");
    let distribution = sender_key
        .distribution(&alice.public(), &alice.device, common::NOW)
        .expect("distribution");
    bob.service
        .install_group_chain(device.descriptor(), &distribution, group.id())
        .expect("bob installs the chain");
    bob.service
        .install_group_members(group.id(), [alice.id(), bob.id()]);

    // 收一条消息，接收链前进到下一个序号。
    let publisher = group
        .conversation()
        .publisher(alice.id())
        .expect("member publishes");
    let mut outlet = GroupOutlet::new(
        group.conversation().clone(),
        publisher,
        sender_key,
        vec![bob.id()],
    )
    .expect("outlet");
    let id = message(33);
    alice
        .service
        .send(&mut outlet, id, b"first", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");
    assert!(matches!(
        bob.service.receive(&bob.peer, common::NOW).await,
        Ok(Received::Message { .. })
    ));

    // 重放同一纪元的旧分发记录：纪元没退，但序号退了，同样必须拒绝。
    let replay = bob
        .service
        .install_group_chain(device.descriptor(), &distribution, group.id());
    assert!(matches!(
        replay,
        Err(MessageError::Crypto(
            meshline_crypto::CryptoError::StaleDistribution { .. }
        ))
    ));
    let _: GroupId = group.id();
}
