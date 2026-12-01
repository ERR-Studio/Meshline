// SPDX-License-Identifier: GPL-3.0-or-later
//! 一次提交正在写盘时，重复提交不许被报成格式错误。
//!
//! 客户端的单次往返预算很短：一次提交的回执慢过预算，同一个随机数的提交会被重发。如果第二条在
//! 第一条还在写盘时摸到空的拼装表，它就会答「格式错误」，客户端把一次**正在成功**的写入判成失败。
//! 收件端把整条提交路径放进这个对端的临界区之后，第二条只会排在后面等，等到之后查重命中。

mod common;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use common::chunks::{ask, chunk, commit, peer};
use common::identity::{Auth, Directory};
use meshline_core::{DeviceId, NodeId};
use meshline_storage::{
    InMemoryShardStore, PeerAuth, QuotaConfig, ShardDigest, ShardFrame, ShardKey, ShardService,
    ShardStore, StorageError, remote::frame::ChunkMeta,
};
use tokio::sync::{Semaphore, mpsc};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

/// 一个「写会停住，直到被放行」的仓库。
struct LatchStore {
    entered: mpsc::UnboundedSender<()>,
    release: Arc<Semaphore>,
    inner: InMemoryShardStore,
}

#[async_trait]
impl ShardStore for LatchStore {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        let _ = self.entered.send(());
        let _permit = self.release.acquire().await;
        self.inner.put(node, key, bytes).await
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        self.inner.get(node, key, expected, shard_bytes).await
    }
}

#[tokio::test]
async fn a_duplicate_commit_that_arrives_during_the_write_is_answered_as_stored() {
    tokio::time::timeout(BUDGET, async {
        let directory = Arc::new(Directory::default());
        let device = DeviceId::from_bytes([0xa1; DeviceId::LEN]);
        directory.add(peer(), device, 0x11);
        let auth: Arc<dyn PeerAuth> = Auth::new(peer(), device, 0x11, directory);

        let (entered, mut entered_rx) = mpsc::unbounded_channel();
        let release = Arc::new(Semaphore::new(0));
        let store = Arc::new(LatchStore {
            entered,
            release: Arc::clone(&release),
            inner: InMemoryShardStore::new(),
        });
        let service = Arc::new(ShardService::new(
            Arc::clone(&store) as Arc<dyn ShardStore>,
            Arc::clone(&auth),
            QuotaConfig::DEFAULT,
            true,
        ));

        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);
        let meta = ChunkMeta::new(0, 2, whole.len() as u32);
        let first_chunk = chunk(&auth, meta, &whole[..48], 1, digest);
        let second_chunk = chunk(&auth, ChunkMeta::new(1, 2, 96), &whole[48..], 2, digest);
        ask(&service, &first_chunk).await;
        ask(&service, &second_chunk).await;

        let first = {
            let service = Arc::clone(&service);
            let frame = commit(&auth, meta, digest, 0xf0);
            tokio::spawn(async move { service.handle(&peer(), &frame).await })
        };
        entered_rx
            .recv()
            .await
            .expect("the first commit is now inside the store");

        // 回执还没发出去，客户端已经重发了同一条提交。
        let second = {
            let service = Arc::clone(&service);
            let frame = commit(&auth, meta, digest, 0xf1);
            tokio::spawn(async move { service.handle(&peer(), &frame).await })
        };
        release.add_permits(1);

        for answer in [first.await.expect("join"), second.await.expect("join")] {
            match ShardFrame::decode(&answer.expect("answered")).expect("decode") {
                ShardFrame::Stored { .. } => {}
                other => panic!("a duplicate commit must be answered as stored, got {other:?}"),
            }
        }
        assert_eq!(store.inner_len(), 1, "stored once, answered twice");
    })
    .await
    .expect("bounded");
}

impl LatchStore {
    fn inner_len(&self) -> usize {
        self.inner.len().expect("len")
    }
}
