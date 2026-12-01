// SPDX-License-Identifier: GPL-3.0-or-later
//! 盘上分片：写得进去、重启之后还在、崩在半路的东西既不会被当成分片也不会进账。
//!
//! 每条测试都有显式超时预算；盘上操作是真的文件系统调用，跑不完就是失败而不是挂住。

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::Scratch;
use meshline_core::{BlobId, NodeId};
use meshline_storage::{FileShardStore, Held, ShardDigest, ShardKey, ShardStore};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x51; BlobId::LEN]), 0, 0, index)
}

fn owner() -> NodeId {
    NodeId::from_bytes([0x77; NodeId::LEN])
}

fn body(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| ((index.wrapping_mul(17) ^ 0x3c) as u8) | 0x01)
        .collect()
}

async fn write(root: &Path, index: u16, bytes: &[u8]) {
    let store = FileShardStore::open(root).expect("open");
    store
        .put(&owner(), &key(index), bytes)
        .await
        .expect("the shard lands on disk");
    assert_eq!(
        store.survives_power_loss(),
        cfg!(unix),
        "Unix flushes the directory entry; Windows has no supported equivalent and signs false"
    );
    assert!(store.len().expect("len") >= 1);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn name(index: u16) -> String {
    format!("{:08x}{:04x}{:04x}.shard", 0, 0, index)
}

#[tokio::test]
async fn a_shard_on_disk_reads_back_byte_identically_after_the_store_is_dropped() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("restart");
        let bytes = body(96 * 1024);
        let digest = ShardDigest::of(&bytes);
        write(scratch.path(), 3, &bytes).await;
        // 上面那个仓库已经在这里被丢掉：下面的 `open` 是同一个目录、另一个进程的形状。
        let reopened = FileShardStore::open(scratch.path()).expect("reopen");
        let back = reopened
            .get(&owner(), &key(3), digest, bytes.len())
            .await
            .expect("the shard reads back");
        assert_eq!(back.as_deref(), Some(&bytes[..]), "byte for byte");
        assert_eq!(
            reopened.holds_durably(&owner(), &key(3)),
            cfg!(unix),
            "the shard is held either way; only Unix can also call it power-loss durable"
        );
        assert_eq!(
            reopened.held(&owner()).expect("held"),
            Held {
                bytes: bytes.len() as u64,
                shards: 1
            },
            "the accounting was rebuilt from the files themselves"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_half_written_file_is_never_served_and_never_counted() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("crash");
        let bytes = body(4096);
        write(scratch.path(), 0, &bytes).await;

        // 崩溃的两种残留：临时名下的半截字节，与最终名下被截断的字节。
        let blob_dir = scratch
            .path()
            .join(hex(owner().as_bytes()))
            .join(hex(key(0).blob.as_bytes()));
        let temp = blob_dir.join(format!(".{}.0.tmp", std::process::id()));
        std::fs::write(&temp, &bytes[..100]).expect("leave a half-written temp file");
        std::fs::write(blob_dir.join(name(1)), &bytes[..10]).expect("truncate a published shard");

        let store = FileShardStore::open(scratch.path()).expect("open over the wreckage");

        // 临时文件不在了（打开时被清掉），也从来没有被当成一片。
        assert!(!temp.exists(), "the stale temporary file was swept");
        assert_eq!(
            store.held(&owner()).expect("held"),
            Held {
                bytes: 10 + bytes.len() as u64,
                shards: 2
            },
            "only files at published names count: the truncated shard and the intact one"
        );

        match store
            .get(&owner(), &key(1), ShardDigest::of(&bytes), bytes.len())
            .await
        {
            Err(meshline_storage::StorageError::DigestMismatch { index: 1 }) => {}
            other => panic!("a truncated shard must not be served, got {other:?}"),
        }
        assert!(
            store
                .get(&owner(), &key(9), ShardDigest::of(b"nothing"), 0)
                .await
                .expect("an absent shard is not an error")
                .is_none()
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_different_shard_at_the_same_key_is_refused_instead_of_overwritten() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("conflict");
        write(scratch.path(), 2, b"the first bytes").await;
        let store = FileShardStore::open(scratch.path()).expect("open");
        assert!(
            store
                .put(&owner(), &key(2), b"different bytes")
                .await
                .is_err(),
            "nobody silently replaces somebody else's shard"
        );
        // 同样的字节再来一次是幂等的，账也不会因此涨。
        store
            .put(&owner(), &key(2), b"the first bytes")
            .await
            .expect("an identical re-put is idempotent");
        assert_eq!(
            store.held(&owner()).expect("held"),
            Held {
                bytes: 15,
                shards: 1
            }
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn two_conflicting_puts_for_the_same_key_leave_exactly_one_winner() {
    tokio::time::timeout(BUDGET, async {
        let scratch = Scratch::new("race");
        let store = Arc::new(FileShardStore::open(scratch.path()).expect("open"));
        let bodies = (1..=4_u8).map(|seed| vec![seed; 4096]).collect::<Vec<_>>();
        let mut tasks = Vec::new();
        for body in bodies.clone() {
            let store = Arc::clone(&store);
            tasks.push(tokio::spawn(async move {
                store.put(&owner(), &key(7), &body).await
            }));
        }
        let mut winners = Vec::new();
        for (index, task) in tasks.into_iter().enumerate() {
            if task.await.expect("join").is_ok() {
                winners.push(index);
            }
        }
        assert_eq!(
            winners.len(),
            1,
            "exactly one put publishes; the others are refused instead of overwriting it"
        );
        let stored = store
            .get(
                &owner(),
                &key(7),
                ShardDigest::of(&bodies[winners[0]]),
                bodies[winners[0]].len(),
            )
            .await
            .expect("read back")
            .expect("present");
        assert_eq!(
            stored, bodies[winners[0]],
            "the bytes on disk are the ones that were acknowledged"
        );
    })
    .await
    .expect("bounded");
}
