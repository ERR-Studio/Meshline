// SPDX-License-Identifier: GPL-3.0-or-later
//! 群活过重启：群状态在盘上，重启之后历史仍然走得到。
//!
//! 重启是真的新节点对象（会话、群表、发送链全丢），数据目录不变。历史文件一直都在，但如果没有群
//! 状态，界面就再没有路径走到那个会话——所以这条验的是「重启之后群还在，而且它名下的历史读得出来」。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::conversation::ConversationRef;
use support::{Pair, eventually, session};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(90);

#[tokio::test]
async fn a_group_and_its_history_outlive_a_restart() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let config_b = pair.workspace.path().join("b/config.toml");
        session(&pair.a, &pair.b).await;

        let group = pair
            .a
            .create_group("standup", vec![pair.b.identity()])
            .await
            .expect("the owner creates the group");
        eventually("b to hold the group", || async {
            pair.b.group(group).await.map(|_| ())
        })
        .await;
        pair.a
            .send_group(group, b"monday notes")
            .await
            .expect("the owner publishes to the group");
        eventually("b to record the group message", || async {
            let page = pair
                .b
                .history_page(ConversationRef::Group(group), None, 10)
                .await
                .ok()?;
            (page.entries.len() == 1).then_some(())
        })
        .await;

        // 同一个数据目录，新的节点对象。群的版本、记录、成员都从盘上重放出来。
        pair.b.shutdown().await.expect("b stops");
        let restarted = Node::start_with_vault(&config_b, pair.workspace.vault("b"), None)
            .await
            .expect("b restarts from the same data directory");
        let view = restarted
            .group(group)
            .await
            .expect("the group is still on this node after a restart");
        assert_eq!(view.name, "standup");
        assert_eq!(view.owner, pair.a.identity());
        assert!(view.members.contains(&restarted.identity()));
        let page = restarted
            .history_page(ConversationRef::Group(group), None, 10)
            .await
            .expect("the group history reads back");
        assert_eq!(page.entries.len(), 1, "the group's history survived too");
        assert_eq!(page.entries[0].body, b"monday notes");

        restarted
            .shutdown()
            .await
            .expect("the restarted node stops");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn creating_the_same_group_twice_resumes_it_rather_than_resetting_it() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;
        let group = pair
            .a
            .create_group("team", vec![pair.b.identity()])
            .await
            .expect("the owner creates the group");
        let before = pair
            .a
            .group(group)
            .await
            .expect("the group exists")
            .revision;
        // 群标识由「群主 + 群名」派生：同名再来一次不是新建，而是同一个群。绝不覆盖它——那会把
        // 版本号打回 1、换掉发送链，成员那边会拒绝之后所有记录。这次多要一个人，那个人该被补进来。
        let outsider = meshline_core::IdentityId::from_bytes([0x77; 32]);
        let again = pair
            .a
            .create_group("team", vec![pair.b.identity(), outsider])
            .await;
        // 重试返回同一个群：不新建、不换钥匙，只把这次要求加的成员补上。
        assert_eq!(again.expect("the retry resumes the group"), group);
        let view = pair.a.group(group).await.expect("the group is still here");
        assert!(
            view.revision >= before,
            "the group moves forward, never back to a fresh log"
        );
        assert!(
            view.members.contains(&pair.b.identity()),
            "b is still a member"
        );
        assert!(
            view.members.contains(&outsider),
            "the retry added the member the first attempt missed"
        );
        assert_eq!(pair.a.groups().await.len(), 1, "still exactly one group");
    })
    .await
    .expect("bounded");
}
