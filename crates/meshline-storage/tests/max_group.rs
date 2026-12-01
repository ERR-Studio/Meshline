// SPDX-License-Identifier: GPL-3.0-or-later
//! 一组的最大分片数（ADR-0005 的 `k+m` 上限）。
//!
//! `reed-solomon-simd` 工作在 GF(2^16) 上，一组最多 65536 片：`k=64512, m=1024` 正好填满
//! 这个上限，健康时有 65536 片存活。这个数比 `u16` 能表示的最大值大一，所以存活计数不能先压成
//! `u16`，否则"一片没丢"的对象反而读不出来。测试把单片压到 2 字节，整组只有 128 KiB。

mod common;

use std::sync::Arc;

use common::{XorSealer, done, nodes, payload};
use meshline_storage::NodeCapacity;
use meshline_storage::{
    CountingBlobIds, ErasurePolicy, InMemoryShardStore, ReedSolomon, StorageService,
};

const KEY: u8 = 0xff;

/// 一组能到 65536 片、同时每个节点还能只放 1024 片的参数：k + m 正好是域的大小。
fn max_policy() -> ErasurePolicy {
    ErasurePolicy::new(64_512, 1_024).expect("the field's maximum group")
}

/// 64 个节点 × 每节点上限 1024 片 = 65536，正好铺满一组。
fn many_nodes() -> Vec<NodeCapacity> {
    nodes(64)
}

fn service() -> StorageService {
    StorageService::new(
        Arc::new(ReedSolomon::with_shard_limit(2)),
        Arc::new(InMemoryShardStore::new()),
        Arc::new(CountingBlobIds::new()),
        many_nodes(),
        31,
    )
}

#[test]
fn a_full_group_of_65536_shards_round_trips() {
    let service = service();
    let plaintext = payload(8);
    let manifest =
        done(service.store_plaintext(&XorSealer(KEY), &plaintext, max_policy())).expect("store");

    assert_eq!(manifest.policy.total_shards(), 65_536);
    assert_eq!(manifest.stripes.len(), 1);
    assert_eq!(manifest.stripes[0].slots.len(), 65_536);

    let recovered = done(service.retrieve_plaintext(&XorSealer(KEY), &manifest.blob))
        .expect("read")
        .expect("visible");
    assert_eq!(recovered, plaintext);
}

#[test]
fn a_full_group_is_reported_healthy_rather_than_unreadable() {
    let service = service();
    let manifest =
        done(service.store_plaintext(&XorSealer(KEY), &payload(8), max_policy())).expect("store");

    assert!(
        done(service.plan_repair(&manifest.blob))
            .expect("plan")
            .is_none(),
        "65536 live shards is healthy, not an internal error"
    );
}

#[test]
fn one_shard_short_of_a_full_group_still_reconstructs() {
    // 丢掉 0 号分片后还剩 65535 片，正好等于门槛：校验片顶上。
    let store = Arc::new(InMemoryShardStore::new());
    let service = StorageService::new(
        Arc::new(ReedSolomon::with_shard_limit(2)),
        store.clone(),
        Arc::new(CountingBlobIds::new()),
        many_nodes(),
        37,
    );
    let plaintext = payload(8);
    let manifest =
        done(service.store_plaintext(&XorSealer(KEY), &plaintext, max_policy())).expect("store");

    let first = manifest.stripes[0].slots[0];
    store
        .lose(&first.node, &manifest.key(0, first.index))
        .expect("lose");

    let recovered = done(service.retrieve_plaintext(&XorSealer(KEY), &manifest.blob))
        .expect("read")
        .expect("visible");
    assert_eq!(recovered, plaintext);
}
