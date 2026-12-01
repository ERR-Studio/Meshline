//! 分布计划的计算（类型见 [`crate::placement`]）。

use std::collections::BTreeMap;

use meshline_core::NodeId;

use crate::{
    ErasurePolicy, StorageError,
    placement::{NodeCapacity, PlacementPlan, ShardPlacement},
    rendezvous::{score, stripe_seed},
};

/// 「一个节点装不下整个对象」（C-STO-3）的固定理由文本。
const NO_SINGLE_NODE: &str =
    "at least two nodes with room are required; an object must never live on a single node";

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
    // 容量预算按整份对象算：每条条带各自重置一遍的话，同一条条带之外的字节就没人记账，
    // 一个节点会被分到远超它自报容量的字节，后端在上传途中才发现装不下。
    let per_shard = shard_bytes.max(1) as u64;
    let mut remaining: BTreeMap<NodeId, u64> = nodes
        .iter()
        .filter(|capacity| capacity.available_bytes >= per_shard)
        .map(|capacity| {
            let shards = if capacity.available_bytes == u64::MAX {
                u64::MAX
            } else {
                capacity.available_bytes / per_shard
            };
            (capacity.node, shards)
        })
        .collect();
    if remaining.len() < 2 {
        return Err(StorageError::Placement {
            reason: NO_SINGLE_NODE,
        });
    }

    let total = usize::try_from(policy.total_shards()).map_err(|_| StorageError::Placement {
        reason: "shard count does not fit in this machine's usize",
    })?;
    let mut stripes = Vec::with_capacity(usize::from(stripe_count));
    for stripe in 0..stripe_count {
        // 预算在条带之间是共享的，前面几条可能把一批小节点耗尽；只剩一个节点有地方时，
        // 这条条带会整个落在它身上，而丢一个节点就是丢失整条条带。
        if remaining.values().filter(|left| **left > 0).count() < 2 {
            return Err(StorageError::Placement {
                reason: "fewer than two nodes have room left for this stripe",
            });
        }
        stripes.push(plan_stripe(
            total,
            &mut remaining,
            stripe_seed(seed, stripe),
        )?);
    }
    Ok(PlacementPlan::new(stripes))
}

fn plan_stripe(
    total: usize,
    remaining: &mut BTreeMap<NodeId, u64>,
    seed: u64,
) -> Result<Vec<ShardPlacement>, StorageError> {
    let mut used: BTreeMap<NodeId, u64> = BTreeMap::new();
    let mut placements = Vec::with_capacity(total);

    for index in 0..total {
        let shard = u16::try_from(index).map_err(|_| StorageError::Placement {
            reason: "shard index does not fit in 16 bits",
        })?;
        let mut ranked = remaining
            .keys()
            .map(|node| (score(seed, node, shard), *node))
            .collect::<Vec<_>>();
        ranked.sort_unstable_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));

        let has_room = |node: &NodeId| remaining.get(node).copied().unwrap_or(0) > 0;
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
        if let Some(left) = remaining.get_mut(&chosen)
            && *left != u64::MAX
        {
            *left -= 1;
        }
        placements.push(ShardPlacement {
            index: shard,
            node: chosen,
        });
    }

    Ok(placements)
}
