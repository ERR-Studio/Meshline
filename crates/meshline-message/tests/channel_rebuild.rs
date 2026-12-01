// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel 重建：纪元抬高，订阅者重新收到分发才跟得上，重发的旧信封不能把钥匙换回去。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::Channel;
use meshline_message::{ChannelKeyUpdate, ChannelOutlet, Conversation, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn a_subscriber_follows_a_rebuild_and_a_late_old_envelope_is_refused() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut owner = Node::new(0, 1, &hub);
    let mut subscriber = Node::new(1, 2, &hub);
    owner.know(&subscriber);
    subscriber.know(&owner);

    let conversation = Conversation::channel(owner.id(), [subscriber.id()]);
    let first = Channel::create(&owner.public(), "news").expect("channel");
    let old_grant = first
        .grant(&owner.identity, &owner.device, &subscriber.device_public())
        .expect("grant");
    let _pair = establish(&mut owner, &mut subscriber);

    // 第 0 代：订阅者拿到分发，读得到这一代封出来的消息。
    assert_eq!(
        subscriber
            .service
            .install_channel_grant(&owner.public(), &old_grant)
            .expect("install the first grant"),
        ChannelKeyUpdate::Installed
    );
    let publisher = conversation.publisher(owner.id()).expect("owner publishes");
    let mut outlet = ChannelOutlet::new(
        conversation.clone(),
        publisher,
        &first,
        &owner.identity,
        vec![subscriber.id()],
    )
    .expect("outlet");
    let before = message(2);
    owner
        .service
        .send(
            &mut outlet,
            before,
            b"before the rebuild",
            None,
            common::NOW,
        )
        .expect("publish");
    owner.service.commit(&before).expect("commit");
    owner
        .service
        .dispatch(&before, &owner.peer, &addresses(&[&owner, &subscriber]))
        .await
        .expect("dispatch");
    match subscriber
        .service
        .receive(&subscriber.peer, common::NOW)
        .await
    {
        Ok(Received::Message { message, .. }) => {
            assert_eq!(message.body(), b"before the rebuild");
        }
        other => panic!("expected a channel post, got {other:?}"),
    }

    // 所有者用同一个名字重建：标识不变、纪元抬高、钥匙重生成，并重新分发一次。
    let rebuilt = Channel::recreate(&owner.public(), "news", first.epoch()).expect("recreate");
    assert_eq!(rebuilt.id(), first.id());
    let new_grant = rebuilt
        .grant(&owner.identity, &owner.device, &subscriber.device_public())
        .expect("grant");
    assert_eq!(new_grant.epoch(), 1);
    assert_eq!(
        subscriber
            .service
            .install_channel_grant(&owner.public(), &new_grant)
            .expect("install the new grant"),
        ChannelKeyUpdate::Installed
    );

    // 上一代的那份信封此刻才到：纪元更低，被拒——装上去就等于把新钥匙换回旧的。
    assert_eq!(
        subscriber
            .service
            .install_channel_grant(&owner.public(), &old_grant)
            .expect("a replay still verifies"),
        ChannelKeyUpdate::Stale
    );

    // 跟上之后，重建那一代封出来的消息读得到。
    let publisher = conversation.publisher(owner.id()).expect("owner publishes");
    let mut outlet = ChannelOutlet::new(
        conversation,
        publisher,
        &rebuilt,
        &owner.identity,
        vec![subscriber.id()],
    )
    .expect("outlet");
    let after = message(3);
    owner
        .service
        .send(&mut outlet, after, b"after the rebuild", None, common::NOW)
        .expect("publish");
    owner.service.commit(&after).expect("commit");
    owner
        .service
        .dispatch(&after, &owner.peer, &addresses(&[&owner, &subscriber]))
        .await
        .expect("dispatch");
    match subscriber
        .service
        .receive(&subscriber.peer, common::NOW)
        .await
    {
        Ok(Received::Message { message, .. }) => {
            assert_eq!(message.body(), b"after the rebuild");
        }
        other => panic!("expected the rebuilt channel's post, got {other:?}"),
    }
}
