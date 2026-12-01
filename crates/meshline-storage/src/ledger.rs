// SPDX-License-Identifier: GPL-3.0-or-later
//! 本端对象账本：按对象标识索引清单与软删除记录。
//!
//! 表是缓存，盘上的记录才是事实：挂上 [`FileManifests`] 之后，写入先落盘再记账，查不到就去盘上
//! 找回来。于是「分片活过重启、清单也活过重启」才成立——只活一半等于对象丢了。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use meshline_core::BlobId;

use crate::{StorageError, disk::FileManifests, manifest::ObjectManifest};

pub use crate::object::ManagedObject;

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
    ///
    /// 读盘在锁外，因为磁盘 I/O 不该占着表；回填时用 `entry`，绝不覆盖别人在此期间写进表里的
    /// 更新——盘上那一份是**旧**的，把旧的盖回新的等于撤销一次软删除。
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
        let mut guard = self.guard()?;
        Ok(Some(guard.entry(*blob).or_insert(loaded).clone()))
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
    ///
    /// 落盘在表锁里做，和 [`Self::with_mut`]、[`Self::reserve_generation`] 一样：同一个对象的
    /// 两次改写在盘上必须按内存里的先后落地，否则后写的被先写的覆盖，重启之后看到的是回退。
    pub(crate) fn insert(&self, blob: BlobId, object: ManagedObject) -> Result<(), StorageError> {
        let mut guard = self.guard()?;
        self.persist(&blob, &object)?;
        guard.insert(blob, object);
        Ok(())
    }

    /// 预留下一个迁移世代；对象不存在时返回 `None`。
    ///
    /// 预留也要落盘，且在表锁里落盘：盘上的 `next_generation` 落后于内存，重启之后同一个世代会被
    /// 再发一次，新分片原地覆盖旧清单引用的分片。落盘失败就把内存改回原样再报错。
    pub(crate) fn reserve_generation(&self, blob: &BlobId) -> Result<Option<u32>, StorageError> {
        let mut guard = self.guard()?;
        let Some(object) = guard.get_mut(blob) else {
            return Ok(None);
        };
        let previous = object.next_generation;
        object.next_generation = object.next_generation.saturating_add(1);
        let snapshot = object.clone();
        if let Err(error) = self.persist(blob, &snapshot) {
            if let Some(object) = guard.get_mut(blob) {
                object.next_generation = previous;
            }
            return Err(error);
        }
        Ok(Some(previous))
    }

    /// 就地修改一个对象的记录；对象不存在时返回 `None`。
    ///
    /// 改完落盘：软删除如果不留痕，重启之后那份内容会重新变得可见——可见性也是要活着的数据。
    ///
    /// 修改与落盘在同一个临界区里，两件事一起成立：同一个对象的两次改写不会在盘上换位（后写的
    /// 一定后落地）；闭包返回错误、或落盘失败时，内存退回改之前的样子，半截改动既不会落盘也不会
    /// 留在账本里。代价是同一时刻只有一个对象在写盘——清单文件很小，这笔账划得来。
    pub(crate) fn with_mut<R>(
        &self,
        blob: &BlobId,
        act: impl FnOnce(&mut ManagedObject) -> Result<R, StorageError>,
    ) -> Result<Option<R>, StorageError> {
        let mut guard = self.guard()?;
        let Some(object) = guard.get_mut(blob) else {
            return Ok(None);
        };
        let previous = object.clone();
        let result = match act(object) {
            Ok(result) => result,
            // 闭包自己判了不成立：它可能已经改了一半，所以这里也退回原样，而不是把半截改动写下去。
            Err(error) => {
                *object = previous;
                return Err(error);
            }
        };
        let snapshot = object.clone();
        if let Err(error) = self.persist(blob, &snapshot) {
            *object = previous;
            return Err(error);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErasurePolicy;

    fn record() -> ManagedObject {
        let blob = BlobId::from_bytes([0x01; BlobId::LEN]);
        let current = ObjectManifest {
            blob,
            generation: 0,
            policy: ErasurePolicy::new(1, 1).expect("a valid policy"),
            ciphertext_len: 1,
            stripe_count: 1,
            stripes: Vec::new(),
        };
        ManagedObject {
            current,
            superseded: Vec::new(),
            deleted: None,
            next_generation: 0,
        }
    }

    #[test]
    fn a_closure_that_refuses_leaves_the_record_as_it_was() {
        let ledger = ObjectLedger::new();
        let blob = record().current.blob;
        ledger
            .insert(blob, record())
            .expect("the record is written");
        let refused = ledger.with_mut(&blob, |object| {
            object.next_generation = 99;
            Err::<(), _>(StorageError::StalePlan)
        });
        assert!(refused.is_err(), "the caller sees the refusal");
        let kept = ledger.record(&blob).expect("readable").expect("present");
        assert_eq!(kept.next_generation, 0, "no half a change is kept");
    }
}
