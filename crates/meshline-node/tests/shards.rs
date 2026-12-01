//! 跨节点分片：两个各自装配真分片后端的节点，在 127.0.0.1 上用真 TCP 与真 Noise 互连。
//!
//! 每条测试都有显式超时预算：任何一处等一下去都必须在预算内收场。

mod support;

use std::time::Duration;

use meshline_core::{BlobId, NodeId};
use meshline_node::{Node, NodeError};
use meshline_storage::{ErasurePolicy, ObjectManifest, ShardKey, StorageError};
use support::Own;

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(60);

fn policy(data: u16, parity: u16) -> ErasurePolicy {
    ErasurePolicy::new(data, parity).expect("valid policy")
}

/// 一段「明文」与它的替身密文（逐字节异或：这里只验证接线，真加密归 `meshline-crypto`）。
fn seal(plaintext: &[u8]) -> Vec<u8> {
    plaintext.iter().map(|byte| byte ^ 0xff).collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// 清单里落在某个节点上的分片键。
fn keys_on(manifest: &ObjectManifest, node: NodeId) -> Vec<ShardKey> {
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

async fn stored(node: &Node, sealed: &[u8], blocks: ErasurePolicy) -> ObjectManifest {
    node.store_ciphertext(sealed, blocks)
        .await
        .expect("the object is stored across the pair")
}

async fn read(node: &Node, blob: &BlobId) -> Vec<u8> {
    node.load_ciphertext(blob)
        .await
        .expect("the read succeeds")
        .expect("the object is visible")
        .as_bytes()
        .to_vec()
}

#[tokio::test]
async fn a_writes_an_object_whose_shards_land_on_b_and_reads_it_back() {
    tokio::time::timeout(BUDGET, async {
        let pair = Own::start().await;
        let (a, b) = (pair.a.node_id(), pair.b().node_id());
        let plaintext = b"the shard that must not carry plaintext across the wire".to_vec();
        let sealed = seal(&plaintext);
        assert!(
            !contains(&sealed, &plaintext),
            "the stand-in really hides it"
        );

        let manifest = stored(&pair.a, &sealed, policy(2, 2)).await;
        let on_b = keys_on(&manifest, b);
        let on_a = keys_on(&manifest, a);
        assert!(!on_b.is_empty(), "A's manifest records B's node id");
        assert!(!on_a.is_empty(), "A keeps its own share too");
        assert_eq!(on_b.len() + on_a.len(), 4, "2+2 shards in total");

        assert_eq!(pair.b().storage().shards().len().expect("len"), on_b.len());
        assert_eq!(pair.a.storage().shards().len().expect("len"), on_a.len());
        // 分布是真的，但持久还不是：分片落在两个进程的内存表里，重启就没了。协议里没有对端的
        // 持久性声明，所以只要有一片在别处，`durable` 就必须说假话。
        assert!(
            !pair.a.storage().is_durable(),
            "a peer's in-process table is not a store that survives a restart"
        );
        let counts = pair.a.storage().counts().expect("A has a remote leg");
        assert!(counts.puts >= 1, "the write did reach the peer");

        assert_eq!(read(&pair.a, &manifest.blob).await, sealed);

        let wire: Vec<Vec<u8>> = pair
            .a
            .observations()
            .into_iter()
            .map(|observation| observation.bytes)
            .collect();
        for frame in &wire {
            assert!(!contains(frame, &plaintext), "plaintext crossed the wire");
        }
        assert!(
            wire.iter().any(|frame| frame.len() > 4096),
            "whole shards travelled, not a bare pointer"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_read_survives_a_lost_peer_and_fails_closed_at_the_threshold() {
    tokio::time::timeout(BUDGET, async {
        let mut pair = Own::start().await;
        let a = pair.a.node_id();
        let sealed = seal(b"tolerate one node loss, not two");
        let manifest = stored(&pair.a, &sealed, policy(2, 2)).await;

        // B 彻底下线：服务循环、通道与连接一起消失。
        pair.stop_b().await;

        assert_eq!(
            read(&pair.a, &manifest.blob).await,
            sealed,
            "k healthy local shards are enough"
        );

        // 再把 A 自己那份也丢掉：剩下的分片少于门槛，读取必须失败关闭并报出可用片数。
        for key in keys_on(&manifest, a) {
            assert!(pair.a.storage().shards().lose(&a, &key).expect("lose"));
        }
        match pair.a.load_ciphertext(&manifest.blob).await {
            Err(NodeError::Storage(StorageError::ThresholdNotMet { have, need })) => {
                assert!(have < need, "have {have}, need {need}");
            }
            other => panic!("expected a threshold failure, got {other:?}"),
        }
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_corrupted_shard_from_a_peer_is_rejected_as_a_digest_mismatch() {
    tokio::time::timeout(BUDGET, async {
        let pair = Own::start().await;
        let b = pair.b().node_id();
        let sealed = seal(b"a single bit decides whether this is trusted");
        let manifest = stored(&pair.a, &sealed, policy(2, 2)).await;

        let key = *keys_on(&manifest, b).first().expect("B holds a shard");
        // B 把 A 送来的分片记在**A** 名下：名字空间跟着所有者走，不跟落点走。
        let owner = pair.a.node_id();
        pair.b()
            .storage()
            .shards()
            .flip_byte(&owner, &key, 7)
            .expect("corrupt B's copy");

        match pair.a.load_ciphertext(&manifest.blob).await {
            Err(NodeError::Storage(StorageError::DigestMismatch { .. })) => {}
            other => panic!("a corrupted shard must be named, got {other:?}"),
        }
        let counts = pair.a.storage().counts().expect("A has a remote leg");
        assert!(counts.corrupt >= 1, "the mismatch is counted");
        assert_eq!(counts.retries, 0, "a digest mismatch is never retried");
    })
    .await
    .expect("bounded");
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
