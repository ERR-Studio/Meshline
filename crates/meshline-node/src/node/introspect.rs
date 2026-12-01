// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点对外的读数：存储面、观测记录、发现层与这一次的入网结果。
//!
//! 这些方法只读，不改变节点状态；把它们和装配、生命周期分开，`mod.rs` 才剩下「这个节点是什么」。

use std::sync::Arc;

use meshline_discovery::{Discovery, DiscoveryPlan};

use crate::node::Node;
use crate::storage::StoragePlane;

impl Node {
    /// 落盘消息历史（诊断与测试读它核对盘上的布局）。
    #[must_use]
    pub fn history(&self) -> &crate::history::History {
        &self.history
    }

    /// 内容存放面。
    #[must_use]
    pub fn storage(&self) -> &Arc<StoragePlane> {
        &self.storage
    }

    /// 通道上出现过的全部字节。
    #[must_use]
    pub fn observations(&self) -> Vec<crate::wire::Observation> {
        self.channel.observations()
    }

    /// 账本接缝收到过的全部字节。
    #[must_use]
    pub fn ledger_observations(&self) -> Vec<Vec<u8>> {
        self.ledger.observed_frames()
    }

    /// 内容存放面收到过的全部密文。
    #[must_use]
    pub fn storage_observations(&self) -> Vec<Vec<u8>> {
        self.storage.observed()
    }

    /// 发现计划：bootstrap 在前（若可用），DHT 永远在。
    #[must_use]
    pub fn discovery_plan(&self) -> &DiscoveryPlan {
        &self.discovery_plan
    }

    /// 这一次的入网结果。
    #[must_use]
    pub const fn join_report(&self) -> &meshline_discovery::JoinReport {
        &self.join
    }

    /// 挂在本端这条通道上的发现层。
    #[must_use]
    pub const fn discovery(&self) -> &Discovery {
        &self.discovery
    }
}
