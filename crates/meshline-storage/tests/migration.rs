//! 改参迁移：清单取代，旧集合保留 30 天（ADR-0005）。

mod common;

use common::harness::Harness;
use common::policy;
use meshline_storage::{ErasurePolicy, SUPERSEDE_GRACE_MS};

#[test]
fn migration_supersedes_the_manifest_and_keeps_the_old_set() {
    let case = Harness::store_object(10, 4, 4000);
    let now = 1_700_000_000_000_u64;
    let target = policy(6, 3);

    let plan = case
        .service
        .plan_migration(&case.blob, target, now)
        .expect("plan");
    assert_eq!(plan.from, policy(10, 4));
    assert_eq!(plan.to, target);
    assert_eq!(plan.manifest.shards.len(), 9);
    assert_eq!(plan.retained.len(), 14, "the whole old set is retained");
    assert_eq!(plan.retained_until_ms(), now + SUPERSEDE_GRACE_MS);

    assert!(!plan.collection_eligible(now));
    assert!(!plan.collection_eligible(now + SUPERSEDE_GRACE_MS - 1));
    assert!(plan.collection_eligible(now + SUPERSEDE_GRACE_MS));

    let before = case.shard_count();
    plan.apply(case.store.as_ref()).expect("apply shards");
    case.service.apply_migration(&plan).expect("supersede");

    assert!(
        case.shard_count() >= before,
        "old shards are retained, never erased remotely"
    );
    let retained = case.service.retained_sets(&case.blob).expect("retained");
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].collectible_at_ms(), now + SUPERSEDE_GRACE_MS);
    assert!(!retained[0].is_collectible(now));
    assert_eq!(case.service.policy_of(&case.blob).expect("policy"), target);
    assert_eq!(case.read().expect("read").expect("visible"), case.plaintext);
}

#[test]
fn the_superseded_manifest_stays_readable_through_the_grace_window() {
    let case = Harness::store_object(10, 4, 2000);
    let plan = case
        .service
        .plan_migration(&case.blob, policy(4, 4), 1_000)
        .expect("plan");
    plan.apply(case.store.as_ref()).expect("apply");
    case.service.apply_migration(&plan).expect("supersede");

    let old = case.service.retained_sets(&case.blob).expect("retained");
    assert_eq!(old.len(), 1);
    let recovered = meshline_storage::read_path::recover_plaintext(
        case.store.as_ref(),
        &meshline_storage::ReedSolomon,
        &common::XorSealer(common::harness::KEY),
        &old[0].manifest,
    )
    .expect("the old shard set is still intact");
    assert_eq!(recovered, case.plaintext);
}

#[test]
fn a_migration_target_equal_to_the_current_policy_still_works() {
    let case = Harness::store_object(4, 4, 900);
    let plan = case
        .service
        .plan_migration(&case.blob, ErasurePolicy::new(4, 4).expect("policy"), 1)
        .expect("plan");
    assert!(
        plan.retained.is_empty(),
        "identical shards need no retention"
    );
    plan.apply(case.store.as_ref()).expect("apply");
    assert_eq!(case.read().expect("read").expect("visible"), case.plaintext);
}

#[test]
fn migration_from_a_damaged_object_still_works_within_the_threshold() {
    let case = Harness::store_object(6, 3, 1500);
    case.lose(3);
    let plan = case
        .service
        .plan_migration(&case.blob, policy(10, 4), 5)
        .expect("plan");
    assert_eq!(plan.manifest.shards.len(), 14);
    plan.apply(case.store.as_ref()).expect("apply");
    case.service.apply_migration(&plan).expect("supersede");
    assert_eq!(case.read().expect("read").expect("visible"), case.plaintext);
}
