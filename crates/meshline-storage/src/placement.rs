//! 分片分布（规格 §4、C-STO-3：任何对象都不得只存在于一个节点）。
//!
//! 用 rendezvous hashing 给每个分片打分排序，因此分布只取决于「节点集合 + 种子 + 分片序号」，
//! 同一组输入在任何节点上算出同一张计划，不依赖随机数或本地状态。容量提示按「这个节点还能装
//! 几个分片」折算成预算，超预算的节点不再被选中。
//!
//! 约束只有两条，都是硬的：至少两个可用节点；对象的分片优先落在互不相同的节点上。节点数少于
//! 分片数时只能复用节点，此时轮流铺开，仍然不会让某一个节点独占整个对象。

use std::collections::BTreeMap;

use meshline_core::NodeId;
use twox_hash::xxhash64::Hasher;

use crate::{ErasurePolicy, StorageError};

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

/// 一个分片的落点。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShardPlacement {
    /// 分片序号。
    pub index: u16,
    /// 承接该分片的节点。
    pub node: NodeId,
}

/// 一次分布计算的结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlacementPlan {
    placements: Vec<ShardPlacement>,
}

impl PlacementPlan {
    /// 由给定的落点构造计划。
    #[must_use]
    pub fn new(placements: Vec<ShardPlacement>) -> Self {
        Self { placements }
    }

    /// 全部落点，按分片序号排列。
    #[must_use]
    pub fn placements(&self) -> &[ShardPlacement] {
        &self.placements
    }

    /// 某个分片的落点。
    #[must_use]
    pub fn node_for(&self, index: u16) -> Option<NodeId> {
        self.placements
            .iter()
            .find(|placement| placement.index == index)
            .map(|placement| placement.node)
    }

    /// 计划里出现过的不同节点数量。
    #[must_use]
    pub fn distinct_nodes(&self) -> usize {
        let mut seen = self.placements.iter().map(|p| p.node).collect::<Vec<_>>();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    }
}

/// 按 rendezvous hashing 为每一个分片选一个节点。
///
/// # Errors
///
/// 可用节点少于两个、或所有节点的容量预算都已被这一批分片用尽时返回错误；不会退化成把整个
/// 对象塞给一个节点。
pub fn plan(
    policy: ErasurePolicy,
    shard_bytes: usize,
    nodes: &[NodeCapacity],
    seed: u64,
) -> Result<PlacementPlan, StorageError> {
    let per_shard = shard_bytes.max(1) as u64;
    let budgets: BTreeMap<NodeId, u64> = nodes
        .iter()
        .filter(|capacity| capacity.available_bytes >= per_shard)
        .map(|capacity| {
            let slots = if capacity.available_bytes == u64::MAX {
                u64::MAX
            } else {
                capacity.available_bytes / per_shard
            };
            (capacity.node, slots)
        })
        .collect();

    if budgets.len() < 2 {
        return Err(StorageError::Placement {
            reason: "at least two nodes with room are required; an object must never live on a single node",
        });
    }

    let mut used: BTreeMap<NodeId, u64> = BTreeMap::new();
    let mut placements = Vec::with_capacity(usize::from(policy.total_shards()));

    for index in 0..policy.total_shards() {
        let mut ranked = budgets
            .keys()
            .map(|node| (score(seed, node, index), *node))
            .collect::<Vec<_>>();
        ranked.sort_unstable_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));

        let has_room = |node: &NodeId| used.get(node).copied().unwrap_or(0) < budgets[node];
        let chosen = ranked
            .iter()
            .map(|(_, node)| *node)
            .find(|node| !used.contains_key(node) && has_room(node))
            .or_else(|| {
                ranked
                    .iter()
                    .map(|(_, node)| *node)
                    .find(|node| has_room(node))
            })
            .ok_or(StorageError::Placement {
                reason: "no node has capacity left for this shard",
            })?;

        *used.entry(chosen).or_insert(0) += 1;
        placements.push(ShardPlacement {
            index,
            node: chosen,
        });
    }

    Ok(PlacementPlan::new(placements))
}

/// 一个节点在一个分片上的 rendezvous 分数。
fn score(seed: u64, node: &NodeId, index: u16) -> u64 {
    let mut key = [0_u8; NodeId::LEN + 2];
    key[..NodeId::LEN].copy_from_slice(node.as_bytes());
    key[NodeId::LEN..].copy_from_slice(&index.to_le_bytes());
    Hasher::oneshot(seed, &key)
}
