//! Channel 端到端：A 建频道、分发密钥给 B、发布一条消息；B 只能收。
//!
//! 「B 没有发送路径」在类型层面由 `meshline-message` 保证（订阅句柄不实现 `Outbound`）；在这里
//! 再证明一次：节点的发布入口只认本端持有的频道对象，B 手里没有。

mod support;

use std::time::Duration;

use meshline_message::ConversationKind;
use meshline_node::NodeError;
use support::{Pair, eventually, session};

#[tokio::test]
async fn a_published_channel_message_reaches_the_subscriber_and_the_subscriber_cannot_publish() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;

        let channel = pair
            .a
            .create_channel("release notes", vec![pair.b.identity()])
            .await
            .expect("channel created");
        eventually("b to receive the channel key", || async {
            pair.b
                .subscriptions()
                .await
                .contains(&channel)
                .then_some(())
        })
        .await;

        let id = pair
            .a
            .publish(channel, b"release notes: v1 ships today")
            .await
            .expect("publish");
        let received = eventually("b to hold the publication", || async {
            pair.b.received_message(&id).await
        })
        .await;
        assert_eq!(received.body(), b"release notes: v1 ships today");
        assert_eq!(received.kind(), ConversationKind::Channel);
        assert_eq!(received.sender(), pair.a.identity());

        // 订阅者没有发布路径：它手里没有这个频道的所有者句柄，消息服务也不会为它签发发布凭证。
        let refused = pair
            .b
            .publish(channel, b"reply")
            .await
            .expect_err("b cannot publish");
        assert!(
            matches!(refused, NodeError::UnknownChannel { .. }),
            "expected a refusal, got {refused:?}"
        );
        // 一次被拒绝的发布不能让频道从所有者手里消失：A 立刻还能在同一频道上再发一条，
        // 说明发布只借用频道对象，一张发布凭证对应一条消息。
        let second = pair
            .a
            .publish(channel, b"release notes: v1.1 fixes the installer")
            .await
            .expect("publish again");
        let received = eventually("b to hold the second publication", || async {
            pair.b.received_message(&second).await
        })
        .await;
        assert_eq!(received.body(), b"release notes: v1.1 fixes the installer");
        assert_eq!(pair.b.subscriptions().await, vec![channel]);
    })
    .await
    .expect("bounded");
}
