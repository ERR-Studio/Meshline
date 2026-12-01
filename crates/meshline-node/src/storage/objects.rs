// SPDX-License-Identifier: GPL-3.0-or-later
//! 对象的存放与取回：本端账本 + 按清单重建。
//!
//! 写入的收尾在这里把 `durable` 改写成**这次写入的真实结果**：每一片都必须落在活得过重启的
//! 仓库里——本端盘上，或者对端在回执里签下「已落盘」的那一片上；否则一次失败之后
//! `is_durable()` 立刻变回假。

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

    /// 一份对象的清单；读不出来时给一份空对象的形状，预算退回到固定开销。
    pub(super) fn manifest_of(&self, id: &BlobId) -> ObjectManifest {
        self.service
            .manifest(id)
            .ok()
            .flatten()
            .unwrap_or_else(|| ObjectManifest {
                blob: *id,
                generation: 0,
                policy: self.policy_for(0),
                ciphertext_len: 0,
                stripe_count: 1,
                stripes: Vec::new(),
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
    /// 判据只有一条：**每一片都落在活得过重启的仓库里**，而且是逐片问出来的。本端的分片问本端
    /// 仓库（盘上答真、内存表答否），别处的分片问对端——只认它在「收下了」回执里签下的持久性
    /// 声明。没有声明的地方一律答假：一个确认只说明「我收到了」，不说明「我重启之后还在」。
    pub(super) fn record(&self, manifest: Option<&ObjectManifest>) {
        let Some(routed) = &self.routed else {
            self.durable.store(false, Ordering::Relaxed);
            return;
        };
        let everywhere_durable = manifest.is_some_and(|manifest| {
            manifest.stripes.iter().all(|stripe| {
                stripe.slots.iter().all(|slot| {
                    routed.holds_durably(&slot.node, &manifest.key(stripe.index, slot.index))
                })
            })
        });
        self.durable.store(everywhere_durable, Ordering::Relaxed);
    }

    pub(super) fn policy_for(&self, len: usize) -> ErasurePolicy {
        self.fixed_policy
            .unwrap_or_else(|| policy_for_size(len as u64))
    }
}
