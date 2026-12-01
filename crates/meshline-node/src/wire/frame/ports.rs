// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道外衣：节点帧的用途头加在存储服务与消息服务交上来的字节外面。
//!
//! 交付给传输层的仍然只有一个对端标识和一段字节；这两件外衣只负责让收件端知道该把这一段交给谁。
//! 发请求与发回执分开，分片服务池才能只拿回执那一半。

use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{
    Capability, Channel, ChannelError, ChannelKind, Inbound, PeerAddr, Receipt,
};

use super::NodeFrame;

/// 把消息服务的报文装进节点帧的外壳。
///
/// `MessageService::dispatch` 只认 `Channel`，而它交出来的字节是封好的报文本身。节点必须给每
/// 一段加上用途头，收件端才知道该把它交给消息服务——否则一段密封信封的首字节会被当成用途标识。
pub struct MessagePort<'a> {
    inner: &'a dyn Channel,
}

impl<'a> MessagePort<'a> {
    /// 包住一条真实通道。
    #[must_use]
    pub const fn new(inner: &'a dyn Channel) -> Self {
        Self { inner }
    }
}

#[async_trait]
impl Channel for MessagePort<'_> {
    fn kind(&self) -> ChannelKind {
        self.inner.kind()
    }

    fn capability(&self) -> Capability {
        self.inner.capability()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        let framed = NodeFrame::Message(payload.to_vec()).encode();
        self.inner.send(peer, &framed).await
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.inner.recv().await
    }

    async fn register(&self, addr: &PeerAddr) -> Result<(), ChannelError> {
        self.inner.register(addr).await
    }
}

/// 把存储服务的分片帧装进节点帧的外壳。
///
/// 与 [`MessagePort`] 同一个道理：分片帧自己有一个用途字节，而节点帧也有一个，直接放在通道上
/// 收件端分不清谁是谁。远端分片仓库只发不收，入站方向由节点服务循环分拣后交给它。
pub struct ShardPort {
    inner: Arc<dyn Channel>,
}

impl ShardPort {
    /// 包住一条真实通道。
    #[must_use]
    pub fn new(inner: Arc<dyn Channel>) -> Self {
        Self { inner }
    }
}

#[async_trait]
impl Channel for ShardPort {
    fn kind(&self) -> ChannelKind {
        self.inner.kind()
    }

    fn capability(&self) -> meshline_transport::Capability {
        self.inner.capability()
    }

    /// 用途头占掉底层帧预算的一个字节：报给存储层的上限要把这一个字节扣掉，否则一个「刚好装
    /// 得下」的分片会在加上头之后被传输层拒绝。
    fn max_payload(&self) -> usize {
        self.inner.max_payload().saturating_sub(1)
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        let framed = NodeFrame::ShardRequest(payload.to_vec()).encode();
        self.inner.send(peer, &framed).await
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        Err(ChannelError::Unavailable {
            kind: self.inner.kind(),
            pending: "the shard port only sends; the node's serve loop routes inbound replies",
        })
    }

    async fn register(&self, addr: &PeerAddr) -> Result<(), ChannelError> {
        self.inner.register(addr).await
    }
}

/// 把存储服务的分片回执装进节点帧的外壳。
///
/// 与 [`ShardPort`] 对称：它只发回执（`ShardReply`），入站方向由服务循环分拣。分片服务池用它
/// 把结果交回给对端，所以它实现的是 `meshline-storage` 的回执出口。
pub struct ReplyPort {
    inner: Arc<dyn Channel>,
}

impl ReplyPort {
    /// 包住一条真实通道。
    #[must_use]
    pub fn new(inner: Arc<dyn Channel>) -> Arc<Self> {
        Arc::new(Self { inner })
    }
}

#[async_trait]
impl meshline_storage::ReplySink for ReplyPort {
    async fn deliver(&self, to: &NodeId, reply: Vec<u8>) {
        let framed = NodeFrame::ShardReply(reply).encode();
        let _ = self.inner.send(to, &framed).await;
    }
}
