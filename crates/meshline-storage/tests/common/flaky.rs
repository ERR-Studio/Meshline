// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个会把指定节点当作不可达的存储替身。

use std::collections::BTreeSet;
use std::sync::Mutex;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_storage::{InMemoryShardStore, ShardDigest, ShardKey, ShardStore, StorageError};

/// 包住内存仓库，让被标记的节点在 `put`/`get` 上一律报错，模拟节点失联或链路断开。
#[derive(Default)]
pub struct UnreachableNodes {
    inner: InMemoryShardStore,
    down: Mutex<BTreeSet<NodeId>>,
}

impl UnreachableNodes {
    /// 新建一个没有任何节点失联的仓库。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 让某个节点从这一刻起不可达。
    pub fn take_down(&self, node: NodeId) {
        self.down.lock().expect("down set").insert(node);
    }

    /// 让某个节点恢复。
    pub fn bring_up(&self, node: NodeId) {
        self.down.lock().expect("down set").remove(&node);
    }

    fn is_down(&self, node: &NodeId) -> bool {
        self.down.lock().expect("down set").contains(node)
    }

    /// 转发给内部仓库，供测试直接注入损坏或丢片。
    #[must_use]
    pub fn inner(&self) -> &InMemoryShardStore {
        &self.inner
    }
}

#[async_trait]
impl ShardStore for UnreachableNodes {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        if self.is_down(node) {
            return Err(StorageError::Store {
                reason: "node is unreachable",
            });
        }
        self.inner.put(node, key, bytes).await
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        if self.is_down(node) {
            return Err(StorageError::Store {
                reason: "node is unreachable",
            });
        }
        self.inner.get(node, key, expected, shard_bytes).await
    }
}
