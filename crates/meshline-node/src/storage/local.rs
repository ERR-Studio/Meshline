// SPDX-License-Identifier: GPL-3.0-or-later
//! 本端分片仓库：配了数据目录就落盘，没有就退回进程内的表。
//!
//! 落盘的那一支是真实节点的形状：`durable` 在它上面才说得出真话。进程内那一支留给注入式的
//! 存储面（测试在一个进程里扮演「一个集群」），它自己就承认活不过重启。
//!
//! 两个故障注入入口（`lose` / `flip_byte`）在两支上都有对应实现：一支删表项，一支删/改文件，
//! 都是本地故障注入，不是远程擦除接口。

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_storage::{
    FileShardStore, Held, InMemoryShardStore, ShardDigest, ShardKey, ShardStore, StorageError,
};

use crate::error::NodeError;

/// 本端分片仓库。
pub enum LocalShards {
    /// 进程内的表：重启即失。
    Memory(InMemoryShardStore),
    /// 盘上：一个分片一个文件。
    Disk(Arc<FileShardStore>),
}

impl LocalShards {
    /// 打开（或新建）一个落盘的仓库。
    ///
    /// # Errors
    ///
    /// 目录建不起来或读不出来时返回错误；节点启动失败，而不是带着一个「看起来在存」的空壳跑。
    pub fn disk(root: PathBuf) -> Result<Arc<Self>, NodeError> {
        let store = FileShardStore::open(root).map_err(NodeError::Storage)?;
        Ok(Arc::new(Self::Disk(Arc::new(store))))
    }

    /// 一个进程内的仓库。
    #[must_use]
    pub fn memory() -> Arc<Self> {
        Arc::new(Self::Memory(InMemoryShardStore::new()))
    }

    /// 已存的分片数量。
    ///
    /// # Errors
    ///
    /// 内部锁被毒化或账本不可读时返回错误。
    pub fn len(&self) -> Result<usize, StorageError> {
        match self {
            Self::Memory(store) => store.len(),
            Self::Disk(store) => store.len(),
        }
    }

    /// 一片都没有。
    ///
    /// # Errors
    ///
    /// 同 [`Self::len`]。
    pub fn is_empty(&self) -> Result<bool, StorageError> {
        Ok(self.len()? == 0)
    }

    /// 让某个分片消失（本地故障注入）。
    ///
    /// # Errors
    ///
    /// 文件删不掉或账本不可读时返回错误。
    pub fn lose(&self, owner: &NodeId, key: &ShardKey) -> Result<bool, StorageError> {
        match self {
            Self::Memory(store) => store.lose(owner, key),
            Self::Disk(store) => store.lose(owner, key),
        }
    }

    /// 翻转某个分片的一个字节（本地故障注入）。
    ///
    /// # Errors
    ///
    /// 分片不存在或写不回去时返回错误。
    pub fn flip_byte(
        &self,
        owner: &NodeId,
        key: &ShardKey,
        offset: usize,
    ) -> Result<(), StorageError> {
        match self {
            Self::Memory(store) => store.flip_byte(owner, key, offset),
            Self::Disk(store) => store.flip_byte(owner, key, offset),
        }
    }
}

#[async_trait]
impl ShardStore for LocalShards {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        match self {
            Self::Memory(store) => store.put(node, key, bytes).await,
            Self::Disk(store) => store.put(node, key, bytes).await,
        }
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        match self {
            Self::Memory(store) => store.get(node, key, expected, shard_bytes).await,
            Self::Disk(store) => store.get(node, key, expected, shard_bytes).await,
        }
    }

    fn survives_power_loss(&self) -> bool {
        match self {
            Self::Memory(store) => store.survives_power_loss(),
            Self::Disk(store) => store.survives_power_loss(),
        }
    }

    fn held(&self, owner: &NodeId) -> Option<Held> {
        match self {
            Self::Memory(store) => store.held(owner),
            Self::Disk(store) => store.held(owner),
        }
    }

    fn holds_durably(&self, owner: &NodeId, key: &ShardKey) -> bool {
        match self {
            Self::Memory(store) => store.holds_durably(owner, key),
            Self::Disk(store) => store.holds_durably(owner, key),
        }
    }
}
