// SPDX-License-Identifier: GPL-3.0-or-later
//! 条带边界的证据（ADR-0005 §1）：刚好一条、刚好装满、以及超出好几条。
//!
//! 数据全部现场生成，不入库，CI 不需要携带大文件。

mod common;

use common::{XorSealer, done, nodes, payload, policy};
use meshline_storage::{
    Ciphertext, ContentSealer, ErasureCoder, ReedSolomon, StorageService, stripe,
};

const KEY: u8 = 0xff;

fn ciphertext(len: usize) -> Ciphertext {
    XorSealer(KEY)
        .seal(&payload(len))
        .expect("seal")
        .into_ciphertext()
}

/// 编码后逐条重建，返回拼回来并截断的密文。
fn round_trip(
    coder: &ReedSolomon,
    source: &Ciphertext,
    policy: meshline_storage::ErasurePolicy,
) -> (usize, Ciphertext) {
    let encoded = coder.encode(source, policy).expect("encode");
    let mut bytes = Vec::new();
    for stripe in &encoded.stripes {
        bytes.extend(
            coder
                .reconstruct(encoded.policy, stripe.shape(), &stripe.shards)
                .expect("reconstruct"),
        );
    }
    bytes.truncate(source.len());
    (encoded.stripes.len(), Ciphertext::from_sealed_bytes(bytes))
}

#[test]
fn just_under_the_single_group_capacity_is_one_stripe() {
    // k=4 的一组容量是 4 × 16 MiB = 64 MiB。
    let capacity = 4 * stripe::MAX_SHARD_BYTES;
    let coder = ReedSolomon::new();
    let source = ciphertext(capacity - 1);
    let (stripes, recovered) = round_trip(&coder, &source, policy(4, 3));

    assert_eq!(stripes, 1);
    assert_eq!(recovered, source);
    assert_eq!(
        stripe::plan(capacity as u64 - 1, policy(4, 3))
            .expect("plan")
            .count,
        1
    );
}

#[test]
fn exactly_at_the_single_group_capacity_is_still_one_stripe() {
    let capacity = 4 * stripe::MAX_SHARD_BYTES;
    let coder = ReedSolomon::new();
    let source = ciphertext(capacity);
    let (stripes, recovered) = round_trip(&coder, &source, policy(4, 3));

    assert_eq!(stripes, 1);
    assert_eq!(recovered, source);
}

#[test]
fn several_stripes_over_the_capacity_are_each_encoded() {
    let capacity = 4 * stripe::MAX_SHARD_BYTES;
    let coder = ReedSolomon::new();
    let source = ciphertext(2 * capacity + 7);
    let (stripes, recovered) = round_trip(&coder, &source, policy(4, 3));

    assert_eq!(stripes, 3);
    assert_eq!(recovered, source);
    assert_eq!(
        stripe::plan(2 * capacity as u64 + 7, policy(4, 3))
            .expect("plan")
            .count,
        3
    );
}

#[test]
fn the_manifest_records_the_stripe_count_and_every_stripe_survives_a_read() {
    // 把单片上限压到 2 KiB，多条条带在几兆内就能覆盖到，重复调用也不必花时间。
    let store_nodes = nodes(10);
    let service = StorageService::new(
        std::sync::Arc::new(ReedSolomon::with_shard_limit(2048)),
        std::sync::Arc::new(meshline_storage::InMemoryShardStore::new()),
        std::sync::Arc::new(meshline_storage::CountingBlobIds::new()),
        store_nodes,
        23,
    );
    let plaintext = payload(40_000);
    let manifest =
        done(service.store_plaintext(&XorSealer(KEY), &plaintext, policy(4, 3))).expect("store");

    assert_eq!(manifest.stripe_count as usize, manifest.stripes.len());
    assert!(
        manifest.stripe_count > 1,
        "40 KiB over 2 KiB shards spans stripes"
    );
    for layout in &manifest.stripes {
        assert_eq!(layout.slots.len(), 7, "each stripe is its own k+m group");
        assert_eq!(layout.shard_bytes, 2048);
    }

    let recovered = done(service.retrieve_plaintext(&XorSealer(KEY), &manifest.blob))
        .expect("read")
        .expect("visible");
    assert_eq!(recovered, plaintext);
}

#[test]
fn a_damaged_stripe_fails_the_whole_read_closed() {
    let store = std::sync::Arc::new(meshline_storage::InMemoryShardStore::new());
    let service = StorageService::new(
        std::sync::Arc::new(ReedSolomon::with_shard_limit(2048)),
        store.clone(),
        std::sync::Arc::new(meshline_storage::CountingBlobIds::new()),
        nodes(10),
        29,
    );
    let manifest = done(service.store_plaintext(&XorSealer(KEY), &payload(40_000), policy(4, 3)))
        .expect("store");

    // 把第二条条带的数据分片全部拿掉：第一条再健康也不该读出半份内容。
    let second = &manifest.stripes[1];
    for slot in second.slots.iter().take(4) {
        store
            .lose(&slot.node, &manifest.key(second.index, slot.index))
            .expect("lose");
    }

    let error = done(service.retrieve_plaintext(&XorSealer(KEY), &manifest.blob)).err();
    assert!(
        matches!(
            error,
            Some(meshline_storage::StorageError::ThresholdNotMet { have: 3, need: 4 })
        ),
        "one degraded stripe must fail the object, got {error:?}"
    );
}
