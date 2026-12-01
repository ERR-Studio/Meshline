// SPDX-License-Identifier: GPL-3.0-or-later
//! 会记下每帧字节的通道包装：端到端测试用它断言链路上没有明文。

use std::collections::VecDeque;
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

/// 观察记录最多保留多少**字节**。
///
/// 帧数上界不够：传输层的单帧上限是最大的密封桶（4 MiB），256 帧就是约 1 GiB。真实内存上界必须
/// 按字节算，端到端测试要看的帧远小于这个预算。
const OBSERVATION_BYTES: usize = 8 * 1024 * 1024;

/// 观察记录本体：帧与它们当前占用的字节数一起维护，否则每次丢弃都要重算总量。
struct Log {
    items: VecDeque<Observation>,
    bytes: usize,
}

/// 会记下每帧字节的通道包装。
pub struct ObservedChannel<C: Channel> {
    inner: C,
    log: Mutex<Log>,
}

impl<C: Channel> ObservedChannel<C> {
    /// 包住一条真实通道。
    #[must_use]
    pub fn new(inner: C) -> Self {
        Self {
            inner,
            log: Mutex::new(Log {
                items: VecDeque::new(),
                bytes: 0,
            }),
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
        self.log
            .lock()
            .map(|log| log.items.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn record(&self, direction: Direction, peer: NodeId, bytes: &[u8]) {
        if let Ok(mut log) = self.log.lock() {
            log.bytes += bytes.len();
            log.items.push_back(Observation {
                direction,
                peer,
                bytes: bytes.to_vec(),
            });
            while log.items.len() > OBSERVATION_LIMIT
                || (log.bytes > OBSERVATION_BYTES && log.items.len() > 1)
            {
                if let Some(dropped) = log.items.pop_front() {
                    log.bytes -= dropped.bytes.len();
                }
            }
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

    #[tokio::test]
    async fn the_log_is_bounded_in_bytes_not_only_in_frames() {
        let node = NodeId::from_bytes([4; NodeId::LEN]);
        let channel = ObservedChannel::new(Loopback::new(node, ChannelKind::Internet, 4 << 20));
        let frame = vec![7u8; 1 << 20];
        for _ in 0..(OBSERVATION_BYTES / frame.len() + 4) {
            channel.send(&node, &frame).await.expect("loopback");
        }
        let log = channel.observations();
        let retained: usize = log.iter().map(|entry| entry.bytes.len()).sum();
        assert!(
            retained <= OBSERVATION_BYTES,
            "retained {retained} bytes, budget {OBSERVATION_BYTES}"
        );
        assert!(!log.is_empty(), "the newest frames are still there");
    }
}
