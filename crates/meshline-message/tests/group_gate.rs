// SPDX-License-Identifier: GPL-3.0-or-later
//! 收件端的成员门：名单不在就拒收。

mod common;

use common::{Hub, Node, Policy, addresses, establish};
use meshline_core::MessageId;
use meshline_crypto::SenderKey;
use meshline_message::{Group, GroupOutlet, MessageError};
use std::sync::Arc;

#[tokio::test]
async fn a_group_message_without_an_installed_member_list_is_refused() {
    // 门是「失败即拒」的：没有名单就是关着的。查不到名单就放行，等于门在重启之后失效——装配层
    // 每次装上群（含重启恢复）都会登记名单，所以「没有名单」意味着本端根本不该认这个会话的发言。
    let hub = Arc::new(Hub::new(Policy::perfect()));
    let mut alice = Node::new(0, 1, &hub);
    let mut bob = Node::new(1, 2, &hub);
    let _pair = establish(&mut alice, &mut bob);
    let group = Group::create(&alice.public(), "team", [bob.id()]);
    let sender_key = SenderKey::generate(group.id(), 0).expect("sender key");
    let distribution = sender_key
        .distribution(&alice.public(), &alice.device, common::NOW)
        .expect("distribution");
    // bob 有了链，但没有人告诉它这个群有谁在。
    bob.service
        .install_group_chain(
            alice.device_public().descriptor(),
            &distribution,
            group.id(),
        )
        .expect("bob installs the chain");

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
    let id = MessageId::from_bytes([44; MessageId::LEN]);
    alice
        .service
        .send(&mut outlet, id, b"unlisted", None, common::NOW)
        .expect("send");
    alice.service.commit(&id).expect("commit");
    alice
        .service
        .dispatch(&id, &alice.peer, &addresses(&[&alice, &bob]))
        .await
        .expect("dispatch");

    let refused = bob.service.receive(&bob.peer, common::NOW).await;
    assert!(
        matches!(refused, Err(MessageError::NotPermitted { .. })),
        "a group message without a member list is refused, got {refused:?}"
    );
}
