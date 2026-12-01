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
    ErasurePolicy, FIRST_GENERATION, StorageError,
    ciphertext::Ciphertext,
    codec::{EncodedObject, ErasureCoder},
    ids::{BlobIdSource, CountingBlobIds},
    ledger::{ManagedObject, ObjectLedger},
    manifest::ObjectManifest,
    placement::{self, NodeCapacity},
    read_path,
    reed_solomon::ReedSolomon,
    store::{InMemoryShardStore, ShardStore},
    write_path::ContentSealer,
};

/// 存储服务。
pub struct StorageService {
    pub(crate) coder: Arc<dyn ErasureCoder>,
    pub(crate) store: Arc<dyn ShardStore>,
    pub(crate) ids: Arc<dyn BlobIdSource>,
    pub(crate) nodes: Vec<NodeCapacity>,
    pub(crate) seed: u64,
    pub(crate) objects: ObjectLedger,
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
        Self {
            coder,
            store,
            ids,
            nodes,
            seed,
            objects: ObjectLedger::new(),
        }
    }

    /// 全内存装配：Reed-Solomon + 内存分片仓库 + 计数器标识。
    ///
    /// `meshline-node` 在真实后端与真实标识源接入前用它起步；测试也用它。
    #[must_use]
    pub fn in_memory(nodes: Vec<NodeCapacity>, seed: u64) -> Self {
        Self::new(
            Arc::new(ReedSolomon),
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

    /// 存放一份已经封好的密文。
    ///
    /// # Errors
    ///
    /// 编码、分布或分片搬运失败时返回错误；此时不会留下清单。
    pub fn store_ciphertext(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<ObjectManifest, StorageError> {
        let blob = self.ids.mint(ciphertext);
        let encoded = self.coder.encode(ciphertext, policy)?;
        self.publish(blob, encoded)
    }

    /// 存放一份明文：先本地加密，再对密文分片与纠删编码（C-STO-2 的顺序）。
    ///
    /// # Errors
    ///
    /// 加密、编码、分布或分片搬运失败时返回错误；明文不会以任何形式离开本端。
    pub fn store_plaintext(
        &self,
        sealer: &dyn ContentSealer,
        plaintext: &[u8],
        policy: ErasurePolicy,
    ) -> Result<ObjectManifest, StorageError> {
        let sealed = sealer.seal(plaintext)?;
        let ciphertext = sealed.ciphertext();
        let blob = self.ids.mint(ciphertext);
        let encoded = self.coder.encode(ciphertext, policy)?;
        self.publish(blob, encoded)
    }

    fn publish(
        &self,
        blob: BlobId,
        encoded: EncodedObject,
    ) -> Result<ObjectManifest, StorageError> {
        let plan = placement::plan(encoded.policy, encoded.shard_bytes, &self.nodes, self.seed)?;
        let manifest = ObjectManifest::new(blob, FIRST_GENERATION, &encoded, &plan)?;
        for shard in &encoded.shards {
            let node = plan.node_for(shard.index).ok_or(StorageError::Internal {
                reason: "the placement plan is missing a shard index",
            })?;
            self.store
                .put(&node, &manifest.key(shard.index), &shard.bytes)?;
        }
        self.objects.insert(
            blob,
            ManagedObject {
                current: manifest.clone(),
                superseded: Vec::new(),
                deleted: None,
                next_generation: FIRST_GENERATION.saturating_add(1),
            },
        )?;
        Ok(manifest)
    }

    /// 取回密文；对象不存在或已软删除时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 分片搬运、摘要校验或重建失败时返回错误。
    pub fn retrieve_ciphertext(&self, blob: &BlobId) -> Result<Option<Ciphertext>, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Ok(None);
        };
        read_path::recover_ciphertext(self.store.as_ref(), self.coder.as_ref(), &manifest).map(Some)
    }

    /// 取回明文；解密只发生在持有内容密钥的端侧。
    ///
    /// # Errors
    ///
    /// 重建失败或密文无法解开时返回错误。
    pub fn retrieve_plaintext(
        &self,
        sealer: &dyn ContentSealer,
        blob: &BlobId,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Ok(None);
        };
        read_path::recover_plaintext(self.store.as_ref(), self.coder.as_ref(), sealer, &manifest)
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
