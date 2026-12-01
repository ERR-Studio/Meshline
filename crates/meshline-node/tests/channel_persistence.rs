//! 频道活过重启：记录在盘上、历史读得到、钥匙不在本端要明说。
//!
//! 频道密钥不落盘（见 `node::channel_store`），所以重启之后本端记得「有这个频道、它属于谁」，但不持有
//! 它的钥匙。要紧的是**会话不能消失**：消失的会话等于不存在，它名下的历史也就再没有路径走到。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::NodeError;
use meshline_node::conversation::ConversationRef;
use support::{Pair, eventually, session};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(90);

#[tokio::test]
async fn a_channel_stays_listed_after_a_restart_and_says_its_key_is_gone() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let config_b = pair.workspace.path().join("b/config.toml");
        session(&pair.a, &pair.b).await;

        let channel = pair
            .a
            .create_channel("release notes", Vec::new())
            .await
            .expect("the owner creates the channel");
        pair.b
            .subscribe_channel(pair.a.identity(), channel)
            .await
            .expect("b asks for the key");
        eventually("b to hold the channel key", || async {
            pair.b
                .subscriptions()
                .await
                .contains(&channel)
                .then_some(())
        })
        .await;
        let id = pair
            .a
            .publish(channel, b"v1 ships today")
            .await
            .expect("the owner publishes");
        eventually("b to record the publication", || async {
            let page = pair
                .b
                .history_page(ConversationRef::Channel(channel), None, 10)
                .await
                .ok()?;
            (page.entries.len() == 1).then_some(())
        })
        .await;

        // 同一个数据目录，新的节点对象：订阅、钥匙、历史的内存视图全丢，记录与日志留在盘上。
        pair.b.shutdown().await.expect("b stops");
        let restarted = Node::start(&config_b)
            .await
            .expect("b restarts from the same data directory");
        let listed = restarted
            .conversations()
            .await
            .into_iter()
            .find(|summary| summary.id == ConversationRef::Channel(channel))
            .expect("the channel is still in the list after a restart");
        assert!(
            listed.locked,
            "本端没有它的钥匙：列表里带的是「要重新拿到钥匙」这个状态"
        );
        assert_eq!(listed.owner, Some(pair.a.identity()));
        let page = restarted
            .history_page(ConversationRef::Channel(channel), None, 10)
            .await
            .expect("the channel history reads back");
        assert_eq!(page.entries.len(), 1, "频道的发布还在盘上");
        assert_eq!(page.entries[0].body, b"v1 ships today");
        assert_eq!(page.entries[0].id, id);

        // 订阅者从来不是所有者：发布仍然是「本端没有这个频道」，不是「钥匙不在本端」。
        let refused = restarted
            .publish(channel, b"v2")
            .await
            .expect_err("a subscriber cannot publish");
        assert!(
            matches!(refused, NodeError::UnknownChannel { .. }),
            "expected an unknown-channel refusal, got {refused:?}"
        );

        restarted
            .shutdown()
            .await
            .expect("the restarted node stops");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn an_owner_recreating_the_same_name_recovers_the_channel_and_its_history() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let config_a = pair.workspace.path().join("a/config.toml");
        session(&pair.a, &pair.b).await;
        let channel = pair
            .a
            .create_channel("changelog", vec![pair.b.identity()])
            .await
            .expect("the owner creates the channel with a subscriber");
        assert_eq!(
            pair.a.channel_view(channel).await.expect("the view").epoch,
            0,
            "新建的频道在第 0 代"
        );
        pair.a
            .publish(channel, b"first entry")
            .await
            .expect("the owner publishes");

        pair.a.shutdown().await.expect("a stops");
        let restarted = Node::start(&config_a)
            .await
            .expect("a restarts from the same data directory");
        // 所有者这边：频道在列表里，但钥匙不在本端，发布要说清楚这一点。
        let listed = restarted
            .conversations()
            .await
            .into_iter()
            .find(|summary| summary.id == ConversationRef::Channel(channel))
            .expect("the owner's channel is listed after a restart");
        assert!(listed.locked, "钥匙不落盘：列表带的是「要重新拿到钥匙」");
        let refused = restarted
            .publish(channel, b"between restarts")
            .await
            .expect_err("the key is gone");
        assert!(
            matches!(refused, NodeError::ChannelLocked { .. }),
            "expected a locked-channel error, got {refused:?}"
        );
        // 标识由（所有者公钥，名字）派生：用同一个名字再建一次，还是这一个频道、还是这条历史，
        // 只是钥匙换成了新的。这是所有者侧的恢复路径，不是新建。
        let same = restarted
            .create_channel("changelog", Vec::new())
            .await
            .expect("the owner re-creates the channel");
        assert_eq!(same, channel, "标识是派生的，重建不换频道");
        assert_eq!(
            restarted
                .channel_view(channel)
                .await
                .expect("the view")
                .epoch,
            1,
            "重建抬高纪元：盘上的记录接得上，不回到第 0 代"
        );
        let listed = restarted
            .conversations()
            .await
            .into_iter()
            .find(|summary| summary.id == ConversationRef::Channel(channel))
            .expect("the channel is listed");
        assert!(!listed.locked, "拿到了新钥匙，这个频道又能用了");
        let page = restarted
            .history_page(ConversationRef::Channel(channel), None, 10)
            .await
            .expect("the history reads back");
        assert_eq!(page.entries.len(), 1, "重建之后历史还是同一条");
        // 重建之后钥匙是新的：发布不该再因为「钥匙不在本端」失败。这里没有订阅者，发布本身会被
        // `NoRecipients` 拒掉——那是另一件事。
        //
        // 「订阅者在同纪元新钥匙下还能读」没法在同一个进程里验（重启之后同一个身份有两条 swarm，
        // 拨号会落到旧的那条上），由 `meshline-message` 的 `an_older_channel_key_never_rolls_the_epoch_back`
        // 钉住纪元规则，端到端留给后续的 app 层测试。
        let published = restarted.publish(channel, b"second entry").await;
        assert!(
            !matches!(published, Err(NodeError::ChannelLocked { .. })),
            "钥匙回来了，失败原因不该是「钥匙不在本端」"
        );

        restarted
            .shutdown()
            .await
            .expect("the restarted node stops");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_subscriber_remembers_the_generation_across_a_restart() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let config_b = pair.workspace.path().join("b/config.toml");
        session(&pair.a, &pair.b).await;

        let channel = pair
            .a
            .create_channel("release notes", vec![pair.b.identity()])
            .await
            .expect("the owner creates the channel");
        // 所有者重建一次：订阅者跟到第 1 代。
        pair.a
            .create_channel("release notes", vec![pair.b.identity()])
            .await
            .expect("the owner rebuilds the channel");
        eventually("b to follow the rebuild", || async {
            let view = pair.b.channel_view(channel).await?;
            (view.epoch == 1 && !view.locked).then_some(())
        })
        .await;

        // 重启：钥匙没了（会话与钥匙都不落盘），但「停在第 1 代」这条记忆留在盘上，所以一份迟到的
        // 第 0 代信封不会被当成「第一次收到」再装进来。重新拿到钥匙要靠重订或新的分发，那一步走
        // 网络，与这条测试无关（重启后的投递是已知的端到端限制）。
        pair.b.shutdown().await.expect("b stops");
        let restarted = Node::start(&config_b)
            .await
            .expect("b restarts from the same data directory");
        let listed = restarted
            .channel_view(channel)
            .await
            .expect("the channel is still there");
        assert!(listed.locked, "重启之后钥匙不在本端");
        assert_eq!(listed.epoch, 1, "盘上记住的是最新一代，不是第 0 代");

        restarted
            .shutdown()
            .await
            .expect("the restarted node stops");
    })
    .await
    .expect("bounded");
}
