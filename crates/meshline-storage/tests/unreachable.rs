//! 节点不可达与修复落点迁移：缺一个节点不该毁掉一次读取，搬走的副本必须记进清单。

mod common;

use std::sync::Arc;

use common::flaky::UnreachableNodes;
use common::{XorSealer, nodes, payload, policy};
use meshline_core::BlobId;
use meshline_storage::{CountingBlobIds, ReedSolomon, ShardKey, StorageError, StorageService};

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
        Arc::new(ReedSolomon::new()),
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

impl Case {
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

    fn node_of(&self, stripe: u16, index: u16) -> meshline_core::NodeId {
        self.service
            .manifest(&self.blob)
            .expect("manifest")
            .expect("visible")
            .stripe(stripe)
            .expect("stripe")
            .slot(index)
            .expect("slot")
            .node
    }
}

#[test]
fn an_unreachable_node_does_not_break_a_read_that_has_enough_shards() {
    let case = case(10, 4, 4096);
    case.store.take_down(case.node_of(0, 0));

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
    let down: Vec<_> = case
        .slots()
        .into_iter()
        .take(5)
        .map(|(node, _)| node)
        .collect();
    for node in &down {
        case.store.take_down(*node);
    }
    let reachable = case
        .slots()
        .into_iter()
        .filter(|(node, _)| !down.contains(node))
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
    let lost = manifest.stripes[0].slots[2];
    case.store
        .inner()
        .lose(&lost.node, &manifest.key(0, lost.index))
        .expect("lose");
    case.store.take_down(lost.node);

    let plan = case
        .service
        .plan_repair(&case.blob)
        .expect("plan")
        .expect("degraded");
    assert!(!plan.is_empty(), "the lost shard must be rebuilt");
    for (target, shard) in &plan.replacements {
        assert_ne!(
            target.node, lost.node,
            "a node that is unreachable is not a repair target"
        );
        assert_eq!((target.stripe, target.index), (0, shard.index));
    }

    let updated = case.service.apply_repair(&plan).expect("apply repair");
    let target = plan.replacements[0].0;
    let relocated = updated
        .stripe(target.stripe)
        .expect("stripe")
        .slot(target.index)
        .expect("slot")
        .node;
    assert_ne!(relocated, lost.node);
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
    let lost = manifest.stripes[0].slots[4];
    case.store
        .inner()
        .lose(&lost.node, &manifest.key(0, lost.index))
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
