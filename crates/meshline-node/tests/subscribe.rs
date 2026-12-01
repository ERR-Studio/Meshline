// SPDX-License-Identifier: GPL-3.0-or-later
//! 订阅：订阅者向所有者要一份分发信封，拿到之后能收到所有者的发布；不是联系人就没有这条路。
//!
//! 建频道时先不写死订阅者，频道建好之后由订阅者请求——这条路径对应规格「订阅者如何加入」
//! （§9#10）在本期的最小实现。

mod support;

use std::time::Duration;

use meshline_message::ConversationKind;
use meshline_node::NodeError;
use meshline_node::config::RoleName;
use support::{Pair, eventually, session, start_one};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(90);

#[tokio::test]
async fn a_subscriber_asks_for_the_key_and_then_receives_the_owners_publish() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;

        // 所有者建的频道一开始没有订阅者：名单由订阅请求长出来。
        let channel = pair
            .a
            .create_channel("release notes", Vec::new())
            .await
            .expect("channel created");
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

        let owned = pair.a.channel_view(channel).await.expect("a holds it");
        assert_eq!(owned.name.as_deref(), Some("release notes"));
        assert_eq!(owned.subscribers, Some(vec![pair.b.identity()]));
        let subscribed = pair.b.channel_view(channel).await.expect("b subscribes");
        assert_eq!(subscribed.owner, pair.a.identity());
        assert!(
            subscribed.name.is_none(),
            "分发信封不带频道名：订阅者不知道名字，界面显示标识前缀而不是编一个"
        );

        let id = pair
            .a
            .publish(channel, b"v1 ships today")
            .await
            .expect("publish");
        let received = eventually("b to hold the publication", || async {
            pair.b.received_message(&id).await
        })
        .await;
        assert_eq!(received.body(), b"v1 ships today");
        assert_eq!(received.kind(), ConversationKind::Channel);
        assert_eq!(received.sender(), pair.a.identity());

        // 订阅者仍然没有发布路径：它手里没有这个频道的所有者句柄。
        let refused = pair.b.publish(channel, b"reply").await;
        assert!(
            matches!(refused, Err(NodeError::UnknownChannel { .. })),
            "a subscriber cannot publish, got {refused:?}"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_node_that_is_not_a_contact_has_no_subscription_path() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let stranger = start_one(&pair.workspace, "d", &[RoleName::Client], false, false).await;
        let channel = pair
            .a
            .create_channel("private notes", Vec::new())
            .await
            .expect("channel created");
        // 陌生节点不是联系人：连请求都发不出去，更没有「服务器替它订阅」这条路。
        let refused = stranger.subscribe_channel(pair.a.identity(), channel).await;
        assert!(
            matches!(refused, Err(NodeError::UnknownContact { .. })),
            "a stranger cannot subscribe, got {refused:?}"
        );
        assert!(stranger.subscriptions().await.is_empty());
    })
    .await
    .expect("bounded");
}
