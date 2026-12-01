// SPDX-License-Identifier: GPL-3.0-or-later
//! 软删除：本端隐藏、链上留痕、分片一片不动、没有远程擦除。

mod common;

use common::done;
use common::harness::{Harness, RecordingChain};
use meshline_core::BlobId;
use meshline_storage::{StorageError, Visibility};

#[test]
fn soft_delete_hides_locally_and_leaves_every_shard_in_place() {
    let case = done(Harness::store_object(4, 4, 1000));
    let shards = case.shard_count();
    let chain = RecordingChain { refuses: false };

    let record = case
        .service
        .soft_delete(&case.blob, 1_700_000_000_000, &chain)
        .expect("delete")
        .expect("known object");
    assert_eq!(record.visibility(), Visibility::Hidden);

    assert!(
        done(case.read()).expect("read").is_none(),
        "hidden from this device"
    );
    assert!(case.service.manifest(&case.blob).expect("m").is_none());
    let kept = case.service.record(&case.blob).expect("r").expect("kept");
    assert!(!kept.is_visible());
    assert_eq!(kept.deleted.expect("tombstone").blob, case.blob);
    assert_eq!(
        case.shard_count(),
        shards,
        "soft delete must not erase a single shard"
    );
}

#[test]
fn a_refused_tombstone_leaves_the_object_visible() {
    let case = done(Harness::store_object(4, 4, 1000));
    let chain = RecordingChain { refuses: true };
    let error = case.service.soft_delete(&case.blob, 1, &chain).err();
    assert!(matches!(error, Some(StorageError::Chain)), "got {error:?}");
    assert!(done(case.read()).expect("read").is_some());
}

#[test]
fn deleting_an_unknown_object_is_a_no_op() {
    let case = done(Harness::store_object(4, 4, 16));
    let absent = BlobId::from_bytes([7; BlobId::LEN]);
    let chain = RecordingChain { refuses: false };
    assert!(
        case.service
            .soft_delete(&absent, 1, &chain)
            .expect("noop")
            .is_none()
    );
    assert_eq!(case.service.len().expect("len"), 1);
}
