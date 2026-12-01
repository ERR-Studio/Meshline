// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条 `Arc` 共享的互联网通道。
//!
//! 单二进制产品里传输只归节点所有：节点用它收发消息，把同一个 `Arc` 交给发现层，于是发现与消息
//! 层共用一条 swarm、一个身份、一张路由表。`meshline-transport` 没有给 `Arc<C>` 提供 `Channel`
//! 实现，这里用本地 newtype 补上（本地类型，孤儿规则允许它实现外部 trait）。

use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_internet::InternetChannel;
use meshline_transport::{
    Capability, Channel, ChannelError, ChannelKind, Inbound, PeerAddr, Receipt,
};

/// 一条 `Arc` 共享的互联网通道。
///
/// 单二进制产品里传输只归节点所有：节点用它收发消息，把同一个 `Arc` 交给发现层，于是发现与消息
/// 层共用一条 swarm、一个身份、一张路由表。`meshline-transport` 没有给 `Arc<C>` 提供 `Channel`
/// 实现，这里用本地 newtype 补上（本地类型，孤儿规则允许它实现外部 trait）。
pub struct SharedChannel(Arc<InternetChannel>);

impl SharedChannel {
    /// 包住一条已经起好的通道。
    #[must_use]
    pub fn new(swarm: Arc<InternetChannel>) -> Self {
        Self(swarm)
    }

    /// 通道本身，用于监听地址这类直接查询。
    #[must_use]
    pub fn channel_ref(&self) -> &InternetChannel {
        self.0.as_ref()
    }

    /// 共享句柄本身；发现层要的就是它。
    #[must_use]
    pub fn swarm(&self) -> Arc<InternetChannel> {
        Arc::clone(&self.0)
    }
}

#[async_trait]
impl Channel for SharedChannel {
    fn kind(&self) -> ChannelKind {
        self.0.kind()
    }

    fn capability(&self) -> Capability {
        self.0.capability()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        self.0.send(peer, payload).await
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.0.recv().await
    }

    async fn register(&self, addr: &PeerAddr) -> Result<(), ChannelError> {
        self.0.register(addr).await
    }
}
