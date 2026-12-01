//! 会记下每帧字节的通道包装：端到端测试用它断言链路上没有明文。

use std::sync::Mutex;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{
    Capability, Channel, ChannelError, ChannelKind, Inbound, PeerAddr, Receipt,
};

/// 观察到的方向。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    /// 本端发出的字节。
    Sent,
    /// 本端收到的字节。
    Received,
}

/// 一段通道上出现过的字节。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Observation {
    /// 出还是入。
    pub direction: Direction,
    /// 对端。
    pub peer: NodeId,
    /// 原始载荷。
    pub bytes: Vec<u8>,
}

/// 会记下每帧字节的通道包装。
pub struct ObservedChannel<C: Channel> {
    inner: C,
    log: Mutex<Vec<Observation>>,
}

impl<C: Channel> ObservedChannel<C> {
    /// 包住一条真实通道。
    #[must_use]
    pub fn new(inner: C) -> Self {
        Self {
            inner,
            log: Mutex::new(Vec::new()),
        }
    }

    /// 内层通道。
    #[must_use]
    pub const fn inner(&self) -> &C {
        &self.inner
    }

    /// 到目前为止经过这条通道的全部字节。
    #[must_use]
    pub fn observations(&self) -> Vec<Observation> {
        self.log.lock().map(|log| log.clone()).unwrap_or_default()
    }

    fn record(&self, direction: Direction, peer: NodeId, bytes: &[u8]) {
        if let Ok(mut log) = self.log.lock() {
            log.push(Observation {
                direction,
                peer,
                bytes: bytes.to_vec(),
            });
        }
    }
}

#[async_trait]
impl<C: Channel> Channel for ObservedChannel<C> {
    fn kind(&self) -> ChannelKind {
        self.inner.kind()
    }

    fn capability(&self) -> Capability {
        self.inner.capability()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        let receipt = self.inner.send(peer, payload).await?;
        self.record(Direction::Sent, *peer, payload);
        Ok(receipt)
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        let inbound = self.inner.recv().await?;
        self.record(Direction::Received, inbound.from, &inbound.payload);
        Ok(inbound)
    }

    async fn register(&self, addr: &PeerAddr) -> Result<(), ChannelError> {
        self.inner.register(addr).await
    }
}
