// SPDX-License-Identifier: GPL-3.0-or-later
//! 群管理的授权矩阵：群主可以，成员不行，外人不行，被移出的人发不了消息。
//!
//! 授权有两个落点，这里两条都验：签名只认群主密钥（成员签不出能过校验的记录），权限矩阵只放行
//! 成员发布（被移出的人连发布凭证都拿不到）。三台真实节点、真的 TCP、真的记录广播。

mod support;

use std::time::Duration;

use meshline_node::NodeError;
use meshline_node::config::RoleName;
use support::{Pair, eventually, exchange, session, start_one};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(90);

#[tokio::test]
async fn only_the_owner_manages_the_group_and_only_members_can_send() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let outsider = start_one(&pair.workspace, "c", &[RoleName::Client], false, false).await;
        exchange(&pair.a, &outsider).await;
        session(&pair.a, &pair.b).await;

        let group = pair
            .a
            .create_group("team", vec![pair.b.identity()])
            .await
            .expect("the owner creates the group");
        eventually("b to see the group", || async {
            pair.b.group(group).await.map(|_| ())
        })
        .await;
        let view = pair.b.group(group).await.expect("b holds the group");
        assert_eq!(view.name, "team");
        assert_eq!(view.owner, pair.a.identity());
        assert!(view.members.contains(&pair.b.identity()), "b is a member");
        assert!(
            !view.members.contains(&outsider.identity()),
            "the outsider was never added"
        );

        // 成员：自己的密钥签不出群主签名的记录，本端就拒绝。
        for attempt in [
            pair.b.rename_group(group, "hijacked").await,
            pair.b.add_group_member(group, outsider.identity()).await,
            pair.b.remove_group_member(group, pair.a.identity()).await,
        ] {
            assert!(
                matches!(attempt, Err(NodeError::Message(_))),
                "a member cannot manage the group, got {attempt:?}"
            );
        }

        // 外人：连群记录都没有，管理动作无从谈起。
        for attempt in [
            outsider.rename_group(group, "hijacked").await,
            outsider.add_group_member(group, outsider.identity()).await,
        ] {
            assert!(
                matches!(attempt, Err(NodeError::UnknownGroup { .. })),
                "an outsider does not hold the group, got {attempt:?}"
            );
        }

        // 群主：两种动作都被允许，版本一条条往上走。
        let before = pair
            .a
            .group(group)
            .await
            .expect("a holds the group")
            .revision;
        pair.a
            .rename_group(group, "team-v2")
            .await
            .expect("the owner renames");
        pair.a
            .add_group_member(group, outsider.identity())
            .await
            .expect("the owner adds a member");
        let after = pair
            .a
            .group(group)
            .await
            .expect("a holds the group")
            .revision;
        assert_eq!(after, before + 2);
        // 被拉进来的人现在拿到的是同一个群：改名与加人一起到了。
        eventually("the new member to see the renamed group", || async {
            outsider
                .group(group)
                .await
                .filter(|view| view.name == "team-v2")
                .map(|_| ())
        })
        .await;

        // 被移出的人发不了消息：移出记录到他那儿之后，权限矩阵不再给他发布凭证。
        pair.a
            .remove_group_member(group, pair.b.identity())
            .await
            .expect("the owner removes b");
        eventually("b to apply its removal", || async {
            pair.b
                .group(group)
                .await
                .filter(|view| !view.members.contains(&pair.b.identity()))
                .map(|_| ())
        })
        .await;
        let refused = pair
            .b
            .send_group(group, b"still here?")
            .await
            .expect_err("a removed member cannot send");
        assert!(
            matches!(refused, NodeError::Message(_)),
            "expected the permission matrix to refuse, got {refused:?}"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_member_message_reaches_the_owner_and_run_keys_different_recipients() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;
        let group = pair
            .a
            .create_group("standup", vec![pair.b.identity()])
            .await
            .expect("group created");
        eventually("b to see the group", || async {
            pair.b.group(group).await.map(|_| ())
        })
        .await;

        // 成员在群里发：正文先过成员自己的发送链，再逐设备封好送到群主。
        let id = pair
            .b
            .send_group(group, b"standup: this week")
            .await
            .expect("a member can send");
        let received = eventually("the owner to hold b's message", || async {
            pair.a.received_message(&id).await
        })
        .await;
        assert_eq!(received.body(), b"standup: this week");
        assert_eq!(received.sender(), pair.b.identity());

        // 群主回一条：同一个群、另一个发送者的链，两侧各记各的历史。
        let reply = pair
            .a
            .send_group(group, b"ack")
            .await
            .expect("the owner can send");
        eventually("b to hold the reply", || async {
            pair.b.received_message(&reply).await
        })
        .await;
        let conversation = meshline_node::conversation::ConversationRef::Group(group);
        let page = pair
            .a
            .history_page(conversation, None, 10)
            .await
            .expect("history");
        assert_eq!(
            page.entries.len(),
            2,
            "both messages are in the owner's history"
        );
        assert_eq!(page.entries[0].body, b"standup: this week");
        assert_eq!(page.entries[1].body, b"ack");
    })
    .await
    .expect("bounded");
}
