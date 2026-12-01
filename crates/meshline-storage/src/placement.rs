// SPDX-License-Identifier: GPL-3.0-or-later
//! 分片分布（规格 §4、C-STO-3：任何对象都不得只存在于一个节点）。
//!
//! 用 rendezvous hashing 给每个分片打分排序，分布只取决于「节点集合 + 种子 + 条带与分片序号」，
//! 同一组输入在任何节点上算出同一张计划。容量提示折算成整份对象的共享预算：一个节点被前几条
//! 条带用掉的槽位，后面不能再算一遍。
//!
//! 每条条带单独算一次（种子按条带号派生），这样不同条带的同号分片不会挤在同一批节点上。
//! 一条条带里同一个节点最多拿 `m` 片：丢一个节点最多丢 `m` 片，正好是这组编码扛得住的损失。
//! 所以硬约束是「至少两个节点有地方」加这条上限——凑不出这类布置时宁可拒绝，也不产出一张
//! 丢一个节点就整组重建不出来的计划。

use meshline_core::NodeId;

pub use crate::planner::plan;

/// 一个候选存储节点的容量提示。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NodeCapacity {
    /// 节点标识。
    pub node: NodeId,
    /// 还能承接的字节数；`u64::MAX` 表示不设上限。
    pub available_bytes: u64,
}

impl NodeCapacity {
    /// 按可用字节数给出容量提示。
    #[must_use]
    pub const fn new(node: NodeId, available_bytes: u64) -> Self {
        Self {
            node,
            available_bytes,
        }
    }

    /// 不设上限的节点。
    #[must_use]
    pub const fn unlimited(node: NodeId) -> Self {
        Self::new(node, u64::MAX)
    }
}

/// 一个分片的落点（条带内的序号）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShardPlacement {
    /// 分片序号，`[0, k)` 是数据分片。
    pub index: u16,
    /// 承接该分片的节点。
    pub node: NodeId,
}

/// 一次分布计算的结果：每条条带一张落点表。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlacementPlan {
    stripes: Vec<Vec<ShardPlacement>>,
}

impl PlacementPlan {
    /// 由每条条带的落点构造计划。
    #[must_use]
    pub fn new(stripes: Vec<Vec<ShardPlacement>>) -> Self {
        Self { stripes }
    }

    /// 每条条带的落点表。
    #[must_use]
    pub fn stripes(&self) -> &[Vec<ShardPlacement>] {
        &self.stripes
    }

    /// 某条条带的落点。
    #[must_use]
    pub fn stripe(&self, stripe: u16) -> Option<&[ShardPlacement]> {
        self.stripes.get(usize::from(stripe)).map(Vec::as_slice)
    }

    /// 某条条带里某个分片的落点。
    #[must_use]
    pub fn node_for(&self, stripe: u16, index: u16) -> Option<NodeId> {
        self.stripe(stripe)?
            .iter()
            .find(|placement| placement.index == index)
            .map(|placement| placement.node)
    }

    /// 某条条带用到的不同节点数量。
    #[must_use]
    pub fn distinct_nodes(&self, stripe: u16) -> usize {
        let Some(placements) = self.stripe(stripe) else {
            return 0;
        };
        let mut nodes = placements.iter().map(|p| p.node).collect::<Vec<_>>();
        nodes.sort_unstable();
        nodes.dedup();
        nodes.len()
    }
}
