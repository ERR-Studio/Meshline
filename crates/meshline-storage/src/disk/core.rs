// SPDX-License-Identifier: GPL-3.0-or-later
//! 盘上的同步核心：写、读、删与账本。阻塞 IO，调用方负责把它挪出投递循环。
//!
//! 三道边界在这里：
//!
//! - **不覆盖别人的字节**。同一个键上已经有**不同**的字节时明确拒绝；相同的字节是幂等重发。
//! - **半截文件不是分片**。读者只按最终文件名找分片；超过单片上限的文件直接判成损坏，不读进
//!   内存。
//! - **账本跟着字节走**：一次成功的写入记一笔，一次删除减一笔，文件不在就把它从账上忘记。

use std::path::PathBuf;
use std::sync::Mutex;

use meshline_core::NodeId;

use super::{accounting::Accounting, layout};
use crate::{MAX_SHARD_BYTES, StorageError, store::ShardKey};

/// 目录与账本；`Arc` 让阻塞操作能挪到阻塞线程池上。
pub(super) struct Disk {
    pub(super) root: PathBuf,
    accounting: Mutex<Accounting>,
    /// 哪些目录层已经确认落盘：每个目录在一个进程里只 fsync 一次。
    dirs: layout::DurableDirs,
}

impl Disk {
    /// 打开（或新建）一个根目录：建目录、清掉上次的临时文件、按盘上的事实重建账本。
    pub(super) fn open(root: PathBuf) -> Result<Self, StorageError> {
        layout::ensure_root(&root)
            .map_err(step("the shard directory could not be created and fsynced"))?;
        super::scan::sweep_temps(&root).map_err(step("the shard directory could not be swept"))?;
        let accounting =
            Accounting::open(&root).map_err(step("the shard directory could not be read"))?;
        Ok(Self {
            root,
            accounting: Mutex::new(accounting),
            dirs: layout::DurableDirs::new(),
        })
    }

    pub(super) fn lock(&self) -> Result<std::sync::MutexGuard<'_, Accounting>, StorageError> {
        self.accounting.lock().map_err(|_| StorageError::Internal {
            reason: "the shard accounting lock is poisoned",
        })
    }

    pub(super) fn write(
        &self,
        owner: &NodeId,
        key: &ShardKey,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        let path = layout::shard_path(&self.root, owner, key);
        let existing = layout::read(&path)
            .map_err(step("a shard file could not be read back before writing"))?;
        if let Some(existing) = existing {
            if existing == bytes {
                // 重发是幂等的：字节已经在盘上，账也已经记过。
                self.lock()?.record(owner, key, bytes.len() as u64);
                return Ok(());
            }
            return Err(StorageError::Store {
                reason: "a different shard already occupies that key",
            });
        }
        layout::publish(&self.root, &self.dirs, &path, bytes).map_err(step(
            "a shard file could not be written and fsynced into place",
        ))?;
        self.lock()?.record(owner, key, bytes.len() as u64);
        Ok(())
    }

    pub(super) fn read(
        &self,
        owner: &NodeId,
        key: &ShardKey,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let path = layout::shard_path(&self.root, owner, key);
        let Some(len) = layout::size(&path).map_err(step("a shard file could not be inspected"))?
        else {
            self.lock()?.forget(owner, key);
            return Ok(None);
        };
        if len > MAX_SHARD_BYTES as u64 {
            // 超过单片上限的文件不可能是本仓储写下的分片；不把它读进内存再说它是坏的。
            return Err(StorageError::DigestMismatch { index: key.index });
        }
        layout::read(&path).map_err(step("a shard file could not be read"))
    }

    pub(super) fn lose(&self, owner: &NodeId, key: &ShardKey) -> Result<bool, StorageError> {
        let path = layout::shard_path(&self.root, owner, key);
        let removed = layout::remove(&path).map_err(step("a shard file could not be removed"))?;
        self.lock()?.forget(owner, key);
        Ok(removed)
    }
}

/// 一次盘上失败：说出是哪一步坏了，而不是把它混进「对端拒绝」。
pub(super) fn step(what: &'static str) -> impl Fn(std::io::Error) -> StorageError {
    move |_| StorageError::Disk { reason: what }
}
