//! 修复：缺片可重建，缺到门槛以下就不可恢复。

mod common;

use common::harness::Harness;
use meshline_storage::StorageError;

#[test]
fn a_healthy_object_needs_no_repair() {
    let case = Harness::store_object(10, 4, 2048);
    assert!(
        case.service
            .plan_repair(&case.blob)
            .expect("plan")
            .is_none()
    );
}

#[test]
fn repair_rebuilds_exactly_the_lost_shards() {
    let case = Harness::store_object(10, 4, 5000);
    case.lose(3);

    let plan = case
        .service
        .plan_repair(&case.blob)
        .expect("plan")
        .expect("degraded");
    assert_eq!(plan.len(), 3);
    assert_eq!(plan.lost.len(), 3);

    let manifest = case.service.manifest(&case.blob).expect("m").expect("v");
    for (target, shard) in &plan.replacements {
        let slot = manifest
            .stripe(target.stripe)
            .expect("stripe")
            .slot(target.index)
            .expect("slot");
        assert_eq!(
            slot.digest, shard.digest,
            "a rebuilt shard must match the manifest digest"
        );
        assert!(shard.verify());
    }

    plan.apply(case.store.as_ref()).expect("apply");
    assert!(
        case.service
            .plan_repair(&case.blob)
            .expect("plan")
            .is_none(),
        "after repair the object is whole again"
    );
    assert_eq!(case.read().expect("read").expect("visible"), case.plaintext);
}

#[test]
fn repair_never_needs_a_key() {
    let case = Harness::store_object(6, 3, 1200);
    case.lose(2);
    let plan = case
        .service
        .plan_repair(&case.blob)
        .expect("plan")
        .expect("degraded");
    plan.apply(case.store.as_ref()).expect("apply");
    assert_eq!(case.read().expect("read").expect("visible"), case.plaintext);
}

#[test]
fn repair_below_the_threshold_is_refused() {
    let case = Harness::store_object(10, 4, 3000);
    case.lose(5);
    let error = case.service.plan_repair(&case.blob).err();
    assert!(
        matches!(
            error,
            Some(StorageError::ThresholdNotMet { have: 9, need: 10 })
        ),
        "below the threshold the object is unrecoverable, got {error:?}"
    );
}
