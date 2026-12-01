// SPDX-License-Identifier: GPL-3.0-or-later
//! 事件流：订阅者看得到收到的消息与状态推进，没有订阅者时消息流程一模一样。
//!
//! 两条断言是在一起说明「这是一条可选的接缝」的：可选的另一半不是「订阅了就断」，而是
//! 「不订阅时行为不变」。

mod support;

use std::time::Duration;

use meshline_message::MessageState;
use meshline_node::NodeEvent;
use support::{BUDGET, Pair, eventually, session};
use tokio::sync::broadcast;

const SECRET: &[u8] = b"the tide turns at six";

/// 取下一条事件。超时与通道关闭都是失败，不当作「没有事件」。
async fn next_event(receiver: &mut broadcast::Receiver<NodeEvent>, what: &str) -> NodeEvent {
    let deadline = tokio::time::Instant::now() + BUDGET;
    loop {
        match tokio::time::timeout_at(deadline, receiver.recv()).await {
            Ok(Ok(event)) => return event,
            // 订阅者慢了，最早的几条被丢掉：接着等下一条。
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(error)) => panic!("the event channel closed while waiting for {what}: {error}"),
            Err(_) => panic!("timed out waiting for {what}"),
        }
    }
}

#[tokio::test]
async fn a_subscriber_sees_the_received_message_and_the_delivery_advance() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        let mut b_events = pair.b.subscribe();
        let mut a_events = pair.a.subscribe();
        session(&pair.a, &pair.b).await;

        let id = pair
            .a
            .send_direct(pair.b.identity(), SECRET, None)
            .await
            .expect("send");

        // 收件端：一条解开的入站消息，正文与发送方都对得上。
        let event = next_event(&mut b_events, "b to publish the received message").await;
        match event {
            NodeEvent::Received(message) => {
                assert_eq!(message.id(), id);
                assert_eq!(message.body(), SECRET);
                assert_eq!(message.sender(), pair.a.identity());
            }
            other => panic!("expected a received message, got {other:?}"),
        }

        // 发送端：接收方的确认把状态推到了终点。
        let event = next_event(&mut a_events, "a to publish the delivery advance").await;
        match event {
            NodeEvent::Advanced {
                id: advanced,
                state,
            } => {
                assert_eq!(advanced, id);
                assert_eq!(state, MessageState::Delivered);
            }
            other => panic!("expected a state advance, got {other:?}"),
        }
        assert_eq!(
            pair.a.message_state(&id).await.expect("state"),
            MessageState::Delivered
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn without_a_subscriber_the_message_flow_is_unchanged() {
    tokio::time::timeout(Duration::from_secs(90), async {
        let pair = Pair::start().await;
        // 刻意不订阅：节点不该因此少做任何一步。
        session(&pair.a, &pair.b).await;
        let id = pair
            .a
            .send_direct(pair.b.identity(), SECRET, None)
            .await
            .expect("send");

        eventually("a to see it delivered", || async {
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
    })
    .await
    .expect("bounded");
}
