//! 私聊端到端：交换联系人 → 建会话 → 发消息 → 收到「已投递」。
//!
//! 这一条同时是隐私证据：两个节点的通道观察记录与账本接缝记录里，只能找到密文。

mod support;

use std::time::Duration;

use meshline_message::MessageState;
use support::{Pair, any_contains, contains, eventually, exchange, session};

const SECRET: &[u8] = b"the eagle lands at midnight";

#[tokio::test]
async fn a_private_message_reaches_delivered_and_only_ciphertext_crosses_the_ports() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;

        let id = pair
            .a
            .send_direct(pair.b.identity(), SECRET, None)
            .await
            .expect("send");
        eventually("the receiver's acknowledgement", || async {
            match pair.a.message_state(&id).await {
                Ok(MessageState::Delivered) => Some(()),
                _ => None,
            }
        })
        .await;
        let received = eventually("b to hold the message", || async {
            pair.b.received_message(&id).await
        })
        .await;
        assert_eq!(received.body(), SECRET);
        assert_eq!(received.sender(), pair.a.identity());

        // 传输端口看到了什么：只有封好的字节。
        let observations = pair.a.observations();
        let peer_observations = pair.b.observations();
        assert!(!observations.is_empty(), "the channel carried frames");
        assert!(!peer_observations.is_empty(), "b's channel carried frames");
        for observation in observations.iter().chain(peer_observations.iter()) {
            assert!(
                !contains(&observation.bytes, SECRET),
                "plaintext reached the transport port"
            );
        }

        // 账本端口看到了什么：同样是密文。
        let ledger = pair.a.ledger_observations();
        assert!(
            !ledger.is_empty(),
            "the message was committed to the ledger seam"
        );
        assert!(
            !any_contains(&ledger, SECRET),
            "plaintext reached the ledger port"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_same_pair_can_send_both_ways_after_one_handshake() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;

        let from_a = pair
            .a
            .send_direct(pair.b.identity(), b"first", None)
            .await
            .expect("a sends");
        eventually("a to see it delivered", || async {
            match pair.a.message_state(&from_a).await {
                Ok(MessageState::Delivered) => Some(()),
                _ => None,
            }
        })
        .await;

        // B 手里有 A 的预共享包，因此它也能主动建立反方向的会话。
        exchange(&pair.b, &pair.a).await;
        session(&pair.b, &pair.a).await;
        let from_b = pair
            .b
            .send_direct(pair.a.identity(), b"second", None)
            .await
            .expect("b sends");
        let received = eventually("a to hold b's message", || async {
            pair.a.received_message(&from_b).await
        })
        .await;
        assert_eq!(received.body(), b"second");
    })
    .await
    .expect("bounded");
}
