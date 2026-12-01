//! 分片到存储节点的搬运接缝。
//!
//! 这是 P2/P3 真实传输接管的地方：真实实现把分片发给互联网通道或本地链路，本 crate 只定义
//! 「把一段字节交给某个节点、再取回来」这两件事。
//!
//! 这里**故意没有删除方法**：规格 C-MSG-4 禁止服务端撤回与远程擦除，软删除只改本端可见性并
//! 留链上痕迹。分片一旦离开本端，就不存在从本端召回它的入口。

use std::collections::BTreeMap;
use std::sync::Mutex;

use meshline_core::{BlobId, NodeId};

use crate::StorageError;

/// 一个分片的寻址键：对象标识 + 清单世代 + 条带 + 条带内序号。
///
/// 世代是改参的必需品：新清单若沿用旧键，就会原地覆盖旧清单引用的分片，ADR-0005 要求的
/// 保留期也就成了空话。有了世代，旧分片集合在宽限期内始终可按旧清单原样读回。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ShardKey {
    /// 对象标识。
    pub blob: BlobId,
    /// 清单世代；第一次写入是 0，每改参一次加一。
    pub generation: u32,
    /// 条带序号。
    pub stripe: u16,
    /// 条带内的分片序号。
    pub index: u16,
}

impl ShardKey {
    /// 构造一个寻址键。
    #[must_use]
    pub const fn new(blob: BlobId, generation: u32, stripe: u16, index: u16) -> Self {
        Self {
            blob,
            generation,
            stripe,
            index,
        }
    }
}

/// 分片搬运边界。
pub trait ShardStore: Send + Sync {
    /// 把一个分片放到某个节点。
    ///
    /// # Errors
    ///
    /// 链路不可达、节点拒绝或本地队列写满时返回错误。
    fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError>;

    /// 从某个节点取回一个分片；该节点上没有这个分片时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 链路不可达或读失败时返回错误。真假由调用方按清单摘要判定。
    fn get(&self, node: &NodeId, key: &ShardKey) -> Result<Option<Vec<u8>>, StorageError>;
}

type StoredKey = (NodeId, ShardKey);

/// 内存实现：测试双，也是真实后端接入前 `meshline-node` 的占位。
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
        self.with(|shards| shards.is_empty())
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

impl ShardStore for InMemoryShardStore {
    fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        self.with(|shards| {
            shards.insert((*node, *key), bytes.to_vec());
        })
    }

    fn get(&self, node: &NodeId, key: &ShardKey) -> Result<Option<Vec<u8>>, StorageError> {
        self.with(|shards| shards.get(&(*node, *key)).cloned())
    }
}
