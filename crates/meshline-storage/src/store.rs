//! 分片到存储节点的搬运接缝。
//!
//! 这是真实传输接管的地方：远端实现把分片交给 [`meshline_transport::Channel`] 另一头的节点，
//! 本 crate 只定义「把一段字节交给某个节点、再取回来」这两件事。trait 是 async 的，因为真正的
//! 搬运要等链路——同步签名会逼着实现方在某处阻塞运行时。
//!
//! 这里**故意没有删除方法**：规格 C-MSG-4 禁止服务端撤回与远程擦除，软删除只改本端可见性并
//! 留链上痕迹。分片一旦离开本端，就不存在从本端召回它的入口。线上协议里保留了一个删除用途
//! 只为了让对端能明确拒绝它，见 [`crate::remote`]。

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use meshline_core::{BlobId, NodeId};

use crate::{StorageError, shard::ShardDigest};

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
#[async_trait]
pub trait ShardStore: Send + Sync {
    /// 把一个分片放到某个节点。
    ///
    /// # Errors
    ///
    /// 链路不可达、节点拒绝或本地队列写满时返回错误。
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError>;

    /// 从某个节点取回一个分片；该节点上没有这个分片时返回 `Ok(None)`。
    ///
    /// `expected` 是清单里那一片的摘要，取回的字节必须与它相符。摘要由**调用方**给出而不是由
    /// 对端自称，所以对端无法用一段自洽的错误字节换取读取路径的信任。
    ///
    /// `shard_bytes` 是清单里这一片的大小：远端实现按它给回执留传输预算，而不是按请求的大小。
    ///
    /// # Errors
    ///
    /// 链路不可达、读失败，或取回的字节与 `expected` 不符时返回错误。
    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError>;

    /// 这个仓库里的分片能不能活过一次重启。
    ///
    /// 默认是假的，而且**只有实现方自己知道**：远端仓库不能替对端回答这个问题——协议里没有对端
    /// 的持久性声明，而对端的内存就是丢失。所以一个未经声明的远端确认不能被当成持久。
    fn survives_restart(&self) -> bool {
        false
    }
}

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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_in_memory_store_does_not_survive_a_restart() {
        let store = InMemoryShardStore::new();
        assert!(
            !store.survives_restart(),
            "a table in memory is gone with the process; nothing may claim otherwise"
        );
    }
}
