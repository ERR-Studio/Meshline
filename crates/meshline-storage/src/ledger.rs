//! 本端对象账本。
//!
//! 账本只存在端侧：它按对象标识索引清单与软删除记录，既不是服务端状态，也不成为任何人取回
//! 内容的必要条件——内容本身在分片仓库里，账本丢了就只是失去了「怎么拼回去」的记忆。
//!
//! 表是缓存，盘上的记录才是事实：挂上 [`FileManifests`] 之后，插入先落盘再记账，查不到就去盘上
//! 找回来。于是「分片活过重启、清单也活过重启」才成立——只活一半等于对象丢了。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use meshline_core::BlobId;

use crate::{
    StorageError, delete::SoftDelete, disk::FileManifests, manifest::ObjectManifest,
    supersede::SupersededManifest,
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
    files: Option<Arc<FileManifests>>,
}

impl ObjectLedger {
    /// 一本空账本。
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 把清单落到这套仓库的盘上。装配之后再挂，覆盖不了已经记账的对象，所以只允许在共享之前调。
    pub(crate) fn attach(&mut self, files: Arc<FileManifests>) {
        self.files = Some(files);
    }

    /// 一条记录落盘；没有挂盘时什么都不做（注入式测试的存储面）。
    fn persist(&self, blob: &BlobId, object: &ManagedObject) -> Result<(), StorageError> {
        match &self.files {
            Some(files) => files.save(blob, object),
            None => Ok(()),
        }
    }

    fn guard(&self) -> Result<MutexGuard<'_, BTreeMap<BlobId, ManagedObject>>, StorageError> {
        self.objects.lock().map_err(|_| StorageError::Internal {
            reason: "the object ledger lock is poisoned",
        })
    }

    /// 原始记录，包含已软删除的对象。
    ///
    /// 表里没有时去盘上找：重启之后的第一读必须找得到，否则分片还在也只是「没人认领的字节」。
    pub(crate) fn record(&self, blob: &BlobId) -> Result<Option<ManagedObject>, StorageError> {
        if let Some(cached) = self.guard()?.get(blob).cloned() {
            return Ok(Some(cached));
        }
        let Some(files) = &self.files else {
            return Ok(None);
        };
        let Some(loaded) = files.load(blob)? else {
            return Ok(None);
        };
        self.guard()?.insert(*blob, loaded.clone());
        Ok(Some(loaded))
    }

    /// 当前可见的清单；对象不存在或已软删除时返回 `None`。
    pub(crate) fn visible_manifest(
        &self,
        blob: &BlobId,
    ) -> Result<Option<ObjectManifest>, StorageError> {
        Ok(self
            .record(blob)?
            .filter(ManagedObject::is_visible)
            .map(|object| object.current))
    }

    /// 写入或覆盖一个对象的记录。
    ///
    /// 先落盘再记账：账本里说存在的每一条，盘上都已经在。落盘失败就让整次写入失败——分片已经
    /// 搬出去了，但没人认领它们的事实必须说出口。
    pub(crate) fn insert(&self, blob: BlobId, object: ManagedObject) -> Result<(), StorageError> {
        self.persist(&blob, &object)?;
        self.guard()?.insert(blob, object);
        Ok(())
    }

    /// 预留下一个迁移世代；对象不存在时返回 `None`。
    ///
    /// 预留也要落盘：重启之后同一个世代被再发一次，新分片就会原地覆盖旧清单引用的分片。
    pub(crate) fn reserve_generation(&self, blob: &BlobId) -> Result<Option<u32>, StorageError> {
        let (reserved, snapshot) = {
            let mut guard = self.guard()?;
            let Some(object) = guard.get_mut(blob) else {
                return Ok(None);
            };
            let reserved = object.next_generation;
            object.next_generation = object.next_generation.saturating_add(1);
            (reserved, object.clone())
        };
        self.persist(blob, &snapshot)?;
        Ok(Some(reserved))
    }

    /// 就地修改一个对象的记录；对象不存在时返回 `None`。
    ///
    /// 改完落盘：软删除如果不留痕，重启之后那份内容会重新变得可见——可见性也是要活着的数据。
    pub(crate) fn with_mut<R>(
        &self,
        blob: &BlobId,
        act: impl FnOnce(&mut ManagedObject) -> R,
    ) -> Result<Option<R>, StorageError> {
        let (result, snapshot) = {
            let mut guard = self.guard()?;
            let Some(object) = guard.get_mut(blob) else {
                return Ok(None);
            };
            let result = act(object);
            (result, object.clone())
        };
        self.persist(blob, &snapshot)?;
        Ok(Some(result))
    }

    /// 账本里的对象总数，包含已软删除的；挂了盘时以盘上的记录为准。
    pub(crate) fn len(&self) -> Result<usize, StorageError> {
        match &self.files {
            Some(files) => files.count(),
            None => Ok(self.guard()?.len()),
        }
    }

    /// 账本里是否一个对象都没有。
    pub(crate) fn is_empty(&self) -> Result<bool, StorageError> {
        Ok(self.len()? == 0)
    }
}
