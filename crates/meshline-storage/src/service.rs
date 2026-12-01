// SPDX-License-Identifier: GPL-3.0-or-later
//! 存储服务：把写入、分布与读取按规格串起来。
//!
//! 服务自己不发明策略：编码参数由调用方按 [`crate::tuning`] 的档位选好传进来，分布交给
//! [`crate::placement`]，加密交给注入的 [`ContentSealer`]（真实实现归 `meshline-crypto`）。
//!
//! 与消息服务的关系只有一条：消息层通过 `meshline_core` 的 `ContentStore` 接缝交谈，两者之间
//! 没有编译期依赖。本服务对外的方法只接受密文。

use std::sync::Arc;

use meshline_core::BlobId;

use crate::{
    StorageError,
    ciphertext::Ciphertext,
    codec::ErasureCoder,
    ids::{BlobIdSource, CountingBlobIds},
    ledger::{ManagedObject, ObjectLedger},
    manifest::ObjectManifest,
    memory::InMemoryShardStore,
    peers::{FixedPeers, PeerSet},
    placement::NodeCapacity,
    read_path,
    reed_solomon::ReedSolomon,
    store::ShardStore,
    write_path::ContentSealer,
};

/// 存储服务。
pub struct StorageService {
    pub(crate) coder: Arc<dyn ErasureCoder>,
    pub(crate) store: Arc<dyn ShardStore>,
    pub(crate) ids: Arc<dyn BlobIdSource>,
    pub(crate) peers: Arc<dyn PeerSet>,
    pub(crate) seed: u64,
    pub(crate) objects: ObjectLedger,
}

impl StorageService {
    /// 账本里的对象总数，包含已软删除的。挂了盘时以盘上的记录为准。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化、或盘上的清单数不过来时返回错误。
    pub fn len(&self) -> Result<usize, StorageError> {
        self.objects.len()
    }

    /// 账本里是否一个对象都没有。
    ///
    /// # Errors
    ///
    /// 同 [`StorageService::len`]。
    pub fn is_empty(&self) -> Result<bool, StorageError> {
        self.objects.is_empty()
    }
}

impl StorageService {
    /// 用注入的实现装配服务。
    #[must_use]
    pub fn new(
        coder: Arc<dyn ErasureCoder>,
        store: Arc<dyn ShardStore>,
        ids: Arc<dyn BlobIdSource>,
        nodes: Vec<NodeCapacity>,
        seed: u64,
    ) -> Self {
        Self::with_peers(coder, store, ids, Arc::new(FixedPeers::new(nodes)), seed)
    }

    /// 用一份「每次写入时重新问一次」的节点集合装配。
    #[must_use]
    pub fn with_peers(
        coder: Arc<dyn ErasureCoder>,
        store: Arc<dyn ShardStore>,
        ids: Arc<dyn BlobIdSource>,
        peers: Arc<dyn PeerSet>,
        seed: u64,
    ) -> Self {
        Self {
            coder,
            store,
            ids,
            peers,
            seed,
            objects: ObjectLedger::new(),
        }
    }

    /// 把清单也落到这套仓库的盘上：重启之后对象仍然找得到自己的分片。
    ///
    /// 装配之后才能挂：账本一旦开始被共享，插进去的记录就不会再回填到新挂的目录里。
    #[must_use]
    pub fn with_persisted_manifests(mut self, files: Arc<crate::disk::FileManifests>) -> Self {
        self.objects.attach(files);
        self
    }

    /// 全内存装配：Reed-Solomon + 内存分片仓库 + 计数器标识。
    ///
    /// `meshline-node` 在真实后端与真实标识源接入前用它起步；测试也用它。
    #[must_use]
    pub fn in_memory(nodes: Vec<NodeCapacity>, seed: u64) -> Self {
        Self::new(
            Arc::new(ReedSolomon::new()),
            Arc::new(InMemoryShardStore::new()),
            Arc::new(CountingBlobIds::new()),
            nodes,
            seed,
        )
    }

    /// 账本记录，包含已软删除的对象。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn record(&self, blob: &BlobId) -> Result<Option<ManagedObject>, StorageError> {
        self.objects.record(blob)
    }

    /// 当前可见的清单；对象不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn manifest(&self, blob: &BlobId) -> Result<Option<ObjectManifest>, StorageError> {
        self.objects.visible_manifest(blob)
    }

    /// 取回密文；对象不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 分片搬运、摘要校验或重建失败时返回错误。
    pub async fn retrieve_ciphertext(
        &self,
        blob: &BlobId,
    ) -> Result<Option<Ciphertext>, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Ok(None);
        };
        read_path::recover_ciphertext(self.store.as_ref(), self.coder.as_ref(), &manifest)
            .await
            .map(Some)
    }

    /// 取回明文；解密只发生在持有内容密钥的端侧。
    ///
    /// # Errors
    ///
    /// 重建失败或密文无法解开时返回错误。
    pub async fn retrieve_plaintext(
        &self,
        sealer: &dyn ContentSealer,
        blob: &BlobId,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Ok(None);
        };
        read_path::recover_plaintext(self.store.as_ref(), self.coder.as_ref(), sealer, &manifest)
            .await
            .map(Some)
    }
}

/// 对象不在账本里，或已在本端隐藏。
pub(crate) fn unknown_object() -> StorageError {
    StorageError::Internal {
        reason: "the object is unknown or hidden locally",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn the_service_can_be_shared_across_the_node_runtime() {
        assert_send_sync::<StorageService>();
        assert_send_sync::<StorageError>();
    }
}
