// SPDX-License-Identifier: GPL-3.0-or-later
//! 失败注入：容错矩阵、位翻转、截断与门槛不足都必须失败关闭。

mod common;

use std::sync::Arc;

use common::{XorSealer, done, nodes, payload, policy};
use meshline_core::BlobId;
use meshline_storage::{
    CountingBlobIds, InMemoryShardStore, ReedSolomon, ShardKey, ShardStore, StorageError,
    StorageService,
};

struct Harness {
    service: StorageService,
    store: Arc<InMemoryShardStore>,
    blob: BlobId,
    plaintext: Vec<u8>,
}

fn harness(data_shards: u16, parity_shards: u16, len: usize) -> Harness {
    let store = Arc::new(InMemoryShardStore::new());
    let service = StorageService::new(
        Arc::new(ReedSolomon::new()),
        store.clone(),
        Arc::new(CountingBlobIds::new()),
        nodes(10),
        5,
    );
    let plaintext = payload(len);
    let manifest = done(service.store_plaintext(
        &XorSealer(0xff),
        &plaintext,
        policy(data_shards, parity_shards),
    ))
    .expect("store");
    Harness {
        service,
        store,
        blob: manifest.blob,
        plaintext,
    }
}

impl Harness {
    fn slots(&self) -> Vec<(meshline_core::NodeId, ShardKey)> {
        let manifest = self
            .service
            .manifest(&self.blob)
            .expect("manifest")
            .expect("visible");
        let mut slots = Vec::new();
        for layout in &manifest.stripes {
            for slot in &layout.slots {
                slots.push((slot.node, manifest.key(layout.index, slot.index)));
            }
        }
        slots
    }

    fn lose(&self, count: usize) {
        for (node, key) in self.slots().into_iter().take(count) {
            assert!(self.store.lose(&node, &key).expect("lose shard"));
        }
    }

    fn read(&self) -> Result<Option<Vec<u8>>, StorageError> {
        done(
            self.service
                .retrieve_plaintext(&XorSealer(0xff), &self.blob),
        )
    }
}

#[test]
fn losing_up_to_parity_shards_still_recovers() {
    for (data, parity) in [(4, 2), (8, 4), (10, 4)] {
        for lost in 0..=usize::from(parity) {
            let case = harness(data, parity, 2048 + lost);
            case.lose(lost);
            let recovered = case.read().expect("recover").expect("visible");
            assert_eq!(
                recovered, case.plaintext,
                "k={data} m={parity} lost={lost} should still recover"
            );
        }
    }
}

#[test]
fn losing_one_shard_more_than_parity_fails_closed() {
    for (data, parity) in [(4, 2), (8, 4), (10, 4)] {
        let lost = usize::from(parity) + 1;
        let case = harness(data, parity, 4096);
        case.lose(lost);
        let error = case.read().err();
        assert!(
            matches!(
                error,
                Some(StorageError::ThresholdNotMet {
                    have,
                    need,
                }) if have == data - 1 && need == data
            ),
            "k={data} m={parity} lost={lost} should fail closed, got {error:?}"
        );
    }
}

#[test]
fn a_bit_flip_is_detected_before_reconstruction() {
    let case = harness(10, 4, 4096);
    let (node, key) = case.slots()[3];
    case.store.flip_byte(&node, &key, 17).expect("corrupt");

    let error = case.read().err();
    assert!(
        matches!(error, Some(StorageError::DigestMismatch { index: 3 })),
        "a corrupted shard must be named, got {error:?}"
    );
}

#[test]
fn a_truncated_shard_is_rejected() {
    let case = harness(4, 4, 1024);
    let (node, key) = case.slots()[0];
    done(case.store.put(&node, &key, &[0_u8; 3])).expect("short shard");

    let error = case.read().err();
    assert!(
        matches!(error, Some(StorageError::DigestMismatch { index: 0 })),
        "a short shard must be rejected by its digest, got {error:?}"
    );
}

#[test]
fn parity_alone_cannot_reconstruct() {
    let case = harness(10, 4, 4096);
    let slots = case.slots();
    for (node, key) in slots.into_iter().take(10) {
        case.store.lose(&node, &key).expect("lose");
    }
    let error = case.read().err();
    assert!(
        matches!(
            error,
            Some(StorageError::ThresholdNotMet { have: 4, need: 10 })
        ),
        "four parity shards are not enough, got {error:?}"
    );
}

#[test]
fn every_shard_can_be_the_one_that_is_lost() {
    let len = 1500;
    let total = 14;
    for drop in 0..total {
        let case = harness(10, 4, len);
        let slots = case.slots();
        let mut kept_pattern = Vec::new();
        for (offset, (node, key)) in slots.into_iter().enumerate() {
            if offset == drop {
                case.store.lose(&node, &key).expect("lose");
            } else {
                kept_pattern.push(key.index);
            }
        }
        let recovered = case.read().expect("recover").expect("visible");
        assert_eq!(recovered, case.plaintext, "lost shard {drop}");
        assert_eq!(kept_pattern.len(), total - 1);
    }
}
