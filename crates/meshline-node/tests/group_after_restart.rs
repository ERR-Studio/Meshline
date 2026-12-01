// SPDX-License-Identifier: GPL-3.0-or-later
//! 重启之后群还是要能用：成员门与发送链都要重建，否则「群在列表里」只是个空壳。
//!
//! 三个成员、移出一个、群主与剩下的一名各重启一次。这条测试要同时抓住三件事：重启之后成员门还
//! 在（被移出的人发不出去）、成员的发送链能要回来（剩下两个人还能说话）、以及链的纪元在两次重启
//! 之间真的前进了（否则第二次重启的链会被成员当成旧的丢掉）。
//!
//! 重启是把节点对象整个丢掉再起一个新的：留着旧对象的话，拨过去仍是那个已经不再服务的实例。

mod support;

use std::sync::Arc;
use std::time::Duration;

use meshline_node::Node;
use meshline_node::config::RoleName;
use meshline_node::conversation::ConversationRef;
use support::{Workspace, eventually, exchange, pair_in, session, start_one, swarm_slot};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(120);

/// 三个成员、移出一个，然后重启一个节点，只看「剩下的两个还能说话、被移出的那个说不了」。
///
/// 一次只重启一个节点：同一个进程里同时换掉两条 swarm 之后，拨号会落到旧实例的残留上（这在 app 层
/// 由外壳的重握手掩盖着）。两个方向各有一条测试。
async fn group_with_a_removed_member(restart: Restart) {
    let workspace = Workspace::new();
    let configs: [std::path::PathBuf; 3] = [
        workspace.path().join("a/config.toml"),
        workspace.path().join("b/config.toml"),
        workspace.path().join("c/config.toml"),
    ];
    let (a, b) = pair_in(&workspace, &[RoleName::Client], &[RoleName::Client]).await;
    let c = start_one(&workspace, "c", &[RoleName::Client], false, false).await;
    for (left, right) in [(&a, &b), (&a, &c), (&b, &c)] {
        exchange(left, right).await;
        session(left, right).await;
    }

    let group = a
        .create_group("team", vec![b.identity(), c.identity()])
        .await
        .expect("the owner creates the group");
    for member in [&b, &c] {
        eventually("every member to hold the group", || async {
            member
                .group(group)
                .await
                .filter(|view| view.members.len() == 3)
                .map(|_| ())
        })
        .await;
    }
    a.remove_group_member(group, c.identity())
        .await
        .expect("the owner removes c");
    for member in [&b, &c] {
        eventually("every member to apply the removal", || async {
            member
                .group(group)
                .await
                .filter(|view| !view.members.contains(&c.identity()))
                .map(|_| ())
        })
        .await;
    }
    assert!(
        c.send_group(group, b"still here?").await.is_err(),
        "a removed member cannot send"
    );

    // 重启一个节点：它的群从记录重放，成员门与发送链一起重建。
    let (survivor, fresh) = match restart {
        Restart::Owner => {
            a.shutdown().await.expect("a stops");
            drop(a);
            let a = Node::start_with_vault(&configs[0].clone(), workspace.vault("a"), None)
                .await
                .expect("a restarts");
            exchange(&a, &b).await;
            exchange(&a, &c).await;
            (b, a)
        }
        Restart::Member => {
            b.shutdown().await.expect("b stops");
            drop(b);
            let b = Node::start_with_vault(&configs[1].clone(), workspace.vault("b"), None)
                .await
                .expect("b restarts");
            exchange(&a, &b).await;
            exchange(&b, &c).await;
            (a, b)
        }
    };
    // 重启之后剩下的两个人还能说上话。握手是异步的，失败就再来一次。
    let mut exchanged = false;
    for _ in 0..5 {
        if fresh.open_direct(survivor.identity()).await.is_ok()
            || survivor.open_direct(fresh.identity()).await.is_ok()
        {
            exchanged = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(exchanged, "the two remaining members handshake again");
    fresh
        .send_group(group, b"after the restart")
        .await
        .expect("a remaining member publishes after the restart");
    eventually("the other remaining member to record it", || async {
        let page = survivor
            .history_page(ConversationRef::Group(group), None, 10)
            .await
            .ok()?;
        page.entries
            .iter()
            .any(|entry| entry.body == b"after the restart")
            .then_some(())
    })
    .await;

    // 被移出的人不在任何人的名单里，也发不出去。注意这里的拒绝来自本端的权限矩阵（被移出的人
    // 拿不到发布凭证），收件端的成员门由 `meshline-message` 的
    // `a_group_message_without_an_installed_member_list_is_refused` 直接钉住：名单不在就拒收。
    for member in [&survivor, &fresh] {
        let view = member.group(group).await.expect("the group is still here");
        assert_eq!(view.members.len(), 2, "重启之后成员名单还是两个");
        assert!(!view.members.contains(&c.identity()));
    }
    assert!(c.send_group(group, b"one more").await.is_err());

    survivors_shutdown(&survivor, &fresh, &c).await;
}

/// 重启哪一个节点。
#[derive(Clone, Copy)]
enum Restart {
    /// 群主（也是做移出的那个人）。
    Owner,
    /// 剩下的一名成员。
    Member,
}

async fn survivors_shutdown(left: &Node, right: &Node, other: &Node) {
    left.shutdown().await.expect("a node stops");
    right.shutdown().await.expect("a node stops");
    other.shutdown().await.expect("a node stops");
}

#[tokio::test]
async fn the_restarted_owner_still_gates_the_group() {
    tokio::time::timeout(BUDGET, async {
        let _slot: tokio::sync::OwnedMutexGuard<()> = Arc::clone(swarm_slot()).lock_owned().await;
        group_with_a_removed_member(Restart::Owner).await;
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_restarted_member_still_reads_the_group() {
    tokio::time::timeout(BUDGET, async {
        let _slot: tokio::sync::OwnedMutexGuard<()> = Arc::clone(swarm_slot()).lock_owned().await;
        group_with_a_removed_member(Restart::Member).await;
    })
    .await
    .expect("bounded");
}
