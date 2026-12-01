//! 节点之间的一帧，以及把消息服务的报文装进这一层外壳的通道包装。

use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{
    Capability, Channel, ChannelError, ChannelKind, Inbound, PeerAddr, Receipt,
};

/// 一帧的用途标识。它在链路上是明文，所以只表达路由用途，不表达任何身份或时间信息。
const KIND_PREKEY_REQUEST: u8 = 0;
const KIND_PREKEY: u8 = 1;
const KIND_HELLO: u8 = 2;
const KIND_GRANT: u8 = 3;
const KIND_MESSAGE: u8 = 4;
const KIND_SESSION_READY: u8 = 5;
const KIND_SHARD_REQUEST: u8 = 6;
const KIND_SHARD_REPLY: u8 = 7;

/// 节点之间的一帧。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NodeFrame {
    /// 「请把你的预共享包发给我」。
    PrekeyRequest,
    /// 我的预共享包（`PrekeyBundle` 的线格式）。
    Prekey(Vec<u8>),
    /// 我要发起一条会话（`SessionHello` 的线格式）。
    Hello(Vec<u8>),
    /// 频道分发信封（`ChannelGrant` 的线格式，本身已经是封好的）。
    Grant(Vec<u8>),
    /// 一段由消息服务封好的报文，原样交给它。
    Message(Vec<u8>),
    /// 「本端已经接受你的会话」。没有载荷，只用来让发起方不必猜时机。
    SessionReady,
    /// 一条分片请求（`meshline-storage` 的帧字节）。
    ShardRequest(Vec<u8>),
    /// 一条分片回执。只交给在等它的那次请求，不触发任何应答。
    ShardReply(Vec<u8>),
}

impl NodeFrame {
    /// 载荷长度（不含用途头），供属性测试核对编码长度。
    #[cfg(test)]
    fn body_len(&self) -> usize {
        match self {
            Self::PrekeyRequest | Self::SessionReady => 0,
            Self::Prekey(bytes)
            | Self::Hello(bytes)
            | Self::Grant(bytes)
            | Self::Message(bytes)
            | Self::ShardRequest(bytes)
            | Self::ShardReply(bytes) => bytes.len(),
        }
    }

    /// 编成字节。
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let (kind, body): (u8, &[u8]) = match self {
            Self::PrekeyRequest => (KIND_PREKEY_REQUEST, &[]),
            Self::Prekey(bytes) => (KIND_PREKEY, bytes),
            Self::Hello(bytes) => (KIND_HELLO, bytes),
            Self::Grant(bytes) => (KIND_GRANT, bytes),
            Self::Message(bytes) => (KIND_MESSAGE, bytes),
            Self::SessionReady => (KIND_SESSION_READY, &[]),
            Self::ShardRequest(bytes) => (KIND_SHARD_REQUEST, bytes),
            Self::ShardReply(bytes) => (KIND_SHARD_REPLY, bytes),
        };
        let mut out = Vec::with_capacity(1 + body.len());
        out.push(kind);
        out.extend_from_slice(body);
        out
    }

    /// 解回一帧。
    ///
    /// # Errors
    ///
    /// 空载荷或未知用途标识时返回错误；节点不会猜一个用途去处理不可信的字节。
    pub fn decode(bytes: &[u8]) -> Result<Self, ChannelError> {
        let (kind, body) = bytes.split_first().ok_or(ChannelError::Malformed {
            kind: ChannelKind::Internet,
            reason: "an empty payload carries no node frame",
        })?;
        let body = body.to_vec();
        match *kind {
            KIND_PREKEY_REQUEST => Ok(Self::PrekeyRequest),
            KIND_PREKEY => Ok(Self::Prekey(body)),
            KIND_HELLO => Ok(Self::Hello(body)),
            KIND_GRANT => Ok(Self::Grant(body)),
            KIND_MESSAGE => Ok(Self::Message(body)),
            KIND_SESSION_READY => Ok(Self::SessionReady),
            KIND_SHARD_REQUEST => Ok(Self::ShardRequest(body)),
            KIND_SHARD_REPLY => Ok(Self::ShardReply(body)),
            _ => Err(ChannelError::Malformed {
                kind: ChannelKind::Internet,
                reason: "unknown node frame kind",
            }),
        }
    }
}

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

#[cfg(test)]
mod tests;
