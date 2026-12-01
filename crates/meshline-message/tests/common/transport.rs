// SPDX-License-Identifier: GPL-3.0-or-later
//! 内存传输：按端点排队，可以丢包、重复与乱序。它不是网络实现。

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_transport::{
    Availability, Capability, Channel, ChannelError, ChannelKind, CostClass, Inbound, Receipt,
    Reliability,
};

use super::policy::Policy;

/// 内存传输的中枢：按端点排队，按策略丢包、重复、乱序。
pub struct Hub {
    policy: Policy,
    queues: Mutex<BTreeMap<NodeId, VecDeque<Inbound>>>,
    counter: Mutex<u64>,
}

impl Hub {
    /// 建立中枢。
    #[must_use]
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            queues: Mutex::new(BTreeMap::new()),
            counter: Mutex::new(0),
        }
    }

    /// 给某个端点一条通道。
    #[must_use]
    pub fn peer(self: &Arc<Self>, node: NodeId) -> Peer {
        Peer {
            node,
            hub: Arc::clone(self),
        }
    }

    /// 某个端点队列里还有几条报文。
    #[must_use]
    pub fn pending(&self, node: &NodeId) -> usize {
        self.queues
            .lock()
            .expect("hub queues")
            .get(node)
            .map_or(0, VecDeque::len)
    }

    fn deliver(&self, to: NodeId, inbound: Inbound) {
        let mut counter = self.counter.lock().expect("hub counter");
        *counter += 1;
        let index = *counter;
        drop(counter);

        if self.policy.drop_every != 0 && index % self.policy.drop_every as u64 == 0 {
            return;
        }
        let copies = if self.policy.duplicate_every != 0
            && index % self.policy.duplicate_every as u64 == 0
        {
            2
        } else {
            1
        };
        let mut queues = self.queues.lock().expect("hub queues");
        let queue = queues.entry(to).or_default();
        for _ in 0..copies {
            if self.policy.reorder && !queue.is_empty() {
                let slot = (index as usize * 7 + copies) % (queue.len() + 1);
                queue.insert(slot, inbound.clone());
            } else {
                queue.push_back(inbound.clone());
            }
        }
    }

    /// 取出某个端点队列里的全部报文（用于检查「路上跑的是什么」）。
    #[must_use]
    pub fn drain(&self, node: &NodeId) -> Vec<Inbound> {
        self.queues
            .lock()
            .expect("hub queues")
            .get_mut(node)
            .map(|queue| queue.drain(..).collect())
            .unwrap_or_default()
    }

    /// 丢掉某个端点队列里的前 `count` 条报文（模拟丢包）。
    pub fn discard(&self, node: &NodeId, count: usize) {
        let mut queues = self.queues.lock().expect("hub queues");
        if let Some(queue) = queues.get_mut(node) {
            for _ in 0..count {
                queue.pop_front();
            }
        }
    }

    /// 交换某个端点队列里两条报文的位置（模拟乱序）。
    pub fn swap(&self, node: &NodeId, first: usize, second: usize) {
        let mut queues = self.queues.lock().expect("hub queues");
        if let Some(queue) = queues.get_mut(node) {
            queue.swap(first, second);
        }
    }

    fn take(&self, node: &NodeId) -> Option<Inbound> {
        self.queues
            .lock()
            .expect("hub queues")
            .get_mut(node)
            .and_then(VecDeque::pop_front)
    }
}

/// 挂在某个端点上的一条内存通道。
pub struct Peer {
    node: NodeId,
    hub: Arc<Hub>,
}

impl Peer {
    /// 本端端点。
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }
}

#[async_trait]
impl Channel for Peer {
    fn kind(&self) -> ChannelKind {
        ChannelKind::Lora
    }

    fn capability(&self) -> Capability {
        Capability {
            kind: ChannelKind::Lora,
            mtu: 4 * 1024 * 1024,
            reliability: Reliability::BestEffort { loss_permille: 50 },
            cost: CostClass::Free,
            availability: Availability::DutyCycled,
            bandwidth_bps: 1_000,
            rtt_millis: 200,
        }
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        self.hub.deliver(
            *peer,
            Inbound {
                from: self.node,
                payload: payload.to_vec(),
            },
        );
        Ok(Receipt {
            bytes: payload.len(),
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.hub
            .take(&self.node)
            .ok_or(ChannelError::PeerUnreachable { peer: self.node })
    }
}
