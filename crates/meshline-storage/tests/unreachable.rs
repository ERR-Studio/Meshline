//! 节点不可达与修复落点迁移：缺一个节点不该毁掉一次读取，搬走的副本必须记进清单。

mod common;

use std::sync::Arc;

use common::flaky::UnreachableNodes;
use common::{XorSealer, nodes, payload, policy};
use meshline_core::BlobId;
use meshline_storage::{CountingBlobIds, ReedSolomon, StorageError, StorageService};

const KEY: u8 = 0xff;

struct Case {
    service: StorageService,
    store: Arc<UnreachableNodes>,
    blob: BlobId,
    plaintext: Vec<u8>,
}

fn case(data_shards: u16, parity_shards: u16, len: usize) -> Case {
    let store = Arc::new(UnreachableNodes::new());
    let service = StorageService::new(
        Arc::new(ReedSolomon),
        store.clone(),
        Arc::new(CountingBlobIds::new()),
        nodes(10),
        17,
    );
    let plaintext = payload(len);
    let manifest = service
        .store_plaintext(
            &XorSealer(KEY),
            &plaintext,
            policy(data_shards, parity_shards),
        )
        .expect("store");
    Case {
        service,
        store,
        blob: manifest.blob,
        plaintext,
    }
}

#[test]
fn an_unreachable_node_does_not_break_a_read_that_has_enough_shards() {
    let case = case(10, 4, 4096);
    let manifest = case.service.manifest(&case.blob).expect("m").expect("v");
    case.store.take_down(manifest.shards[0].node);

    let recovered = case
        .service
        .retrieve_plaintext(&XorSealer(KEY), &case.blob)
        .expect("read")
        .expect("visible");
    assert_eq!(recovered, case.plaintext);
}

#[test]
fn losing_more_nodes_than_parity_fails_closed() {
    let case = case(10, 4, 4096);
    let manifest = case.service.manifest(&case.blob).expect("m").expect("v");
    let down = manifest
        .shards
        .iter()
        .take(5)
        .map(|slot| slot.node)
        .collect::<Vec<_>>();
    for node in &down {
        case.store.take_down(*node);
    }
    let reachable = manifest
        .shards
        .iter()
        .filter(|slot| !down.contains(&slot.node))
        .count() as u16;

    let error = case
        .service
        .retrieve_plaintext(&XorSealer(KEY), &case.blob)
        .err();
    assert!(
        matches!(
            error,
            Some(StorageError::ThresholdNotMet { have, need: 10 }) if have == reachable
        ),
        "only {reachable} shards stay reachable, got {error:?}"
    );
}

#[test]
fn repair_avoids_the_unreachable_node_instead_of_retrying_it() {
    let case = case(10, 4, 2000);
    let manifest = case.service.manifest(&case.blob).expect("m").expect("v");
    let lost = manifest.shards[2];
    case.store
        .inner()
        .lose(&lost.node, &manifest.key(lost.index))
        .expect("lose");
    case.store.take_down(lost.node);

    let plan = case
        .service
        .plan_repair(&case.blob)
        .expect("plan")
        .expect("degraded");
    assert!(!plan.is_empty(), "the lost shard must be rebuilt");
    for (placement, shard) in &plan.replacements {
        assert_ne!(
            placement.node, lost.node,
            "a node that is unreachable is not a repair target"
        );
        assert_eq!(shard.index, placement.index);
    }

    let updated = case.service.apply_repair(&plan).expect("apply repair");
    let target = plan.replacements[0].0;
    assert_eq!(updated.slot(target.index).expect("slot").node, target.node);

    assert_ne!(
        case.service
            .manifest(&case.blob)
            .expect("m")
            .expect("v")
            .slot(target.index)
            .expect("slot")
            .node,
        lost.node
    );
    assert!(
        case.service
            .plan_repair(&case.blob)
            .expect("plan")
            .is_none(),
        "repair restored redundancy on live nodes"
    );
    assert_eq!(
        case.service
            .retrieve_plaintext(&XorSealer(KEY), &case.blob)
            .expect("read")
            .expect("visible"),
        case.plaintext
    );
}

#[test]
fn a_repair_plan_for_a_superseded_generation_is_refused() {
    let case = case(10, 4, 2000);
    let manifest = case.service.manifest(&case.blob).expect("m").expect("v");
    let lost = manifest.shards[4];
    case.store
        .inner()
        .lose(&lost.node, &manifest.key(lost.index))
        .expect("lose");
    let stale = case
        .service
        .plan_repair(&case.blob)
        .expect("plan")
        .expect("degraded");

    let migration = case
        .service
        .plan_migration(&case.blob, policy(6, 3), 10)
        .expect("migration plan");
    migration.apply(case.store.as_ref()).expect("apply");
    case.service.apply_migration(&migration).expect("supersede");

    let error = case.service.apply_repair(&stale).err();
    assert!(
        matches!(error, Some(StorageError::StalePlan)),
        "a repair plan for the old generation must be refused, got {error:?}"
    );
}
