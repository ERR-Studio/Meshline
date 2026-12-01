// SPDX-License-Identifier: GPL-3.0-or-later
//! 路由表的维护策略：本端记住哪些对端，以及在失去 bootstrap 之后靠谁继续入网。
//!
//! XOR 距离、桶分裂、k=20 与刷新节奏由 libp2p 的 Kademlia 实现负责（`meshline-internet` 负责把它
//! 接进同一条 swarm）。本模块管那部分 Kademlia 不负责的事：**本地记住的对端**。
//!
//! ADR-0012 第 3 节把入网条件写成「本地缓存 + 已认识的对端 + 本地链路邻居，三者中任一可用即可」。
//! [`SeedRoster`] 就是其中「已认识的对端」：bootstrap 列表整个不可达时，靠它继续入网（`C-DISC-3`），
//! 而路由表里已有的对端让本端继续为别人服务（`C-DISC-4`：发现服务不带来额外地位，也不带来特权）。

use std::collections::VecDeque;

use meshline_core::NodeId;

/// 本地最多记住多少个种子对端。超出时淘汰最久没见过的那个。
pub const SEED_CAPACITY: usize = 64;

/// 一个记住的对端。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Seed {
    /// 对端标识。
    pub node: NodeId,
    /// 它的多地址串，按最近一次观察。
    pub addresses: Vec<String>,
    /// 最后一次见到它的 Unix 秒。
    pub seen_at: u64,
}

/// 本地记住的对端集合，按最近使用排序。
#[derive(Clone, Default, Debug)]
pub struct SeedRoster {
    seeds: VecDeque<Seed>,
}

impl SeedRoster {
    /// 空名册。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记住（或刷新）一个对端。没有地址的对端不会被记住：记住了也没法拨。
    pub fn remember(&mut self, node: NodeId, addresses: Vec<String>, now: u64) {
        if addresses.is_empty() {
            return;
        }
        self.seeds.retain(|seed| seed.node != node);
        self.seeds.push_front(Seed {
            node,
            addresses,
            seen_at: now,
        });
        while self.seeds.len() > SEED_CAPACITY {
            self.seeds.pop_back();
        }
    }

    /// 名册里所有对端的地址，最近见过的排在最前面。
    #[must_use]
    pub fn addresses(&self) -> Vec<String> {
        let mut all = Vec::new();
        for seed in &self.seeds {
            all.extend(seed.addresses.iter().cloned());
        }
        all
    }

    /// 名册里的对端，最近见过的排在最前面。
    #[must_use]
    pub fn nodes(&self) -> Vec<NodeId> {
        self.seeds.iter().map(|seed| seed.node).collect()
    }

    /// 名册大小。
    #[must_use]
    pub fn len(&self) -> usize {
        self.seeds.len()
    }

    /// 名册是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seeds.is_empty()
    }

    /// 是否记得某个对端。
    #[must_use]
    pub fn knows(&self, node: &NodeId) -> bool {
        self.seeds.iter().any(|seed| &seed.node == node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(byte: u8) -> NodeId {
        NodeId::from_bytes([byte; 32])
    }

    #[test]
    fn remembering_the_same_peer_twice_keeps_one_entry_with_the_new_addresses() {
        let mut roster = SeedRoster::new();
        roster.remember(node(1), vec!["/ip4/198.51.100.1/tcp/1".to_owned()], 10);
        roster.remember(node(1), vec!["/ip4/198.51.100.2/tcp/2".to_owned()], 20);
        assert_eq!(roster.len(), 1);
        assert_eq!(
            roster.addresses(),
            vec!["/ip4/198.51.100.2/tcp/2".to_owned()]
        );
    }

    #[test]
    fn an_addressless_peer_is_not_kept_because_it_cannot_be_dialled() {
        let mut roster = SeedRoster::new();
        roster.remember(node(1), Vec::new(), 10);
        assert!(roster.is_empty());
        assert!(!roster.knows(&node(1)));
    }

    #[test]
    fn the_roster_is_bounded_and_drops_the_least_recent_peer() {
        let mut roster = SeedRoster::new();
        for index in 0..(SEED_CAPACITY + 5) {
            let node = NodeId::from_bytes([(index % 250) as u8; 32]);
            roster.remember(
                node,
                vec![format!("/ip4/198.51.100.1/tcp/{index}")],
                index as u64,
            );
        }
        assert_eq!(roster.len(), SEED_CAPACITY);
        assert!(
            !roster.knows(&NodeId::from_bytes([0; 32])),
            "the oldest seed was dropped"
        );
    }
}
