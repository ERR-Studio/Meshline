// SPDX-License-Identifier: GPL-3.0-or-later
//! 容量预算与耐久性上限：`plan` 只能产出「丢一个节点还重建得出来」的布置。

mod common;

use common::{node, nodes, policy};
use meshline_storage::{NodeCapacity, SIZE_TIERS, StorageError, placement};

/// 换一组节点标识，避免「同一批节点」被当成同一个计划。
fn other_nodes(start: u8, count: u8) -> Vec<NodeCapacity> {
    (start..start + count)
        .map(|index| NodeCapacity::unlimited(node(index)))
        .collect()
}

#[test]
fn fewer_nodes_than_shards_still_spreads_the_object() {
    // 10+4 一共 14 片，m=4，所以至少要有 4 个节点才能做到「丢任何一个节点都还剩 k 片」。
    let plan = placement::plan(policy(10, 4), 1024, 1, &nodes(4), 8).expect("plan");
    assert_eq!(plan.distinct_nodes(0), 4);
    for candidate in nodes(4) {
        let held = plan
            .stripe(0)
            .expect("stripe")
            .iter()
            .filter(|placement| placement.node == candidate.node)
            .count();
        assert!(held >= 1, "every usable node should carry a shard");
        assert!(held <= 4, "no node may hold more than the parity width");
    }

    // 三个节点就得有人扛 5 片，丢它就是丢超过 m 片，宁可拒绝也不装作可用。
    let error = placement::plan(policy(10, 4), 1024, 1, &nodes(3), 8).err();
    assert!(
        matches!(
            error,
            Some(StorageError::NotEnoughNodes {
                required: 4,
                available: 3
            })
        ),
        "10+4 needs four nodes, got {error:?}"
    );
}

#[test]
fn capacity_hints_bound_how_many_shards_a_node_takes() {
    let shard_bytes = 4096;
    let crowded = NodeCapacity::new(node(1), (shard_bytes * 2) as u64);
    let mut candidates = vec![crowded];
    candidates.extend(other_nodes(2, 6));

    let plan = placement::plan(policy(4, 4), shard_bytes, 1, &candidates, 4).expect("plan");
    let held = plan
        .stripe(0)
        .expect("stripe")
        .iter()
        .filter(|placement| placement.node == node(1))
        .count();
    assert!(held <= 2, "node 1 has room for 2 shards, got {held}");
}

#[test]
fn a_full_node_is_skipped_entirely() {
    let full = NodeCapacity::new(node(1), 0);
    let mut candidates = vec![full];
    candidates.extend(other_nodes(2, 4));

    let plan = placement::plan(policy(4, 2), 1024, 1, &candidates, 5).expect("plan");
    assert!(
        plan.stripe(0)
            .expect("stripe")
            .iter()
            .all(|placement| placement.node != node(1)),
        "a node with no room must not receive a shard"
    );
}

#[test]
fn a_three_stripe_object_cannot_pretend_each_stripe_has_its_own_budget() {
    let shard_bytes = 1024;
    // 7 个节点，每个只装得下 2 片：合计 14 个槽位，够一条 4+3 条带，不够三条要的 21 片。
    let one_stripe_each: Vec<NodeCapacity> = (1..=7)
        .map(|index| NodeCapacity::new(node(index), 2 * shard_bytes as u64))
        .collect();

    assert!(placement::plan(policy(4, 3), shard_bytes, 1, &one_stripe_each, 7).is_ok());
    let error = placement::plan(policy(4, 3), shard_bytes, 3, &one_stripe_each, 7).err();
    assert!(
        matches!(error, Some(StorageError::NotEnoughNodes { .. })),
        "three stripes need 21 shards, the nodes hold 14, got {error:?}"
    );

    let roomy: Vec<NodeCapacity> = (1..=7)
        .map(|index| NodeCapacity::new(node(index), 5 * shard_bytes as u64))
        .collect();
    assert!(placement::plan(policy(4, 3), shard_bytes, 3, &roomy, 7).is_ok());
}

