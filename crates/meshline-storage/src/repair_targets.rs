// SPDX-License-Identifier: GPL-3.0-or-later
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

    // 这一次修复自己写下去的分片也要记进负载：否则「原地重建一片」之后，同一个节点还能再被
    // 挑中一次，最后它持有超过 m 片，丢它就是丢超过校验宽度的分片。
    let mut load = held.clone();
    let mut chosen: Vec<NodeId> = Vec::with_capacity(missing.len());
    for index in missing {
        let home = layout
            .slots
            .iter()
            .find(|slot| slot.index == *index)
            .map(|slot| slot.node);
        if let Some(home) = home
            && !sample.unreachable.contains(&home)
            && !chosen.contains(&home)
            && load.get(&home).copied().unwrap_or(0) < cap
        {
            *load.entry(home).or_insert(0) += 1;
            chosen.push(home);
            continue;
        }
        let pick = order
            .iter()
            .copied()
            .find(|candidate| {
                let node = reachable[*candidate].node;
                !chosen.contains(&node) && load.get(&node).copied().unwrap_or(0) < cap
            })
            .ok_or(StorageError::NotEnoughNodes {
                required: missing.len() as u32,
                available: reachable.len() as u32,
            })?;
        let node = reachable[pick].node;
        *load.entry(node).or_insert(0) += 1;
        chosen.push(node);
    }
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ErasurePolicy,
        manifest::{ShardSlot, StripeLayout},
        shard::{Shard, ShardDigest},
    };
    use meshline_core::BlobId;

    fn node(byte: u8) -> NodeId {
        NodeId::from_bytes([byte; NodeId::LEN])
    }

    fn slot(index: u16, node: NodeId) -> ShardSlot {
        ShardSlot {
            index,
            node,
            digest: ShardDigest::of(&[index as u8]),
        }
    }

    /// 最小集群（4+3 只要 3 个节点）里，一个落点失联、另一片在可达节点上丢失。
    fn minimum_cluster() -> (ObjectManifest, StripeLayout, read_path::StripeSample) {
        let (x, y, z) = (node(1), node(2), node(3));
        // X: s0,s1,s6；Y: s2,s3,s4；Z: s5。s0 丢失、Z 失联。
        let slots = vec![
            slot(0, x),
            slot(1, x),
            slot(2, y),
            slot(3, y),
            slot(4, y),
            slot(5, z),
            slot(6, x),
        ];
        let layout = StripeLayout {
            index: 0,
            shard_bytes: 16,
            slots,
        };
        let manifest = ObjectManifest {
            blob: BlobId::from_bytes([7; BlobId::LEN]),
            generation: 0,
            policy: ErasurePolicy::new(4, 3).expect("policy"),
            ciphertext_len: 64,
            stripe_count: 1,
            stripes: vec![layout.clone()],
        };
        let alive = [1_u16, 2, 3, 4, 6];
        let sample = read_path::StripeSample {
            index: 0,
            shards: alive
                .iter()
                .map(|index| Shard {
                    index: *index,
                    bytes: vec![*index as u8; 16],
                    digest: ShardDigest::of(&[*index as u8; 16]),
                })
                .collect(),
            unreachable: vec![z],
        };
        (manifest, layout, sample)
    }

    #[test]
    fn a_node_never_receives_two_of_this_calls_shards() {
        let (manifest, layout, sample) = minimum_cluster();
        let capacities = vec![
            NodeCapacity::unlimited(node(1)),
            NodeCapacity::unlimited(node(2)),
            NodeCapacity::unlimited(node(3)),
        ];
        // X 已经持有 2 片，还能再收 1 片；Y 已有 3 片（到顶）；Z 失联。所以两片里只有一片放得下。
        let error = replacement_nodes(&manifest, &layout, &sample, &capacities, 5, &[0, 5]).err();
        assert!(
            matches!(error, Some(StorageError::NotEnoughNodes { .. })),
            "refuse rather than pack a node past m, got {error:?}"
        );
    }

    #[test]
    fn a_single_missing_shard_goes_home() {
        let (manifest, layout, sample) = minimum_cluster();
        let capacities = vec![NodeCapacity::unlimited(node(1))];
        // 给一片时它回到清单记的 X 上，不算重新分布。
        assert_eq!(
            replacement_nodes(&manifest, &layout, &sample, &capacities, 5, &[0]).expect("targets"),
            vec![node(1)]
        );
    }
}
