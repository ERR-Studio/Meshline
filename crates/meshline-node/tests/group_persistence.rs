//! 群活过重启：群状态在盘上，重启之后历史仍然走得到。
//!
//! 重启是真的新节点对象（会话、群表、发送链全丢），数据目录不变。历史文件一直都在，但如果没有群
//! 状态，界面就再没有路径走到那个会话——所以这条验的是「重启之后群还在，而且它名下的历史读得出来」。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::NodeError;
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
        let restarted = Node::start(&config_b)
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
async fn creating_the_same_group_twice_is_refused_rather_than_reset() {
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
        // 群标识由「群主 + 群名」派生：同名再来一次不是新建，而是同一个群。要是允许它新建，
        // 版本号会从 2 掉回 1、发送链换成新的，成员那边会拒绝之后所有记录。
        let again = pair.a.create_group("team", vec![pair.b.identity()]).await;
        assert!(
            matches!(again, Err(NodeError::DuplicateGroup { .. })),
            "creating the same group twice is refused, got {again:?}"
        );
        let view = pair
            .a
            .group(group)
            .await
            .expect("the original group is untouched");
        assert_eq!(
            view.revision, before,
            "the group was not reset to a fresh log"
        );
        assert_eq!(pair.a.groups().await.len(), 1, "still exactly one group");
    })
    .await
    .expect("bounded");
}
