//! 本端对象账本。
//!
//! 账本只存在端侧：它按对象标识索引清单与软删除记录，既不是服务端状态，也不成为任何人取回
//! 内容的必要条件——内容本身在分片仓库里，账本丢了就只是失去了「怎么拼回去」的记忆。
//!
//! 真实持久化后端是后续工作；这一层先给出固定的接口形状，进程内实现用锁保护一张表。

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use meshline_core::BlobId;

use crate::{
    StorageError, delete::SoftDelete, manifest::ObjectManifest, supersede::SupersededManifest,
};

/// 服务侧持有的一个对象。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ManagedObject {
    /// 当前清单。
    pub current: ObjectManifest,
    /// 已被取代、仍在宽限期内的旧清单。
    pub superseded: Vec<SupersededManifest>,
    /// 软删除记录；有值即本端隐藏。
    pub deleted: Option<SoftDelete>,
    /// 下一个可以留给迁移的世代号。
    ///
    /// 迁移世代在受理计划时就预留，避免两份基于同一份旧清单的计划写进同一个键。
    pub next_generation: u32,
}

impl ManagedObject {
    /// 当前是否本端可见。
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.deleted.is_none()
    }
}

impl super::StorageService {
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

/// 按对象标识索引的清单表。
#[derive(Default)]
pub(crate) struct ObjectLedger {
    objects: Mutex<BTreeMap<BlobId, ManagedObject>>,
}

impl ObjectLedger {
    /// 一本空账本。
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn guard(&self) -> Result<MutexGuard<'_, BTreeMap<BlobId, ManagedObject>>, StorageError> {
        self.objects.lock().map_err(|_| StorageError::Internal {
            reason: "the object ledger lock is poisoned",
        })
    }

    /// 原始记录，包含已软删除的对象。
    pub(crate) fn record(&self, blob: &BlobId) -> Result<Option<ManagedObject>, StorageError> {
        Ok(self.guard()?.get(blob).cloned())
    }

    /// 当前可见的清单；对象不存在或已软删除时返回 `None`。
    pub(crate) fn visible_manifest(
        &self,
        blob: &BlobId,
    ) -> Result<Option<ObjectManifest>, StorageError> {
        Ok(self
            .guard()?
            .get(blob)
            .filter(|object| object.is_visible())
            .map(|object| object.current.clone()))
    }

    /// 写入或覆盖一个对象的记录。
    pub(crate) fn insert(&self, blob: BlobId, object: ManagedObject) -> Result<(), StorageError> {
        self.guard()?.insert(blob, object);
        Ok(())
    }

    /// 预留下一个迁移世代；对象不存在时返回 `None`。
    pub(crate) fn reserve_generation(&self, blob: &BlobId) -> Result<Option<u32>, StorageError> {
        Ok(self.guard()?.get_mut(blob).map(|object| {
            let reserved = object.next_generation;
            object.next_generation = object.next_generation.saturating_add(1);
            reserved
        }))
    }

    /// 就地修改一个对象的记录；对象不存在时返回 `None`。
    pub(crate) fn with_mut<R>(
        &self,
        blob: &BlobId,
        act: impl FnOnce(&mut ManagedObject) -> R,
    ) -> Result<Option<R>, StorageError> {
        Ok(self.guard()?.get_mut(blob).map(act))
    }

    /// 账本里的对象总数，包含已软删除的。
    pub(crate) fn len(&self) -> Result<usize, StorageError> {
        Ok(self.guard()?.len())
    }

    /// 账本里是否一个对象都没有。
    pub(crate) fn is_empty(&self) -> Result<bool, StorageError> {
        Ok(self.guard()?.is_empty())
    }
}
