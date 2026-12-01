// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条只接受投递、不承担发送的本地队列。
//!
//! 服务循环把消息帧放进来，`MessageService::receive` 从这里取下一条——它只认 `Channel` 接缝，
//! 而队列自己不发任何东西，确认报文由服务循环交给真实通道。

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{
    Availability, Capability, Channel, ChannelError, ChannelKind, CostClass, Inbound, Receipt,
    Reliability,
};
use tokio::sync::{Mutex, mpsc};

/// 排队好的入站帧。
pub struct InboxQueue {
    sender: mpsc::UnboundedSender<Inbound>,
    receiver: Mutex<mpsc::UnboundedReceiver<Inbound>>,
    kind: ChannelKind,
}

impl InboxQueue {
    /// 建一条队列。
    #[must_use]
    pub fn new(kind: ChannelKind) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        Self {
            sender,
            receiver: Mutex::new(receiver),
            kind,
        }
    }

    /// 放入一条已经由服务循环分拣过的报文。
    ///
    /// # Errors
    ///
    /// 队列已经关闭时返回错误。
    pub fn push(&self, inbound: Inbound) -> Result<(), ChannelError> {
        self.sender
            .send(inbound)
            .map_err(|_| ChannelError::Closed { kind: self.kind })
    }
}

#[async_trait]
impl Channel for InboxQueue {
    fn kind(&self) -> ChannelKind {
        self.kind
    }

    fn capability(&self) -> Capability {
        Capability {
            kind: self.kind,
            mtu: usize::MAX,
            reliability: Reliability::Reliable,
            cost: CostClass::Free,
            availability: Availability::Continuous,
            bandwidth_bps: 0,
            rtt_millis: 0,
        }
    }

    async fn send(&self, _peer: &NodeId, _payload: &[u8]) -> Result<Receipt, ChannelError> {
        Err(ChannelError::Unavailable {
            kind: self.kind,
            pending: "the inbox queue only delivers inbound frames; the node sends through the \
                      real channel",
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        let mut receiver = self.receiver.lock().await;
        receiver
            .recv()
            .await
            .ok_or(ChannelError::Closed { kind: self.kind })
    }
}
