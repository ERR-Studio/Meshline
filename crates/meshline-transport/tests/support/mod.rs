// SPDX-License-Identifier: GPL-3.0-or-later
//! 路由测试用的内存点对点链路。
//!
//! 只存在于测试里：它把帧记进共享日志，可以在发送 N 帧之后按需故障，用来观察路由如何在链路
//! 死亡时迁移在途帧。它不是产品代码，也不模拟任何真实链路的时序。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{
    Availability, Capability, Channel, ChannelError, ChannelKind, CostClass, Inbound, Receipt,
    Reliability,
};
use tokio::sync::Mutex;

/// 一个方向上的内存链路：发出即记账，`fail_after` 帧之后开始报不可达。
#[derive(Debug)]
pub struct TestLink {
    kind: ChannelKind,
    mtu: usize,
    fail_after: usize,
    sent: AtomicUsize,
    log: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl TestLink {
    /// 建立一条测试链路；`fail_after` 为 `usize::MAX` 表示永不故障。
    #[must_use]
    pub fn new(
        kind: ChannelKind,
        mtu: usize,
        fail_after: usize,
    ) -> (Self, Arc<Mutex<Vec<Vec<u8>>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let link = Self {
            kind,
            mtu,
            fail_after,
            sent: AtomicUsize::new(0),
            log: Arc::clone(&log),
        };
        (link, log)
    }
}

#[async_trait]
impl Channel for TestLink {
    fn kind(&self) -> ChannelKind {
        self.kind
    }

    fn capability(&self) -> Capability {
        Capability {
            kind: self.kind,
            mtu: self.mtu,
            reliability: Reliability::Reliable,
            cost: CostClass::Free,
            availability: Availability::InRange,
            bandwidth_bps: 1_000_000,
            rtt_millis: 10,
        }
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        if payload.len() > self.mtu {
            return Err(ChannelError::TooLarge {
                limit: self.mtu,
                size: payload.len(),
                kind: self.kind,
            });
        }
        let index = self.sent.fetch_add(1, Ordering::SeqCst);
        if index >= self.fail_after {
            return Err(ChannelError::PeerUnreachable { peer: *peer });
        }
        self.log.lock().await.push(payload.to_vec());
        Ok(Receipt {
            bytes: payload.len(),
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        Err(ChannelError::Closed { kind: self.kind })
    }
}
