//! 修复落点的选择。
//!
//! 单独成文件是因为这里有两条容易被忽略的规则：落点优先放回清单记的那个节点（`apply_repair`
//! 会把它写进新清单，所以搬走也有记录）；一个节点在一组里存的片数不能超过 `m`，否则丢它就是
//! 丢超过校验宽度的分片。修复只搬几片，不做整条条带的容量与节点数检查——那是初次分布的事。

use std::collections::BTreeMap;

use meshline_core::NodeId;

use crate::{
    StorageError,
    manifest::{ObjectManifest, StripeLayout},
    placement::NodeCapacity,
    read_path,
    rendezvous::score,
};

/// 为一组缺失的分片挑新落点。
///
/// 清单里的落点优先：节点可达、且这条条带在它上面已有的存活副本还没到 `m`，就原地重建，避免
/// 无谓地改写清单。需要搬走时按「这条条带里已存几片」升序、再按 rendezvous 分数降序挑候选，
/// 已经有 `m` 片存活副本的节点永远不会被选中。
pub(crate) fn replacement_nodes(
    manifest: &ObjectManifest,
    layout: &StripeLayout,
    sample: &read_path::StripeSample,
    nodes: &[NodeCapacity],
    seed: u64,
    missing: &[u16],
) -> Result<Vec<NodeId>, StorageError> {
    let alive = sample
        .shards
        .iter()
        .map(|shard| shard.index)
        .collect::<Vec<_>>();
    let mut held: BTreeMap<NodeId, u16> = BTreeMap::new();
    for slot in &layout.slots {
        if alive.contains(&slot.index) {
            *held.entry(slot.node).or_insert(0) += 1;
        }
    }
    let cap = manifest.policy.parity_shards();
    let within_cap = |node: &NodeId| held.get(node).copied().unwrap_or(0) < cap;

    let reachable: Vec<&NodeCapacity> = nodes
        .iter()
        .filter(|capacity| !sample.unreachable.contains(&capacity.node))
        .filter(|capacity| capacity.available_bytes >= layout.shard_bytes)
        .filter(|capacity| within_cap(&capacity.node))
        .collect();

    let stripe_seed = seed.wrapping_add(u64::from(layout.index));
    let mut order: Vec<usize> = (0..reachable.len()).collect();
    order.sort_unstable_by(|left, right| {
        let load = |index: usize| held.get(&reachable[index].node).copied().unwrap_or(0);
        load(*left).cmp(&load(*right)).then_with(|| {
            score(stripe_seed, &reachable[*right].node, layout.index)
                .cmp(&score(stripe_seed, &reachable[*left].node, layout.index))
                .then(reachable[*left].node.cmp(&reachable[*right].node))
        })
    });

    let mut chosen = Vec::with_capacity(missing.len());
    let mut used: Vec<usize> = Vec::with_capacity(missing.len());
    for index in missing {
        let home = layout
            .slots
            .iter()
            .find(|slot| slot.index == *index)
            .map(|slot| slot.node);
        if let Some(home) = home
            && !sample.unreachable.contains(&home)
            && within_cap(&home)
            && !chosen.contains(&home)
        {
            chosen.push(home);
            continue;
        }
        let pick = order
            .iter()
            .copied()
            .find(|candidate| !used.contains(candidate))
            .ok_or(StorageError::NotEnoughNodes {
                required: missing.len() as u32,
                available: reachable.len() as u32,
            })?;
        used.push(pick);
        chosen.push(reachable[pick].node);
    }
    Ok(chosen)
}
