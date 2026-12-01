// SPDX-License-Identifier: GPL-3.0-or-later
//! 候选存储节点集合。
//!
//! 分布计划每次写入时重新问一次「现在谁可以接分片」：联系人会变、对端容量会变、本端角色也会变。
//! 把节点表冻结在服务构造时，加过联系人之后的对象就永远只能落在旧集合上。

use async_trait::async_trait;

use crate::placement::NodeCapacity;

/// 可以承接分片的节点集合。
#[async_trait]
pub trait PeerSet: Send + Sync {
    /// 此刻可作为落点的节点，含本端自己。
    async fn nodes(&self) -> Vec<NodeCapacity>;
}

/// 一份固定的节点表。测试与「只用内存集群」的装配用它。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FixedPeers {
    nodes: Vec<NodeCapacity>,
}

impl FixedPeers {
    /// 由一份节点表构造。
    #[must_use]
    pub fn new(nodes: Vec<NodeCapacity>) -> Self {
        Self { nodes }
    }
}

#[async_trait]
impl PeerSet for FixedPeers {
    async fn nodes(&self) -> Vec<NodeCapacity> {
        self.nodes.clone()
    }
}
