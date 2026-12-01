//! 分片分布（规格 §4、C-STO-3：任何对象都不得只存在于一个节点）。
//!
//! 用 rendezvous hashing 给每个分片打分排序，因此分布只取决于「节点集合 + 种子 + 条带与分片序号」，
//! 同一组输入在任何节点上算出同一张计划，不依赖随机数或本地状态。容量提示按「这个节点还能装几个
//! 分片」折算成预算，超预算的节点不再被选中。
//!
//! 每条条带单独算一次（种子按条带号派生），这样不同条带的同号分片不会挤在同一批节点上。
//! 约束只有两条，都是硬的：至少两个可用节点；一条条带的分片优先落在互不相同的节点上。

use std::collections::BTreeMap;

use crate::{
    ErasurePolicy, StorageError,
    rendezvous::{score, stripe_seed},
};
use meshline_core::NodeId;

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

/// 为每条条带的每个分片选一个节点。
///
/// # Errors
///
/// 条带数为 0、可用节点少于两个、或容量预算被这一批分片用尽时返回错误；不会退化成把整个
/// 对象塞给一个节点。
pub fn plan(
    policy: ErasurePolicy,
    shard_bytes: usize,
    stripe_count: u16,
    nodes: &[NodeCapacity],
    seed: u64,
) -> Result<PlacementPlan, StorageError> {
    if stripe_count == 0 {
        return Err(StorageError::Placement {
            reason: "at least one stripe is required",
        });
    }
    let mut stripes = Vec::with_capacity(usize::from(stripe_count));
    for stripe in 0..stripe_count {
        stripes.push(plan_stripe(
            policy,
            shard_bytes,
            nodes,
            stripe_seed(seed, stripe),
        )?);
    }
    Ok(PlacementPlan::new(stripes))
}

fn plan_stripe(
    policy: ErasurePolicy,
    shard_bytes: usize,
    nodes: &[NodeCapacity],
    seed: u64,
) -> Result<Vec<ShardPlacement>, StorageError> {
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

    let total = usize::try_from(policy.total_shards()).map_err(|_| StorageError::Placement {
        reason: "shard count does not fit in this machine's usize",
    })?;
    let mut used: BTreeMap<NodeId, u64> = BTreeMap::new();
    let mut placements = Vec::with_capacity(total);

    for index in 0..total {
        let shard = u16::try_from(index).map_err(|_| StorageError::Placement {
            reason: "shard index does not fit in 16 bits",
        })?;
        let mut ranked = budgets
            .keys()
            .map(|node| (score(seed, node, shard), *node))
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
            index: shard,
            node: chosen,
        });
    }

    Ok(placements)
}
