// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel：所有者发布、订阅者只收；订阅者在类型上就没有发布路径。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::Channel;
use meshline_message::{
    ChannelOutlet, ChannelSubscription, Conversation, MessageError, MessageState, Received,
};
use std::sync::Arc;

fn message(seed: u8) -> MessageId {
    MessageId::from_bytes([seed; MessageId::LEN])
}

#[tokio::test]
async fn the_owner_publishes_and_subscribers_only_receive() {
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
    // 一对设备先建立会话：Channel 的正文同样要先封好才能上路。
    let _pair = establish(&mut owner, &mut subscriber);

    // 订阅者拿到的是只读句柄：解一条频道消息，没有发布入口。
    let subscription = ChannelSubscription::open(
        conversation.clone(),
        &owner.public(),
        &grant,
        &subscriber.device,
    )
    .expect("open grant");
    assert_eq!(subscription.channel_id(), channel.id());
    subscriber
        .service
        .install_channel_grant(&owner.public(), &grant)
        .expect("install key");

    let publisher = conversation.publisher(owner.id()).expect("owner publishes");
    let mut outlet = ChannelOutlet::new(
        conversation.clone(),
        publisher,
        &channel,
        &owner.identity,
        vec![subscriber.id()],
    )
    .expect("outlet");

    let id = message(1);
    owner
        .service
        .send(&mut outlet, id, b"release notes", None, common::NOW)
        .expect("publish");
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
            assert_eq!(message.body(), b"release notes");
            assert_eq!(message.kind(), meshline_message::ConversationKind::Channel);
            // 收到的东西知道自己来自哪个频道：同一个所有者可能有多个频道。
            assert_eq!(
                message.scope(),
                meshline_message::ReceivedScope::Channel(subscription.channel_id())
            );
            // 频道消息的投递同样要回确认，且确认里没有阅读信息。
            let ack = acknowledgement.expect("ack");
            subscriber.hand(&ack).await.expect("hand ack");
        }
        other => panic!("expected a channel post, got {other:?}"),
    }
    match owner.service.receive(&owner.peer, common::NOW).await {
        Ok(Received::Delivery { state, .. }) => assert_eq!(state, MessageState::Delivered),
        other => panic!("expected a delivery confirmation, got {other:?}"),
    }
    assert_eq!(
        owner.service.state(&id).expect("state"),
        MessageState::Delivered
    );
}

#[tokio::test]
async fn a_subscriber_cannot_publish_by_any_route() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let owner = Node::new(0, 1, &hub);
    let subscriber = Node::new(1, 2, &hub);

    let conversation = Conversation::channel(owner.id(), [subscriber.id()]);
    let channel = Channel::create(&owner.public(), "news").expect("channel");
    let grant = channel
        .grant(&owner.identity, &owner.device, &subscriber.device_public())
        .expect("grant");
    let subscription = ChannelSubscription::open(
        conversation.clone(),
        &owner.public(),
        &grant,
        &subscriber.device,
    )
    .expect("open grant");

    // 第一道门：权限矩阵不给订阅者发发布凭证。
    assert!(matches!(
        conversation.publisher(subscriber.id()),
        Err(MessageError::NotPermitted { .. })
    ));

    // 第二道门：订阅句柄没有、也生不出发送句柄；这里能拿到的只有只读能力。
    assert_eq!(subscription.conversation().kind(), conversation.kind());
    assert_eq!(subscription.epoch(), grant.epoch());
}

#[tokio::test]
async fn a_channel_outlet_requires_the_owner_key() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let owner = Node::new(0, 1, &hub);
    let stranger = Node::new(1, 2, &hub);
    let group = Conversation::channel(owner.id(), [stranger.id()]);
    let channel = Channel::create(&owner.public(), "news").expect("channel");

    // 陌生人用别人的会话取证：矩阵不放行。
    let denied = group.publisher(stranger.id()).err();
    assert!(matches!(denied, Some(MessageError::NotPermitted { .. })));

    // 就算拿到了 Channel 种类的凭证，交出的密钥不是所有者时也构造不出发布句柄。
    let forged = group.publisher(owner.id()).expect("owner is permitted");
    let not_his = Channel::create(&owner.public(), "news").expect("channel");
    let error = meshline_message::ChannelOutlet::new(
        group.clone(),
        forged,
        &not_his,
        &stranger.identity,
        Vec::new(),
    )
    .err();
    assert!(matches!(error, Some(MessageError::NotPermitted { .. })));

    // 所有者自己可以。
    let outlet = meshline_message::ChannelOutlet::new(
        group,
        forged,
        &channel,
        &owner.identity,
        vec![stranger.id()],
    );
    assert!(outlet.is_ok());
}
