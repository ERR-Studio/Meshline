//! 修复落点的选择。
//!
//! 单独成文件是因为这里有一条容易被忽略的规则：分布是确定性的，**重算一次必然选回原来的
//! 节点**——如果那个节点刚失联，修复就等于往黑洞里写。所以候选集必须先剔除不可达节点。

use meshline_core::NodeId;

use crate::{
    StorageError,
    manifest::{ObjectManifest, StripeLayout},
    placement::{self, NodeCapacity, ShardPlacement},
    read_path,
};

/// 为一条条带缺失的分片挑新落点。
///
/// 分布是确定性的：拿同一批节点重算一遍，必然选回原来那个节点——如果它正是刚失联的，重建就
/// 等于往一个连不上的节点上写。所以先去掉不可达节点，再优先选没有存活副本的空节点；空节点不够
/// 时退回「所有可达节点」，宁可共置也不把分片写进黑洞。
pub(crate) fn replacement_nodes(
    manifest: &ObjectManifest,
    layout: &StripeLayout,
    sample: &read_path::StripeSample,
    nodes: &[NodeCapacity],
    seed: u64,
    needed: usize,
) -> Result<Vec<NodeId>, StorageError> {
    let alive: Vec<u16> = sample.shards.iter().map(|shard| shard.index).collect();
    let holding: Vec<NodeId> = layout
        .slots
        .iter()
        .filter(|slot| alive.contains(&slot.index))
        .map(|slot| slot.node)
        .collect();
    let reachable: Vec<NodeCapacity> = nodes
        .iter()
        .filter(|capacity| !sample.unreachable.contains(&capacity.node))
        .copied()
        .collect();
    let spare: Vec<NodeCapacity> = reachable
        .iter()
        .filter(|capacity| !holding.contains(&capacity.node))
        .copied()
        .collect();
    let candidates = if spare.len() >= 2 { spare } else { reachable };

    let shard_bytes = usize::try_from(layout.shard_bytes).map_err(|_| StorageError::Internal {
        reason: "shard size does not fit in this machine's usize",
    })?;
    let plan = placement::plan(
        manifest.policy,
        shard_bytes,
        layout.index + 1,
        &candidates,
        seed.wrapping_add(usize::from(layout.index) as u64),
    )?;
    let placements: &[ShardPlacement] = plan.stripe(layout.index).unwrap_or(&[]);
    let mut chosen = placements
        .iter()
        .map(|placement| placement.node)
        .collect::<Vec<_>>();
    if chosen.len() < needed {
        return Err(StorageError::Placement {
            reason: "the repair needs more nodes than the candidate set can hold",
        });
    }
    chosen.truncate(needed);
    Ok(chosen)
}
