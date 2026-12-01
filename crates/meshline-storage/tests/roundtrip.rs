// SPDX-License-Identifier: GPL-3.0-or-later
//! 往返：0 B、1 B、刚好一个分片、多分片、大对象，以及整条服务路径。

mod common;

use common::{XorSealer, done, nodes, payload, policy};
use meshline_storage::{ReedSolomon, StorageService};

fn assert_round_trip(len: usize, data_shards: u16, parity_shards: u16) {
    let service = StorageService::in_memory(nodes(8), 7);
    let sealer = XorSealer(0xff);
    let plaintext = payload(len);
    let policy = policy(data_shards, parity_shards);

    let manifest = done(service.store_plaintext(&sealer, &plaintext, policy)).expect("store");
    assert_eq!(manifest.policy, policy);
    assert_eq!(manifest.stripe_count, 1, "small objects are one stripe");
    assert_eq!(
        manifest.stripes[0].slots.len() as u32,
        policy.total_shards()
    );

    let recovered = done(service.retrieve_plaintext(&sealer, &manifest.blob))
        .expect("retrieve")
        .expect("visible");
    assert_eq!(recovered, plaintext, "round trip failed at {len} bytes");
}

#[test]
fn empty_object_round_trips() {
    assert_round_trip(0, 4, 2);
    assert_round_trip(0, 10, 4);
}

#[test]
fn single_byte_object_round_trips() {
    assert_round_trip(1, 2, 4);
    assert_round_trip(1, 10, 4);
}

#[test]
fn an_object_exactly_one_shard_wide_round_trips() {
    assert_round_trip(4, 4, 2);
    assert_round_trip(10, 10, 4);
}

#[test]
fn multi_shard_objects_round_trip() {
    for len in [15, 255, 1000, 10_000, 65_536] {
        assert_round_trip(len, 10, 4);
        assert_round_trip(len, 4, 4);
    }
}

#[test]
fn object_sizes_that_plan_an_odd_shard_length_still_write() {
    // 1 MiB 配 6 个数据块，自然分片长度是 174763（奇数）；编码库要求 2 的倍数。
    assert_round_trip(1024 * 1024, 6, 3);
    assert_round_trip(1024 * 1024 + 1, 6, 3);
    assert_round_trip(999_983, 6, 3);
}

#[test]
fn a_large_object_round_trips() {
    assert_round_trip(2 * 1024 * 1024, 10, 4);
}

#[test]
fn shards_are_spread_across_nodes() {
    let service = StorageService::in_memory(nodes(8), 11);
    let manifest = done(service.store_plaintext(&XorSealer(0xff), &payload(4096), policy(4, 4)))
        .expect("store");

    let slots = &manifest.stripes[0].slots;
    let mut nodes_used = slots.iter().map(|slot| slot.node).collect::<Vec<_>>();
    nodes_used.sort_unstable();
    nodes_used.dedup();
    assert_eq!(
        nodes_used.len(),
        slots.len(),
        "every shard should land on its own node when nodes are plentiful"
    );
}

#[test]
fn a_missing_object_is_reported_as_absent() {
    let service = StorageService::in_memory(nodes(4), 3);
    let absent = meshline_core::BlobId::from_bytes([9; meshline_core::BlobId::LEN]);
    assert!(
        done(service.retrieve_ciphertext(&absent))
            .expect("lookup")
            .is_none()
    );
    assert!(service.manifest(&absent).expect("lookup").is_none());
}

#[test]
fn the_raw_coder_round_trips_without_the_service() {
    use meshline_storage::{Ciphertext, ErasureCoder};

    let coder = ReedSolomon::new();
    let ciphertext = Ciphertext::from_sealed_bytes(payload(333));
    let encoded = coder.encode(&ciphertext, policy(6, 3)).expect("encode");
    let stripe = &encoded.stripes[0];
    let subset = stripe.shards[..6].to_vec();
    let recovered = coder
        .reconstruct(encoded.policy, stripe.shape(), &subset)
        .expect("reconstruct");
    assert_eq!(&recovered[..333], ciphertext.as_bytes());

    let only_parity = stripe.shards[6..].to_vec();
    let error = coder
        .reconstruct(encoded.policy, stripe.shape(), &only_parity)
        .err();
    assert!(matches!(
        error,
        Some(meshline_storage::StorageError::ThresholdNotMet { have: 3, need: 6 })
    ));
}
