// SPDX-License-Identifier: GPL-3.0-or-later
//! 频道纪元活过重启：订阅者记得自己停在第几代，即使钥匙不落盘。

mod support;

use meshline_node::Node;
use support::{Pair, eventually, session};

/// 每条测试的硬预算。
const BUDGET: std::time::Duration = std::time::Duration::from_secs(90);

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
        let restarted = Node::start_with_vault(&config_b, pair.workspace.vault("b"), None)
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
