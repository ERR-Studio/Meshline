//! 对象的存放与取回：本端账本 + 按清单重建。
//!
//! 写入的收尾在这里把 `durable` 改写成**这次写入的真实结果**：分片真的落到了别的节点上并
//! 被确认，才算持久；否则一次失败之后 `is_durable()` 立刻变回假。

use std::sync::atomic::Ordering;

use meshline_core::BlobId;
use meshline_storage::{Ciphertext, ErasurePolicy, ObjectManifest, StorageError, policy_for_size};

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

    /// 取回一份密文，不附带任何解密。
    ///
    /// # Errors
    ///
    /// 对象不存在时返回 `Ok(None)`；分片搬运或重建失败时返回错误。
    pub async fn read_ciphertext(&self, id: &BlobId) -> Result<Option<Ciphertext>, StorageError> {
        self.service.retrieve_ciphertext(id).await
    }

    /// 按最近一次写入的结果改写 `durable`。
    pub(super) fn record(&self, manifest: Option<&ObjectManifest>) {
        let Some(local) = self.local else {
            return;
        };
        let spread = manifest.is_some_and(|manifest| {
            manifest
                .stripes
                .iter()
                .flat_map(|stripe| &stripe.slots)
                .any(|slot| slot.node != local)
        });
        self.durable.store(spread, Ordering::Relaxed);
    }

    pub(super) fn policy_for(&self, len: usize) -> ErasurePolicy {
        self.fixed_policy
            .unwrap_or_else(|| policy_for_size(len as u64))
    }
}
