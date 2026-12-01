//! 对象的生命周期操作：修复、改参迁移、软删除。
//!
//! 与 [`crate::service::StorageService`] 的读写方法分开成模块，是因为这些操作改的是账本状态而
//! 不是对象字节，越界风险也不同：改参与修复都不碰密钥，软删除只改可见性。

use meshline_core::BlobId;
use meshline_incentive::ChainClient;

use crate::{
    ErasurePolicy, StorageError,
    delete::{SoftDelete, record_tombstone},
    manifest::SupersededManifest,
    migration::{self, MigrationPlan},
    repair::{self, RepairPlan},
    service::StorageService,
};

impl StorageService {
    /// 评估一个可见对象是否缺片，需要时给出修复计划；`Ok(None)` 表示分片齐全。
    ///
    /// # Errors
    ///
    /// 对象不存在、存活分片不足重建门槛，或重建与分布失败时返回错误。
    pub fn plan_repair(&self, blob: &BlobId) -> Result<Option<RepairPlan>, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Err(unknown_object());
        };
        repair::plan(
            self.store.as_ref(),
            self.coder.as_ref(),
            &manifest,
            &self.nodes,
            self.seed,
        )
    }

    /// 给出把对象改到新参数下的迁移计划。
    ///
    /// 计划里的新清单取代当前清单，旧分片集合进入 30 天宽限期（ADR-0005）。
    ///
    /// # Errors
    ///
    /// 对象不存在、旧分片不足重建门槛，或新参数的编码与分布失败时返回错误。
    pub fn plan_migration(
        &self,
        blob: &BlobId,
        new_policy: ErasurePolicy,
        now_ms: u64,
    ) -> Result<MigrationPlan, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Err(unknown_object());
        };
        migration::plan(
            self.store.as_ref(),
            self.coder.as_ref(),
            &manifest,
            new_policy,
            &self.nodes,
            self.seed,
            now_ms,
        )
    }

    /// 执行一次迁移：写入新分片，然后用新清单取代旧清单。
    ///
    /// 旧清单连同 [`migration::SUPERSEDE_GRACE_MS`] 的保留窗口一起进账本，期内仍可按旧清单读回。
    ///
    /// # Errors
    ///
    /// 对象不存在、或新分片搬运失败时返回错误；此时账本仍是旧清单。
    pub fn apply_migration(&self, plan: &MigrationPlan) -> Result<(), StorageError> {
        plan.apply(self.store.as_ref())?;
        let superseded = self.objects.with_mut(&plan.blob, |object| {
            let replaced = std::mem::replace(&mut object.current, plan.manifest.clone());
            object.superseded.push(SupersededManifest {
                manifest: replaced,
                superseded_at_ms: plan.superseded_at_ms,
            });
        })?;
        superseded.ok_or_else(unknown_object)
    }

    /// 一个对象上仍处于保留期的旧清单。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn retained_sets(&self, blob: &BlobId) -> Result<Vec<SupersededManifest>, StorageError> {
        Ok(self
            .objects
            .record(blob)?
            .map(|object| object.superseded)
            .unwrap_or_default())
    }

    /// 软删除：先留链上痕迹，再把对象标记为本端隐藏。
    ///
    /// 顺序是刻意的：链上没成功就不隐藏，避免出现「本地看不见、账上也没有」的中间状态。分片
    /// 一个也不动——规格禁止远程擦除，本 crate 也没有这样的入口。
    ///
    /// # Errors
    ///
    /// 对象不存在时返回 `Ok(None)`；链客户端拒绝该标记时返回 [`StorageError::Chain`]。
    pub fn soft_delete(
        &self,
        blob: &BlobId,
        at_ms: u64,
        chain: &dyn ChainClient,
    ) -> Result<Option<SoftDelete>, StorageError> {
        if self.record(blob)?.is_none() {
            return Ok(None);
        }
        record_tombstone(chain, blob).map_err(|_| StorageError::Chain)?;
        let record = SoftDelete::new(*blob, at_ms);
        self.objects
            .with_mut(blob, |object| object.deleted = Some(record))?;
        Ok(Some(record))
    }

    /// 一个可见对象当前使用的编码参数。
    ///
    /// # Errors
    ///
    /// 对象不存在或已隐藏时返回错误。
    pub fn policy_of(&self, blob: &BlobId) -> Result<ErasurePolicy, StorageError> {
        self.manifest(blob)?
            .map(|manifest| manifest.policy)
            .ok_or_else(unknown_object)
    }

    /// 账本里的对象总数，包含已软删除的。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn len(&self) -> Result<usize, StorageError> {
        self.objects.len()
    }

    /// 账本里是否一个对象都没有。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn is_empty(&self) -> Result<bool, StorageError> {
        self.objects.is_empty()
    }
}

/// 对象不在账本里，或已在本端隐藏。
fn unknown_object() -> StorageError {
    StorageError::Internal {
        reason: "the object is unknown or hidden locally",
    }
}
