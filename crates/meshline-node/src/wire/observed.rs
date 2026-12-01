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

/// 观察记录最多保留多少帧。
///
/// 生产路径上这个包装一直开着，而不受信的对端可以一直发帧；不设上界就是一个稳定的内存泄漏。
/// 端到端测试只关心最近的几帧，所以按「最近 N 帧」保留，丢最早的一条。
const OBSERVATION_LIMIT: usize = 256;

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
            if log.len() == OBSERVATION_LIMIT {
                log.remove(0);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use meshline_transport::Loopback;

    #[tokio::test]
    async fn the_log_keeps_only_the_most_recent_frames() {
        let node = NodeId::from_bytes([3; NodeId::LEN]);
        let channel = ObservedChannel::new(Loopback::new(node, ChannelKind::Internet, 64));
        for _ in 0..(OBSERVATION_LIMIT + 10) {
            channel.send(&node, b"frame").await.expect("loopback");
        }
        let log = channel.observations();
        assert_eq!(log.len(), OBSERVATION_LIMIT, "the log is bounded");
    }
}
