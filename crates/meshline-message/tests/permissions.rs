// SPDX-License-Identifier: GPL-3.0-or-later
//! 权限矩阵、发布凭证与「订阅者没有发送路径」的类型事实。

mod common;

use common::{Hub, Node, Policy, establish};
use meshline_core::{IdentityId, MessageId};
use meshline_crypto::SenderKey;
use meshline_message::{
    Conversation, ConversationKind, DirectChat, Group, GroupOutlet, MessageError, Permission, Role,
};
use std::sync::Arc;

fn id(seed: u8) -> IdentityId {
    IdentityId::from_bytes([seed; IdentityId::LEN])
}

#[test]
fn the_permission_matrix_is_one_readable_table() {
    let owner = id(1);
    let member = id(2);
    let subscriber = id(3);
    let outsider = id(4);

    let direct = Conversation::direct(member, owner);
    let group = Conversation::group(owner, [member]);
    let channel = Conversation::channel(owner, [subscriber]);

    // (会话, 身份, 发布, 管理, 接收) —— 每一行对应规格里的一句话。
    let rows = [
        (&direct, owner, true, false, true),
        (&direct, member, true, false, true),
        (&direct, subscriber, false, false, false),
        (&direct, outsider, false, false, false),
        (&group, owner, true, true, true),
        (&group, member, true, false, true),
        (&group, subscriber, false, false, false),
        (&group, outsider, false, false, false),
        (&channel, owner, true, true, true),
        (&channel, subscriber, false, false, true),
        (&channel, member, false, false, false),
        (&channel, outsider, false, false, false),
    ];
    for (conversation, actor, publish, manage, receive) in rows {
        let kind = conversation.kind();
        assert_eq!(
            conversation.allows(&actor, Permission::Publish),
            publish,
            "{kind} publish"
        );
        assert_eq!(
            conversation.allows(&actor, Permission::Manage),
            manage,
            "{kind} manage"
        );
        assert_eq!(
            conversation.allows(&actor, Permission::Receive),
            receive,
            "{kind} receive"
        );
    }
}

#[test]
fn roles_are_assigned_from_the_roster_only() {
    let owner = id(1);
    let channel = Conversation::channel(owner, [id(3)]);
    assert_eq!(channel.role_of(&owner), Role::Owner);
    assert_eq!(channel.role_of(&id(3)), Role::Subscriber);
    assert_eq!(channel.role_of(&id(4)), Role::Outsider);
    assert_eq!(ConversationKind::ALL.len(), 3);
}

#[test]
fn only_the_three_named_kinds_exist() {
    let mut labels = Vec::new();
    for kind in ConversationKind::ALL {
        labels.push(kind.to_string());
        assert_eq!(ConversationKind::from_tag(kind.tag()).expect("tag"), kind);
    }
    assert_eq!(labels, vec!["direct", "group", "channel"]);
    assert!(ConversationKind::from_tag(3).is_err());
}

#[test]
fn a_subscriber_gets_no_publisher_from_the_matrix() {
    let owner = id(1);
    let subscriber = id(2);
    let channel = Conversation::channel(owner, [subscriber]);

    let error = channel.publisher(subscriber).err();
    assert!(matches!(error, Some(MessageError::NotPermitted { .. })));
    assert!(!channel.may_publish(&subscriber));

    // 所有者拿得到凭证，而且凭证上写着是哪一个会话种类。
    let publisher = channel.publisher(owner).expect("owner publishes");
    assert_eq!(publisher.kind(), ConversationKind::Channel);
}

#[tokio::test]
async fn a_publisher_minted_in_one_group_cannot_be_paired_into_another() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let bob = Node::new(1, 2, &hub);
    let carol = Node::new(2, 3, &hub);
    alice.know(&bob);
    alice.know(&carol);

    // bob 是「mine」的成员，却不是「theirs」的成员。
    let mine = Group::create(&alice.public(), "mine", [bob.id()]);
    let theirs = Group::create(&alice.public(), "theirs", [carol.id()]);

    let borrowed = mine
        .conversation()
        .publisher(bob.id())
        .expect("bob is a member of mine");
    let sender_key = SenderKey::generate(theirs.id(), 0).expect("sender key");
    let mut outlet = GroupOutlet::new(
        theirs.conversation().clone(),
        borrowed,
        sender_key,
        vec![carol.id()],
    )
    .expect("the handle itself only checks the kind");

    let error = alice
        .service
        .send(
            &mut outlet,
            MessageId::from_bytes([9; MessageId::LEN]),
            b"not mine",
            None,
            common::NOW,
        )
        .err();
    assert!(matches!(error, Some(MessageError::NotPermitted { .. })));
}

#[tokio::test]
async fn direct_and_group_handles_only_come_from_the_matrix() {
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let mut carol = Node::new(2, 3, &hub);

    let conversation = Conversation::direct(alice.id(), bob.id());
    let peer_side = establish(&mut alice, &mut bob);
    let publisher = conversation
        .publisher(alice.id())
        .expect("member publishes");
    let chat = DirectChat::new(
        conversation,
        publisher,
        bob.id(),
        bob.device_id(),
        peer_side,
    );
    assert!(chat.is_ok());

    let group = Group::create(&alice.public(), "team", [bob.id()]);
    let _to_carol = establish(&mut alice, &mut carol);
    let carol_publisher = group.conversation().publisher(carol.id());
    assert!(carol_publisher.is_err());

    let member_publisher = group
        .conversation()
        .publisher(bob.id())
        .expect("member publishes");
    let sender_key = SenderKey::generate(group.id(), 0).expect("sender key");
    let outlet = GroupOutlet::new(
        group.conversation().clone(),
        member_publisher,
        sender_key,
        vec![alice.id(), carol.id()],
    );
    assert!(outlet.is_ok());
}