#[test]
fn a_drained_pool_never_collapses_a_later_stripe_onto_one_node() {
    let shard_bytes = 1024;
    // A 装得下 100 片，另外六个各装 1 片：第一条条带正好把这六个各用一次，
    // 之后只剩 A 有地方——第二条条带如果整组落在 A 上，丢 A 就丢整条条带。
    let mut lopsided = vec![NodeCapacity::new(node(1), 100 * shard_bytes as u64)];
    lopsided.extend((2..=7).map(|index| NodeCapacity::new(node(index), shard_bytes as u64)));

    let error = placement::plan(policy(4, 3), shard_bytes, 2, &lopsided, 11).err();
    assert!(
        matches!(
            error,
            Some(StorageError::NotEnoughNodes {
                required: 3,
                available: 1
            })
        ),
        "a stripe with one node left must be refused, got {error:?}"
    );

    // 结论不变：单条条带在同样的节点上正常分布。
    assert!(placement::plan(policy(4, 3), shard_bytes, 1, &lopsided, 11).is_ok());
}

#[test]
fn no_node_carries_more_than_the_parity_width_of_one_stripe() {
    let shard_bytes = 1024;
    let three = (1..=3)
        .map(|index| NodeCapacity::new(node(index), u64::MAX))
        .collect::<Vec<_>>();
    // 3 个节点、4+3 共 7 片、m=3：分布只能是 3/2/2，任何单节点最多 3 片，丢一个还能重建。
    let plan = placement::plan(policy(4, 3), shard_bytes, 1, &three, 13).expect("plan");
    let mut per_node: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for shard in &plan.stripes()[0] {
        *per_node.entry(shard.node.to_string()).or_default() += 1;
    }
    assert!(per_node.values().all(|count| *count <= 3), "{per_node:?}");

    // 只剩两个节点时，7 片必然有一个节点要拿 4 片以上，只能拒绝而不是悄悄接受。
    let two = (1..=2)
        .map(|index| NodeCapacity::new(node(index), u64::MAX))
        .collect::<Vec<_>>();
    let error = placement::plan(policy(4, 3), shard_bytes, 1, &two, 13).err();
    assert!(
        matches!(
            error,
            Some(StorageError::NotEnoughNodes {
                required: 3,
                available: 2
            })
        ),
        "two nodes cannot carry 7 shards within a 3-shard-per-node cap, got {error:?}"
    );
}

#[test]
fn exhausted_capacity_fails_instead_of_overloading() {
    let tight: Vec<NodeCapacity> = (1..=2)
        .map(|index| NodeCapacity::new(node(index), 1024))
        .collect();
    let error = placement::plan(policy(10, 4), 1024, 1, &tight, 6).err();
    assert!(
        matches!(error, Some(StorageError::NotEnoughNodes { .. })),
        "two nodes with one shard of room cannot host 14 shards, got {error:?}"
    );
}

#[test]
fn every_tier_names_its_minimum_cluster_size() {
    // README 里写下的「每档最少几个节点」必须和实际计划一致：正好够就通过，少一个就报
    // NotEnoughNodes 并说出需要的数目。
    for tier in SIZE_TIERS {
        let total = tier.policy.total_shards() as usize;
        let needed = total.div_ceil(usize::from(tier.policy.parity_shards()));

        let error = placement::plan(tier.policy, 1024, 1, &nodes(needed as u8 - 1), 17).err();
        assert!(
            matches!(
                error,
                Some(StorageError::NotEnoughNodes {
                    required,
                    available,
                }) if required as usize == needed && available as usize == needed - 1
            ),
            "{total} shards need {needed} nodes, got {error:?}"
        );
        assert!(
            placement::plan(tier.policy, 1024, 1, &nodes(needed as u8), 17).is_ok(),
            "{needed} nodes must be enough for {total} shards"
        );
    }
}
