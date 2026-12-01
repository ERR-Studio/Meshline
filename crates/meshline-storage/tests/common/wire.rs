// SPDX-License-Identifier: GPL-3.0-or-later
//! 两条真实端点的进程内链路：把 `Channel` 与节点的服务循环按真样接起来。
//!
//! 这里唯一的替身是**密码学**：`Auth` 用逐字节混合代替 Ed25519 签名（本 crate 不做密码学，
//! 真签名在 `meshline-node` 的端到端测试里跑真钥匙）。链路、帧、请求表、超时、配额、收件端
//! 全是被测代码。

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{Capability, Channel, ChannelError, ChannelKind, Inbound, Receipt};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

/// 一个进程内的交换机：谁在线、谁断线、单帧上限多大。
pub struct Wire {
    inboxes: Mutex<BTreeMap<NodeId, mpsc::UnboundedSender<Inbound>>>,
    down: Mutex<BTreeSet<NodeId>>,
    mtu: usize,
}

impl Wire {
    /// 建一张交换机，单帧上限按给定字节数。
    #[must_use]
    pub fn new(mtu: usize) -> Arc<Self> {
        Arc::new(Self {
            inboxes: Mutex::new(BTreeMap::new()),
            down: Mutex::new(BTreeSet::new()),
            mtu,
        })
    }

    /// 让某个端点从此刻起不可达。
    pub fn take_down(&self, node: &NodeId) {
        if let Ok(mut down) = self.down.lock() {
            down.insert(*node);
        }
    }

    /// 把某个端点接回来。
    pub fn bring_up(&self, node: &NodeId) {
        if let Ok(mut down) = self.down.lock() {
            down.remove(node);
        }
    }

    /// 接上一个端点。
    pub fn attach(self: &Arc<Self>, node: NodeId) -> Arc<Endpoint> {
        let (sender, receiver) = mpsc::unbounded_channel();
        if let Ok(mut inboxes) = self.inboxes.lock() {
            inboxes.insert(node, sender);
        }
        Arc::new(Endpoint {
            local: node,
            wire: Arc::clone(self),
            inbox: AsyncMutex::new(receiver),
        })
    }
}

/// 一条慢链路：发送耗时与载荷成正比，用来验证超时预算跟着分片大小走。
pub struct Slow {
    inner: Arc<Endpoint>,
    per_byte: std::time::Duration,
}

impl Slow {
    /// 包住一个端点，每字节加上给定延迟。
    #[must_use]
    pub fn new(inner: Arc<Endpoint>, per_byte: std::time::Duration) -> Arc<Self> {
        Arc::new(Self { inner, per_byte })
    }
}

#[async_trait]
impl Channel for Slow {
    fn kind(&self) -> ChannelKind {
        self.inner.kind()
    }

    fn capability(&self) -> Capability {
        self.inner.capability()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        let delay = self.per_byte.saturating_mul(payload.len() as u32);
        tokio::time::sleep(delay).await;
        self.inner.send(peer, payload).await
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.inner.recv().await
    }
}

/// 一个端点。
pub struct Endpoint {
    local: NodeId,
    wire: Arc<Wire>,
    inbox: AsyncMutex<mpsc::UnboundedReceiver<Inbound>>,
}

#[async_trait]
impl Channel for Endpoint {
    fn kind(&self) -> ChannelKind {
        ChannelKind::Internet
    }

    fn capability(&self) -> Capability {
        Capability {
            kind: ChannelKind::Internet,
            mtu: self.wire.mtu,
            reliability: meshline_transport::Reliability::Reliable,
            cost: meshline_transport::CostClass::Free,
            availability: meshline_transport::Availability::Continuous,
            bandwidth_bps: u64::MAX,
            rtt_millis: 0,
        }
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        if payload.len() > self.wire.mtu {
            return Err(ChannelError::TooLarge {
                limit: self.wire.mtu,
                size: payload.len(),
                kind: ChannelKind::Internet,
            });
        }
        let down = self
            .wire
            .down
            .lock()
            .map(|down| down.contains(peer))
            .unwrap_or(true);
        if down {
            return Err(ChannelError::PeerUnreachable { peer: *peer });
        }
        let inbox = self
            .wire
            .inboxes
            .lock()
            .ok()
            .and_then(|inboxes| inboxes.get(peer).cloned())
            .ok_or(ChannelError::PeerUnreachable { peer: *peer })?;
        inbox
            .send(Inbound {
                from: self.local,
                payload: payload.to_vec(),
            })
            .map_err(|_| ChannelError::PeerUnreachable { peer: *peer })?;
        Ok(Receipt {
            bytes: payload.len(),
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.inbox
            .lock()
            .await
            .recv()
            .await
            .ok_or(ChannelError::Closed {
                kind: ChannelKind::Internet,
            })
    }
}
