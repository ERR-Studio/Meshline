// SPDX-License-Identifier: GPL-3.0-or-later
//! 分布计划：确定性、种子、容量提示，以及「绝不能整份对象只在一个节点上」。

mod common;

use common::{nodes, policy};
use meshline_storage::{StorageError, placement};

#[test]
fn the_same_inputs_produce_the_same_plan() {
    let candidates = nodes(7);
    let first = placement::plan(policy(10, 4), 4096, 1, &candidates, 99).expect("plan");
    let second = placement::plan(policy(10, 4), 4096, 1, &candidates, 99).expect("plan");
    assert_eq!(first, second);
    assert_eq!(first.stripe(0).expect("stripe").len(), 14);
}

#[test]
fn the_seed_selects_a_different_plan() {
    let candidates = nodes(7);
    let first = placement::plan(policy(10, 4), 4096, 1, &candidates, 1).expect("plan");
    let second = placement::plan(policy(10, 4), 4096, 1, &candidates, 2).expect("plan");
    assert_ne!(first, second);
}

#[test]
fn shards_of_one_object_never_share_a_node_while_nodes_last() {
    for total in [(4_u16, 2_u16), (10, 4), (16, 6)] {
        let plan =
            placement::plan(policy(total.0, total.1), 1024, 1, &nodes(24), 21).expect("plan");
        assert_eq!(
            plan.distinct_nodes(0),
            usize::from(total.0 + total.1),
            "each shard should get its own node"
        );
    }
}

#[test]
fn a_single_node_can_never_host_an_object() {
    let error = placement::plan(policy(4, 2), 1024, 1, &nodes(1), 3).err();
    assert!(
        matches!(error, Some(StorageError::Placement { .. })),
        "one node must be refused, got {error:?}"
    );
}
