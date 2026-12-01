// SPDX-License-Identifier: GPL-3.0-or-later
//! 角色与落点：谁承接分片，谁只能把自己的分片送出去。

mod support;

use std::time::Duration;

use meshline_node::NodeError;
use meshline_storage::{ErasurePolicy, StorageError};
use support::Own;

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(60);

fn policy(data: u16, parity: u16) -> ErasurePolicy {
    ErasurePolicy::new(data, parity).expect("valid policy")
}

fn seal(plaintext: &[u8]) -> Vec<u8> {
    plaintext.iter().map(|byte| byte ^ 0xff).collect()
}

/// 清单里落在某个节点上的分片键。
fn keys_on(
    manifest: &meshline_storage::ObjectManifest,
    node: meshline_core::NodeId,
) -> Vec<meshline_storage::ShardKey> {
    let mut keys = Vec::new();
    for layout in &manifest.stripes {
        for slot in &layout.slots {
            if slot.node == node {
                keys.push(manifest.key(layout.index, slot.index));
            }
        }
    }
    keys
}

async fn stored(
    node: &meshline_node::Node,
    sealed: &[u8],
    blocks: ErasurePolicy,
) -> meshline_storage::ObjectManifest {
    node.store_ciphertext(sealed, blocks)
        .await
        .expect("the object is stored across the pair")
}

async fn read(node: &meshline_node::Node, blob: &meshline_core::BlobId) -> Vec<u8> {
    node.load_ciphertext(blob)
        .await
        .expect("the read succeeds")
        .expect("the object is visible")
        .as_bytes()
        .to_vec()
}

#[tokio::test]
async fn only_a_node_configured_for_storage_serves_other_peers_shards() {
    tokio::time::timeout(BUDGET, async {
        let pair = Own::start().await;
        assert!(
            !pair.a.storage().serves_shards(),
            "a default client keeps its storage role off (C-ROLE-3)"
        );
        assert!(
            pair.b().storage().serves_shards(),
            "the storage-role node accepts shards"
        );

        // 客户端仍然能把自己的分片送出去：角色只决定「接不接别人的」。
        let sealed = seal(b"a client still stores its own shards");
        let manifest = stored(&pair.a, &sealed, policy(2, 2)).await;
        assert!(!keys_on(&manifest, pair.b().node_id()).is_empty());
        assert_eq!(read(&pair.a, &manifest.blob).await, sealed);
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_contact_that_does_not_serve_shards_is_not_a_placement_target() {
    tokio::time::timeout(BUDGET, async {
        // 两个都是客户端：谁都不收分片。写入必须当场说清楚「没有可放的落点」，而不是先把分片
        // 发给一个不收的节点、等它超时再判成不可达。
        let pair = Own::start_clients().await;
        let sealed = seal(b"nowhere to put this");
        let started = std::time::Instant::now();
        match pair.a.store_ciphertext(&sealed, policy(2, 2)).await {
            Err(NodeError::Storage(
                StorageError::Placement { .. } | StorageError::NotEnoughNodes { .. },
            )) => {}
            other => panic!("expected a placement refusal, got {other:?}"),
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "the refusal must not wait on a peer that never accepts shards"
        );
        assert_eq!(
            pair.b().storage().shards().len().expect("len"),
            0,
            "nothing was pushed to a node that does not serve"
        );
    })
    .await
    .expect("bounded");
}
