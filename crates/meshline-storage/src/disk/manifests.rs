// SPDX-License-Identifier: GPL-3.0-or-later
//! 盘上的对象清单：一条记录一个文件，键是对象标识。
//!
//! 这条持久化和分片是同一件事的两半：分片在盘上而清单不在，对象等于丢了——每个字节都在，却没
//! 人知道它由哪些片、按什么参数拼起来。所以清单走**同一条**原子发布路径（同目录临时名 → fsync
//! → rename → fsync 目录），键是对象标识，写在仓库根下的 `manifests/`。
//!
//! 清单是可变记录（软删除、迁移都会改它），所以这里是「后写覆盖前写」而不是内容寻址：同一个
//! 对象标识只有一个当前记录，rename 保证读者看到的要么是旧的完整记录，要么是新的完整记录。

use std::path::{Path, PathBuf};

use meshline_core::BlobId;

use super::layout;
use crate::{StorageError, ledger::ManagedObject, record};

/// 清单目录在仓库根下的名字。
pub(crate) const MANIFESTS: &str = "manifests";

/// 一条记录的文件后缀。
const EXT: &str = "manifest";

/// 盘上的清单。
pub struct FileManifests {
    root: PathBuf,
    dirs: layout::DurableDirs,
}

impl FileManifests {
    /// 打开（或新建）一个清单目录。
    ///
    /// # Errors
    ///
    /// 目录建不起来或 fsync 失败时返回错误。
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let root = root.into();
        layout::ensure_root(&root).map_err(|_| StorageError::Disk {
            reason: "the manifest directory could not be created and fsynced",
        })?;
        Ok(Self {
            root,
            dirs: layout::DurableDirs::new(),
        })
    }

    /// 一个仓库根目录对应的清单目录。
    #[must_use]
    pub fn beside(root: &Path) -> PathBuf {
        root.join(MANIFESTS)
    }

    /// 写下一个对象的当前记录；已有记录被原子替换。
    ///
    /// # Errors
    ///
    /// 目录建不起来、写不进去、fsync 或 rename 失败时返回错误。调用方必须把这次失败当成整次
    /// 写入失败：清单没落盘，分片就找不回来了。
    pub fn save(&self, blob: &BlobId, object: &ManagedObject) -> Result<(), StorageError> {
        let bytes = record::encode(object);
        layout::publish(&self.root, &self.dirs, &self.path(blob), &bytes).map_err(|_| {
            StorageError::Disk {
                reason: "a manifest could not be written and fsynced into place",
            }
        })
    }

    /// 盘上有多少条记录。
    ///
    /// # Errors
    ///
    /// 目录读不出来时返回错误。
    pub fn count(&self) -> Result<usize, StorageError> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(_) => {
                return Err(StorageError::Disk {
                    reason: "the manifest directory could not be read",
                });
            }
        };
        Ok(entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == EXT)
            })
            .count())
    }

    /// 读一个对象的记录；没有就是 `None`。
    ///
    /// # Errors
    ///
    /// 读不出来或字节不合格时返回错误。坏记录不当成「没有记录」：那会让一次损坏静默退回
    /// 「这个对象不存在」。
    pub fn load(&self, blob: &BlobId) -> Result<Option<ManagedObject>, StorageError> {
        let Some(bytes) = layout::read(&self.path(blob)).map_err(|_| StorageError::Disk {
            reason: "a manifest could not be read",
        })?
        else {
            return Ok(None);
        };
        Ok(Some(record::decode(&bytes)?))
    }

    fn path(&self, blob: &BlobId) -> PathBuf {
        self.root.join(format!("{}.{EXT}", hex(blob.as_bytes())))
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}
