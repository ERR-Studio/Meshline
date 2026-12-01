//! 对象的生命周期操作：修复、改参迁移、软删除。
//!
//! 与 [`crate::service::StorageService`] 的读写方法分开成模块，是因为这些操作改的是账本状态而
//! 不是对象字节，越界风险也不同：改参与修复都不碰密钥，软删除只改可见性。

use meshline_core::BlobId;

use crate::{
    ErasurePolicy, StorageError,
    manifest::ObjectManifest,
    migration::{self, MigrationPlan, MigrationRequest},
    repair::{self, RepairPlan},
    service::{StorageService, unknown_object},
    supersede::SupersededManifest,
};

impl StorageService {
    /// 评估一个可见对象是否缺片，需要时给出修复计划；`Ok(None)` 表示分片齐全。
    ///
    /// # Errors
    ///
    /// 对象不存在、存活分片不足重建门槛，或重建与分布失败时返回错误。
    pub async fn plan_repair(&self, blob: &BlobId) -> Result<Option<RepairPlan>, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Err(unknown_object());
        };
        let nodes = self.peers.nodes().await;
        repair::plan(
            self.store.as_ref(),
            self.coder.as_ref(),
            &manifest,
            &nodes,
            self.seed,
        )
        .await
    }

    /// 给出把对象改到新参数下的迁移计划。
    ///
    /// 计划里的新清单取代当前清单，旧分片集合进入 30 天宽限期（ADR-0005）。
    ///
    /// # Errors
    ///
    /// 对象不存在、旧分片不足重建门槛，或新参数的编码与分布失败时返回错误。
    pub async fn plan_migration(
        &self,
        blob: &BlobId,
        new_policy: ErasurePolicy,
        now_ms: u64,
    ) -> Result<MigrationPlan, StorageError> {
        let Some(manifest) = self.manifest(blob)? else {
            return Err(unknown_object());
        };
        let Some(to_generation) = self.objects.reserve_generation(blob)? else {
            return Err(unknown_object());
        };
        let nodes = self.peers.nodes().await;
        migration::plan(
            self.store.as_ref(),
            self.coder.as_ref(),
            &manifest,
            MigrationRequest {
                policy: new_policy,
                to_generation,
                at_ms: now_ms,
            },
            &nodes,
            self.seed,
        )
        .await
    }

    /// 执行一次迁移：写入新分片，然后用新清单取代旧清单。
    ///
    /// 旧清单连同 [`migration::SUPERSEDE_GRACE_MS`] 的保留窗口一起进账本，期内仍可按旧清单读回。
    ///
    /// # Errors
    ///
    /// 对象不存在、或新分片搬运失败时返回错误；此时账本仍是旧清单。
    pub async fn apply_migration(&self, plan: &MigrationPlan) -> Result<(), StorageError> {
        self.ensure_current(&plan.blob, plan.from_generation)?;
        plan.apply(self.store.as_ref()).await?;
        let swapped = self.objects.with_mut(&plan.blob, |object| {
            if object.current.generation != plan.from_generation {
                return false;
            }
            let replaced = std::mem::replace(&mut object.current, plan.manifest.clone());
            object.superseded.push(SupersededManifest {
                manifest: replaced,
                superseded_at_ms: plan.superseded_at_ms,
            });
            true
        })?;
        match swapped {
            Some(true) => Ok(()),
            Some(false) => Err(StorageError::StalePlan),
            None => Err(unknown_object()),
        }
    }

    /// 执行一次修复计划，并把重建分片的新落点写回当前清单。
    ///
    /// 分片写回之后清单必须跟着改：否则清单还指着原来那个已经失联的节点，读回与下一次修复都会
    /// 看不到新副本，冗余也就没有真正补上。
    ///
    /// # Errors
    ///
    /// 对象不存在、计划基于旧世代，或分片搬运失败时返回错误。
    pub async fn apply_repair(&self, plan: &RepairPlan) -> Result<ObjectManifest, StorageError> {
        plan.apply(self.store.as_ref()).await?;
        let moves = plan
            .replacements
            .iter()
            .map(|(target, _)| (target.stripe, target.index, target.node))
            .collect::<Vec<_>>();
        let updated = self.objects.with_mut(&plan.blob, |object| {
            if object.current.generation != plan.generation {
                return Err(StorageError::StalePlan);
            }
            object.current.relocate(&moves)?;
            Ok(object.current.clone())
        })?;
        match updated {
            Some(result) => result,
            None => Err(unknown_object()),
        }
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
}

impl StorageService {
    /// 计划必须以当前可见清单为基础，否则执行时就会写进别人的世代。
    fn ensure_current(&self, blob: &BlobId, generation: u32) -> Result<(), StorageError> {
        match self.manifest(blob)? {
            Some(manifest) if manifest.generation == generation => Ok(()),
            Some(_) => Err(StorageError::StalePlan),
            None => Err(unknown_object()),
        }
    }
}
