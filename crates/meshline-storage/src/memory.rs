// SPDX-License-Identifier: GPL-3.0-or-later
//! 进程内分片仓库：测试双，也是「本端自己那一份分片」在没有盘时的落点。
//!
//! 它**不**活过重启，所以 [`ShardStore::survives_power_loss`] 回答假，`durable` 也就永远为假。
//! 真实节点用 [`crate::disk::FileShardStore`]，这里的两个故障注入入口（`lose` / `flip_byte`）
//! 在那边有对应的盘上版本。

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use meshline_core::NodeId;

use crate::{
    StorageError,
    shard::ShardDigest,
    store::{Held, ShardKey, ShardStore},
};

type StoredKey = (NodeId, ShardKey);

/// 内存实现：测试双，也是「本端自己那一份分片」的落点。
#[derive(Default)]
pub struct InMemoryShardStore {
    shards: Mutex<BTreeMap<StoredKey, Vec<u8>>>,
}

impl InMemoryShardStore {
    /// 新建一个空的分片仓库。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 模拟一个节点丢失或损坏了某个分片。这是本地故障注入，不是远程擦除接口。
    ///
    /// # Errors
    ///
    /// 内部锁被毒化时返回错误。
    pub fn lose(&self, node: &NodeId, key: &ShardKey) -> Result<bool, StorageError> {
        self.with(|shards| shards.remove(&(*node, *key)).is_some())
    }

    /// 翻转某个分片的一个字节，模拟线上或落盘损坏。
    ///
    /// # Errors
    ///
    /// 分片不存在或内部锁被毒化时返回错误。
    pub fn flip_byte(
        &self,
        node: &NodeId,
        key: &ShardKey,
        offset: usize,
    ) -> Result<(), StorageError> {
        self.with(|shards| {
            let bytes = shards.get_mut(&(*node, *key)).ok_or(StorageError::Store {
                reason: "shard is not present on that node",
            })?;
            if bytes.is_empty() {
                return Err(StorageError::Store {
                    reason: "shard is empty",
                });
            }
            let slot = offset % bytes.len();
            bytes[slot] ^= 0x01;
            Ok(())
        })?
    }

    /// 已存的分片数量。
    ///
    /// # Errors
    ///
    /// 内部锁被毒化时返回错误。
    pub fn len(&self) -> Result<usize, StorageError> {
        self.with(|shards| shards.len())
    }

    /// 是否一片都没有。
    ///
    /// # Errors
    ///
    /// 内部锁被毒化时返回错误。
    pub fn is_empty(&self) -> Result<bool, StorageError> {
        self.with(|shards| shards.len() == 0)
    }

    fn with<R>(
        &self,
        act: impl FnOnce(&mut BTreeMap<StoredKey, Vec<u8>>) -> R,
    ) -> Result<R, StorageError> {
        let mut guard = self.shards.lock().map_err(|_| StorageError::Internal {
            reason: "the shard store lock is poisoned",
        })?;
        Ok(act(&mut guard))
    }
}

#[async_trait]
impl ShardStore for InMemoryShardStore {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        self.with(|shards| {
            shards.insert((*node, *key), bytes.to_vec());
        })
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        _shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let found = self.with(|shards| shards.get(&(*node, *key)).cloned())?;
        match found {
            Some(bytes) if expected.matches(&bytes) => Ok(Some(bytes)),
            Some(_) => Err(StorageError::DigestMismatch { index: key.index }),
            None => Ok(None),
        }
    }

    fn held(&self, owner: &NodeId) -> Option<Held> {
        let sizes = self
            .with(|shards| {
                shards
                    .iter()
                    .filter(|((node, _), _)| node == owner)
                    .map(|(_, bytes)| bytes.len())
                    .collect::<Vec<_>>()
            })
            .ok()?;
        Some(Held {
            bytes: sizes.iter().map(|size| *size as u64).sum(),
            shards: u32::try_from(sizes.len()).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshline_core::BlobId;

    #[test]
    fn an_in_memory_store_does_not_survive_a_restart() {
        let store = InMemoryShardStore::new();
        assert!(
            !store.survives_power_loss(),
            "a table in memory is gone with the process; nothing may claim otherwise"
        );
    }

    #[tokio::test]
    async fn an_in_memory_store_never_claims_durability() {
        let store = InMemoryShardStore::new();
        let node = NodeId::from_bytes([1; NodeId::LEN]);
        let key = ShardKey::new(BlobId::from_bytes([2; BlobId::LEN]), 0, 0, 0);
        store.put(&node, &key, b"shard").await.expect("put");
        assert!(!store.holds_durably(&node, &key), "memory is not a disk");
    }

    #[tokio::test]
    async fn held_counts_only_the_owners_shards() {
        let store = InMemoryShardStore::new();
        let owner = NodeId::from_bytes([1; NodeId::LEN]);
        let other = NodeId::from_bytes([2; NodeId::LEN]);
        let key = ShardKey::new(BlobId::from_bytes([2; BlobId::LEN]), 0, 0, 0);
        store.put(&owner, &key, b"12345").await.expect("put");
        store.put(&other, &key, b"123").await.expect("put");
        assert_eq!(
            store.held(&owner),
            Some(Held {
                bytes: 5,
                shards: 1
            })
        );
    }
}
