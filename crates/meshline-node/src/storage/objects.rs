//! 对象的存放与取回：本端账本 + 按清单重建。
//!
//! 写入的收尾在这里把 `durable` 改写成**这次写入的真实结果**：分片真的落到了别的节点上并
//! 被确认，才算持久；否则一次失败之后 `is_durable()` 立刻变回假。

use std::sync::atomic::Ordering;

use meshline_core::BlobId;
use meshline_storage::{
    Ciphertext, ErasurePolicy, ObjectManifest, ShardStore, StorageError, policy_for_size,
};

use super::StoragePlane;

impl StoragePlane {
    /// 存放一份已经封好的密文，并把结果记进 `durable`。
    ///
    /// # Errors
    ///
    /// 编码、分布或分片搬运失败时返回错误；此时不会留下清单，`durable` 也不会被置为真。
    pub async fn store_ciphertext(
        &self,
        sealed: &[u8],
        policy: ErasurePolicy,
    ) -> Result<ObjectManifest, StorageError> {
        if let Ok(mut stored) = self.stored.lock() {
            stored.push(sealed.to_vec());
        }
        let ciphertext = Ciphertext::from_sealed_bytes(sealed.to_vec());
        match self.service.store_ciphertext(&ciphertext, policy).await {
            Ok(manifest) => {
                self.record(Some(&manifest));
                Ok(manifest)
            }
            Err(error) => {
                self.record(None);
                Err(error)
            }
        }
    }

    /// 一份对象在清单里记下的密文长度与分片数；读不出来时按空对象算，预算退回到固定开销。
    pub(super) fn extent(&self, id: &BlobId) -> (u64, u32) {
        self.service
            .manifest(id)
            .ok()
            .flatten()
            .map_or((0, 1), |manifest| {
                let policy = manifest.policy;
                (
                    manifest.ciphertext_len,
                    u32::from(policy.data_shards()) + u32::from(policy.parity_shards()),
                )
            })
    }

    /// 取回一份密文，不附带任何解密。
    ///
    /// # Errors
    ///
    /// 对象不存在时返回 `Ok(None)`；分片搬运或重建失败时返回错误。
    pub async fn read_ciphertext(&self, id: &BlobId) -> Result<Option<Ciphertext>, StorageError> {
        self.service.retrieve_ciphertext(id).await
    }

    /// 按最近一次写入的结果改写 `durable`。
    ///
    /// 判据只有一条：**每一片都落在活得过重启的仓库里**。本端仓库自己回答这一点（内存表答否）；
    /// 落在别处的分片一律答否——协议里没有对端的持久性声明，一个确认只说明「我收到了」，不说明
    /// 「我重启之后还在」。分片落盘之后，这条就会开始说真话。
    pub(super) fn record(&self, manifest: Option<&ObjectManifest>) {
        let Some(local) = self.local else {
            return;
        };
        let survives = self.shards.survives_restart();
        let everywhere_durable = manifest.is_some_and(|manifest| {
            manifest
                .stripes
                .iter()
                .flat_map(|stripe| &stripe.slots)
                .all(|slot| slot.node == local && survives)
        });
        self.durable.store(everywhere_durable, Ordering::Relaxed);
    }

    pub(super) fn policy_for(&self, len: usize) -> ErasurePolicy {
        self.fixed_policy
            .unwrap_or_else(|| policy_for_size(len as u64))
    }
}
