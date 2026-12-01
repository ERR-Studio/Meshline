// SPDX-License-Identifier: GPL-3.0-or-later
//! 清单也活过一次重启：对象重新起一个服务实例之后还找得到自己的分片，且不需要重传任何一片。
//!
//! 分片在盘上只是前提；第二个前提是「这个标识对应哪一份清单」。这条测试把服务整个丢掉、用同一个
//! 目录重建，然后按标识取回整份密文——取回只读不写，所以没有任何一片被重传。

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::Scratch;
use meshline_core::{BlobId, NodeId};
use meshline_storage::{
    Ciphertext, ContentBlobIds, ErasurePolicy, FileManifests, FileShardStore, FixedPeers,
    InMemoryShardStore, NodeCapacity, ReedSolomon, ShardStore, StorageService,
};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

fn policy(data: u16, parity: u16) -> ErasurePolicy {
    ErasurePolicy::new(data, parity).expect("valid policy")
}

fn node(index: u8) -> NodeId {
    NodeId::from_bytes([index; NodeId::LEN])
}

/// 用同一个目录重建一套「服务 + 仓库」。
fn service(root: &std::path::Path) -> (StorageService, Arc<FileShardStore>) {
    let shards = root.join("shards");
    let store = Arc::new(FileShardStore::open(&shards).expect("open the shard directory"));
    let files = Arc::new(
        FileManifests::open(FileManifests::beside(&shards)).expect("open the manifest directory"),
    );
    let peers = FixedPeers::new(vec![
        NodeCapacity::unlimited(node(1)),
        NodeCapacity::unlimited(node(2)),
    ]);
    let service = StorageService::with_peers(
        Arc::new(ReedSolomon::new()),
        Arc::clone(&store) as Arc<dyn ShardStore>,
        Arc::new(ContentBlobIds::new()),
        Arc::new(peers),
        7,
    )
    .with_persisted_manifests(files);
    (service, store)
}

#[tokio::test]
async fn an_object_is_readable_after_the_service_is_rebuilt_from_the_same_directory() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("manifest");
        let sealed = common::payload(80 * 1024);

        let (first, _store) = service(scratch.path());
        let manifest = first
            .store_ciphertext(&Ciphertext::from_sealed_bytes(sealed.clone()), policy(2, 2))
            .await
            .expect("the object is stored");
        assert_eq!(first.len().expect("len"), 1, "the ledger remembers it");
        // 清单进了 `manifests/`，和分片在同一个仓库根下。
        let files = std::fs::read_dir(scratch.path().join("shards").join("manifests"))
            .expect("the manifest directory exists")
            .count();
        assert_eq!(files, 1, "one record per object");
        drop(first);

        // 新实例：内存里的账本是空的，一切只能从盘上来。
        let (second, store) = service(scratch.path());
        assert_eq!(second.len().expect("len"), 1, "counted from the files");
        let restored = second
            .manifest(&manifest.blob)
            .expect("the manifest reads back")
            .expect("the object is known again");
        assert_eq!(restored, manifest, "the same manifest, byte for byte");
        let back = second
            .retrieve_ciphertext(&manifest.blob)
            .await
            .expect("the object comes back")
            .expect("it is there");
        assert_eq!(back.as_bytes(), &sealed[..], "reassembled byte for byte");
        assert_eq!(
            store.len().expect("len"),
            manifest.policy.total_shards() as usize,
            "retrieval read the stored shards; it did not write any back"
        );
        assert!(!InMemoryShardStore::new().survives_power_loss());
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn an_unknown_object_is_not_a_manifest_failure() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("manifest-missing");
        let (service, _store) = service(scratch.path());
        assert!(
            service
                .manifest(&BlobId::from_bytes([0x5b; BlobId::LEN]))
                .expect("an absent record is not an error")
                .is_none()
        );
    })
    .await
    .expect("bounded");
}
