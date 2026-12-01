// SPDX-License-Identifier: GPL-3.0-or-later
//! 账本写入的两条不变量：写的顺序在盘上和内存里一致，写不成时内存退回原样。
//!
//! 前一条是「重启之后看到的是最新状态」的全部依据：两次改写如果能在盘上换位，后写的那份被先写的
//! 覆盖，重启之后看到的是回退——软删除回来、世代被重发。后一条保证调用方拿到错误时，账本不会已经
//! 记住了那次改动（那是「成功了却报错」的反面，一样坏）。

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::Scratch;
use meshline_core::{BlobId, NodeId};
use meshline_incentive::{
    ChainClient, ChainReceipt, ContributionEvent, IncentiveError, TombstoneTarget,
};
use meshline_storage::{
    Ciphertext, ContentBlobIds, ErasurePolicy, FileManifests, FileShardStore, FixedPeers,
    NodeCapacity, ReedSolomon, ShardStore, StorageService,
};

const BUDGET: Duration = Duration::from_secs(30);

struct Chain;

impl ChainClient for Chain {
    fn submit_contribution(
        &self,
        _event: &ContributionEvent,
    ) -> Result<ChainReceipt, IncentiveError> {
        Ok(ChainReceipt { height: 1 })
    }

    fn record_tombstone(&self, _target: TombstoneTarget) -> Result<ChainReceipt, IncentiveError> {
        Ok(ChainReceipt { height: 7 })
    }
}

fn node(index: u8) -> NodeId {
    NodeId::from_bytes([index; NodeId::LEN])
}

/// 用同一个目录装配一套「服务 + 仓库」。
fn build(root: &std::path::Path) -> StorageService {
    let shards = root.join("shards");
    let store = Arc::new(FileShardStore::open(&shards).expect("open the shard directory"));
    let files = Arc::new(
        FileManifests::open(FileManifests::beside(&shards)).expect("open the manifest directory"),
    );
    let peers = FixedPeers::new(vec![
        NodeCapacity::unlimited(node(1)),
        NodeCapacity::unlimited(node(2)),
    ]);
    StorageService::with_peers(
        Arc::new(ReedSolomon::new()),
        Arc::clone(&store) as Arc<dyn ShardStore>,
        Arc::new(ContentBlobIds::new()),
        Arc::new(peers),
        11,
    )
    .with_persisted_manifests(files)
}

#[cfg(unix)]
fn set_writable(path: &std::path::Path, writable: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if writable { 0o755 } else { 0o555 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

#[tokio::test]
async fn a_failed_persist_leaves_the_ledger_as_it_was() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("ledger-rollback");
        // 只有 Unix 分支会用到它：Windows 上没有可以把目录变成不可写的干净办法，那一段整块被
        // `#[cfg(unix)]` 挡住（见下方注释与 `set_writable`）。
        #[cfg(unix)]
        let manifests = scratch.path().join("shards").join("manifests");
        let service = build(scratch.path());
        let manifest = service
            .store_ciphertext(
                &Ciphertext::from_sealed_bytes(common::payload(32 * 1024)),
                ErasurePolicy::new(2, 2).expect("valid policy"),
            )
            .await
            .expect("stored");

        #[cfg(unix)]
        {
            set_writable(&manifests, false);
            let refused = service.soft_delete(&manifest.blob, 1_000, &Chain);
            set_writable(&manifests, true);
            assert!(
                refused.is_err(),
                "an unwritable directory must fail the write"
            );
            assert!(
                service
                    .manifest(&manifest.blob)
                    .expect("the ledger still answers")
                    .is_some(),
                "the caller saw an error, so the object must still be visible"
            );
        }

        // 目录恢复可写之后同样的操作成功，而且这条删除活得过重启。
        service
            .soft_delete(&manifest.blob, 1_000, &Chain)
            .expect("the tombstone is written");
        assert!(
            service
                .manifest(&manifest.blob)
                .expect("the ledger answers")
                .is_none(),
            "hidden locally"
        );
        drop(service);

        let reopened = build(scratch.path());
        assert!(
            reopened
                .manifest(&manifest.blob)
                .expect("the ledger answers")
                .is_none(),
            "the tombstone is on disk, not only in memory"
        );
        assert_eq!(
            reopened
                .record(&BlobId::from_bytes([0x01; BlobId::LEN]))
                .expect("an absent object is not an error"),
            None,
            "and nothing else got invented"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn concurrent_writes_land_on_disk_in_the_same_order_as_memory() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("ledger-order");
        let manifests = FileManifests::beside(&scratch.path().join("shards"));
        let service = Arc::new(build(scratch.path()));
        let blob = service
            .store_ciphertext(
                &Ciphertext::from_sealed_bytes(common::payload(16 * 1024)),
                ErasurePolicy::new(2, 2).expect("valid policy"),
            )
            .await
            .expect("stored")
            .blob;

        // 三十二次并发软删除，时间戳各不相同：内存里留哪一个是竞速的结果，盘上必须留同一个。
        let mut handles = Vec::new();
        for stamp in 1_u64..=32 {
            let service = Arc::clone(&service);
            handles.push(std::thread::spawn(move || {
                service
                    .soft_delete(&blob, stamp, &Chain)
                    .expect("the chain accepts it")
            }));
        }
        for handle in handles {
            handle.join().expect("no writer panicked");
        }

        let in_memory = service
            .record(&blob)
            .expect("the ledger answers")
            .expect("the object is there");
        let on_disk = FileManifests::open(manifests)
            .expect("reopen the manifest directory")
            .load(&blob)
            .expect("the record reads back")
            .expect("the record is on disk");
        assert_eq!(
            on_disk, in_memory,
            "the last write in memory must be the last write on disk"
        );
        assert_eq!(
            on_disk.deleted.expect("a tombstone").at_ms,
            in_memory.deleted.expect("a tombstone").at_ms,
            "and the tombstone on disk is not an older one"
        );
    })
    .await
    .expect("bounded");
}
