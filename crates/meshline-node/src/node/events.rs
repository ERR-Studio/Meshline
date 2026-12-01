// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点推给驱动它的客户端的事件流（桌面外壳靠它把收到的消息显示出来，而不是轮询）。
//!
//! 事件只带客户端显示需要的那点东西：一条已经在本端解开的入站消息，和一条本端消息的状态推进。
//! 它不暴露封套内部，也不暴露节点的任何内部表——外壳拿不到比自己该知道的更多的信息。
//!
//! **订阅是可选的。** 没有订阅者时 [`tokio::sync::broadcast::Sender::send`] 只是返回错误，这里
//! 把它丢掉，消息流程与没有这条接缝时逐字节相同。

use meshline_core::MessageId;
use meshline_message::{MessageState, ReceivedMessage};
use tokio::sync::broadcast;

use crate::node::Node;

/// 节点在运行中推出去的事件。
#[derive(Clone, Debug)]
pub enum NodeEvent {
    /// 收到一条新消息。正文已在本端解开，节点此前只见过它的密文。
    Received(ReceivedMessage),
    /// 一条本端发出的消息状态推进了（账本提交或接收方确认）。
    Advanced {
        /// 消息编号。
        id: MessageId,
        /// 推进后的状态。
        state: MessageState,
    },
}

/// 事件队列的深度。订阅者慢了就丢最早的几条：节点自己不受订阅者快慢的影响。
const BACKLOG: usize = 256;

impl Node {
    /// 订阅事件流。每个订阅者拿到一份自己的队列。
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<NodeEvent> {
        self.events.subscribe()
    }

    /// 推一条事件。没有订阅者时这条 send 失败并被丢掉，不改变任何既有行为。
    pub(crate) fn announce(&self, event: NodeEvent) {
        let _ = self.events.send(event);
    }

    /// 建一条空的广播通道，装配时用一次。
    pub(crate) fn event_channel() -> broadcast::Sender<NodeEvent> {
        broadcast::channel(BACKLOG).0
    }
}
