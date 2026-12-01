// SPDX-License-Identifier: GPL-3.0-or-later
//! 修复：缺片可重建，缺到门槛以下就不可恢复。

mod common;

use std::sync::Arc;

use common::done;
use common::harness::Harness;
use common::{XorSealer, flaky::UnreachableNodes, nodes, payload, policy};
use meshline_storage::{CountingBlobIds, ReedSolomon, StorageError, StorageService};

#[test]
fn a_healthy_object_needs_no_repair() {
    let case = done(Harness::store_object(10, 4, 2048));
    assert!(
        done(case.service.plan_repair(&case.blob))
            .expect("plan")
            .is_none()
    );
}

#[test]
fn repair_rebuilds_exactly_the_lost_shards() {
    let case = done(Harness::store_object(10, 4, 5000));
    case.lose(3);

    let plan = done(case.service.plan_repair(&case.blob))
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

    done(plan.apply(case.store.as_ref())).expect("apply");
    assert!(
        done(case.service.plan_repair(&case.blob))
            .expect("plan")
            .is_none(),
        "after repair the object is whole again"
    );
    assert_eq!(
        done(case.read()).expect("read").expect("visible"),
        case.plaintext
    );
}

#[test]
fn repair_never_needs_a_key() {
    let case = done(Harness::store_object(6, 3, 1200));
    case.lose(2);
    let plan = done(case.service.plan_repair(&case.blob))
        .expect("plan")
        .expect("degraded");
    done(plan.apply(case.store.as_ref())).expect("apply");
    assert_eq!(
        done(case.read()).expect("read").expect("visible"),
        case.plaintext
    );
}

#[test]
fn repair_below_the_threshold_is_refused() {
    let case = done(Harness::store_object(10, 4, 3000));
    case.lose(5);
    let error = done(case.service.plan_repair(&case.blob)).err();
    assert!(
        matches!(
            error,
            Some(StorageError::ThresholdNotMet { have: 9, need: 10 })
        ),
        "below the threshold the object is unrecoverable, got {error:?}"
    );
}

#[test]
fn repair_rebuilds_in_place_so_the_read_path_can_see_it() {
    // 清单不可变，取样只认清单记的落点。修复就地把分片放回原节点，读路径才看得见——这也是
    // 为什么 repair 不需要整条条带的分布计划。
    let store = Arc::new(UnreachableNodes::new());
    let service = StorageService::new(
        Arc::new(ReedSolomon::new()),
        store.clone(),
        Arc::new(CountingBlobIds::new()),
        nodes(9),
        13,
    );
    let plaintext = payload(1200);
    let manifest =
        done(service.store_plaintext(&XorSealer(0x5a), &plaintext, policy(4, 3))).expect("store");

    let slot = manifest.stripes[0].slots[0];
    store
        .inner()
        .lose(&slot.node, &manifest.key(0, slot.index))
        .expect("lose");

    let plan = done(service.plan_repair(&manifest.blob))
        .expect("plan")
        .expect("one lost shard is repairable");
    assert_eq!(plan.replacements.len(), 1);
    assert_eq!(
        plan.replacements[0].0.node, slot.node,
        "repair puts it back"
    );

    done(plan.apply(store.as_ref())).expect("apply");
    assert!(
        done(service.plan_repair(&manifest.blob))
            .expect("plan")
            .is_none(),
        "the repaired shard is visible to sampling again"
    );
    assert_eq!(
        done(service.retrieve_plaintext(&XorSealer(0x5a), &manifest.blob))
            .expect("read")
            .expect("visible"),
        plaintext
    );
}

#[test]
fn a_thin_spare_set_still_repairs() {
    // 9 个节点、4+3：7 片占掉 7 个节点，只剩 2 个空节点。一片的落点失联后要补的是「某一片」，
    // 不是重排整条条带——按整条条带的节点数下限来要求，这个对象就永远修不好。
    let store = Arc::new(UnreachableNodes::new());
    let service = StorageService::new(
        Arc::new(ReedSolomon::new()),
        store.clone(),
        Arc::new(CountingBlobIds::new()),
        nodes(9),
        13,
    );
    let plaintext = payload(1200);
    let manifest =
        done(service.store_plaintext(&XorSealer(0x5a), &plaintext, policy(4, 3))).expect("store");

    let victim = manifest.stripes[0].slots[0].node;
    store.take_down(victim);

    let plan = done(service.plan_repair(&manifest.blob))
        .expect("plan")
        .expect("one lost shard is repairable with two spare nodes");
    assert_eq!(plan.replacements.len(), 1);
    assert_ne!(
        plan.replacements[0].0.node, victim,
        "never repair onto the node that just failed"
    );

    done(service.apply_repair(&plan)).expect("apply");
    assert!(
        done(service.plan_repair(&manifest.blob))
            .expect("plan")
            .is_none(),
        "the relocated shard is recorded, so the object is whole again"
    );
    assert_eq!(
        done(service.retrieve_plaintext(&XorSealer(0x5a), &manifest.blob))
            .expect("read")
            .expect("visible"),
        plaintext
    );
}
