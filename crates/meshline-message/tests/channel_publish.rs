// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel 可反复发布：一个频道对象发布任意多条，订阅者全部能读。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::Channel;
use meshline_message::{ChannelOutlet, Conversation, Received};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn the_owner_publishes_three_times_and_the_subscriber_reads_all_three() {
    // 一个频道对象反复发布：句柄每次现铸，凭证与随机数一次性，序号接着往下走。
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut owner = Node::new(0, 1, &hub);
    let mut subscriber = Node::new(1, 2, &hub);
    owner.know(&subscriber);
    subscriber.know(&owner);

    let conversation = Conversation::channel(owner.id(), [subscriber.id()]);
    let channel = Channel::create(&owner.public(), "news").expect("channel");
    let grant = channel
        .grant(&owner.identity, &owner.device, &subscriber.device_public())
        .expect("grant");
    let _pair = establish(&mut owner, &mut subscriber);
    subscriber
        .service
        .install_channel_grant(&owner.public(), &grant)
        .expect("install key");

    let bodies: [&[u8]; 3] = [b"release notes", b"release notes 2", b"release notes 3"];
    let mut seen = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        let id = message(11 + index as u8);
        let publisher = conversation.publisher(owner.id()).expect("owner publishes");
        let mut outlet = ChannelOutlet::new(
            conversation.clone(),
            publisher,
            &channel,
            &owner.identity,
            vec![subscriber.id()],
        )
        .expect("outlet");
        owner
            .service
            .send(&mut outlet, id, body, None, common::NOW)
            .unwrap_or_else(|error| panic!("publish {index} failed: {error}"));
        owner.service.commit(&id).expect("commit");
        owner
            .service
            .dispatch(&id, &owner.peer, &addresses(&[&owner, &subscriber]))
            .await
            .expect("dispatch");

        match subscriber
            .service
            .receive(&subscriber.peer, common::NOW)
            .await
        {
            Ok(Received::Message {
                message,
                acknowledgement,
            }) => {
                assert_eq!(message.body(), *body);
                assert_eq!(
                    message.scope(),
                    meshline_message::ReceivedScope::Channel(channel.id())
                );
                if let Some(ack) = acknowledgement {
                    subscriber.hand(&ack).await.expect("hand ack");
                }
                seen.push(message.id());
            }
            other => panic!("expected a channel post, got {other:?}"),
        }
    }
    assert_eq!(seen.len(), 3);
    let distinct: std::collections::BTreeSet<_> = seen.iter().collect();
    assert_eq!(distinct.len(), 3, "三条发布各有自己的消息编号");
}
