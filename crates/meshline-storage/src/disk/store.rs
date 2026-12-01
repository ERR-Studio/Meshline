// SPDX-License-Identifier: GPL-3.0-or-later
//! 盘上分片仓库：一个分片一个文件，写入原子发布，重启之后还在。
//!
//! 三道边界在这里：
//!
//! - **落盘才算数**。`put` 在临时名上写完、`fsync`、`rename`、再 `fsync` 目录之后才返回
//!   `Ok`；任何一步失败都返回 [`StorageError::Disk`]，绝不把一次没落盘的写入说成成功。
//! - **半截文件不是分片**。读者只按最终文件名找分片，临时名从来不被打开；即使有人把一段
//!   截断的字节塞进最终文件名，取回时的摘要核对也会把它判成损坏而不是「那一片」。
//! - **不覆盖别人的字节**。同一个键上已经有**不同**的字节时明确拒绝；相同的字节是幂等重发。
//!
//! 这块做的是阻塞 IO。调用方负责把它挪出投递循环：节点把承接别人的分片交给有界服务池，
//! 自己的写入走存储搬运线程。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use meshline_core::NodeId;

use super::{
    core::{Disk, step},
    layout,
};
use crate::{
    StorageError,
    shard::ShardDigest,
    store::{Held, ShardKey, ShardStore},
};

/// 落盘的分片仓库。
pub struct FileShardStore {
    disk: Arc<Disk>,
    /// 每个键一把锁：检查「这个键上有没有别的字节」和发布必须在同一段临界区里，否则两个并发
    /// 的存放会都看到空位、都发布成功，后一个 rename 抹掉前一个已经回过「收下了」的字节。
    keys: Mutex<BTreeMap<ShardKey, Arc<tokio::sync::Mutex<()>>>>,
}

impl FileShardStore {
    /// 打开（或新建）一个根目录，并按盘上的事实重建配额账本。
    ///
    /// 打开时顺手清掉上一次崩溃留下的临时文件：它们本来就不是分片。
    ///
    /// # Errors
    ///
    /// 目录建不起来或读不出来时返回错误。
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StorageError> {
        Ok(Self {
            disk: Arc::new(Disk::open(root.into())?),
            keys: Mutex::new(BTreeMap::new()),
        })
    }

    /// 根目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.disk.root
    }

    /// 盘上一共存了多少片。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn len(&self) -> Result<usize, StorageError> {
        Ok(self.disk.lock()?.shards())
    }

    /// 一片都没有。
    ///
    /// # Errors
    ///
    /// 账本锁被毒化时返回错误。
    pub fn is_empty(&self) -> Result<bool, StorageError> {
        Ok(self.disk.lock()?.shards() == 0)
    }

    /// 删掉一个分片文件，模拟一个节点丢失了它。这是本地故障注入，不是远程擦除接口。
    ///
    /// # Errors
    ///
    /// 文件删不掉或账本锁被毒化时返回错误。
    pub fn lose(&self, owner: &NodeId, key: &ShardKey) -> Result<bool, StorageError> {
        self.disk.lose(owner, key)
    }

    /// 取这个键的锁（没有就建一把），键表的条目在最后一个持有者离开时回收。
    fn key_lock(&self, key: &ShardKey) -> Result<Arc<tokio::sync::Mutex<()>>, StorageError> {
        let mut keys = self.keys.lock().map_err(|_| StorageError::Internal {
            reason: "the shard key lock table is poisoned",
        })?;
        Ok(Arc::clone(keys.entry(*key).or_default()))
    }

    fn release_key(&self, key: &ShardKey, lock: &Arc<tokio::sync::Mutex<()>>) {
        let Ok(mut keys) = self.keys.lock() else {
            return;
        };
        // 判定与移除必须在同一把表锁里：先看计数、再取锁的话，中间可以有人刚把同一把锁克隆走，
        // 而条目已经被删掉——下一个人就会建一把新的，两个人同时写同一个键。
        // 表里那份 + 本端这份 = 2 说明没有别人握着。
        let lone = keys.get(key).is_some_and(|entry| Arc::ptr_eq(entry, lock))
            && Arc::strong_count(lock) <= 2;
        if lone {
            keys.remove(key);
        }
    }

    /// 翻转一个分片文件里的一个字节，模拟落盘损坏。
    ///
    /// # Errors
    ///
    /// 分片不存在、读不回来或写不回去时返回错误。
    pub fn flip_byte(
        &self,
        owner: &NodeId,
        key: &ShardKey,
        offset: usize,
    ) -> Result<(), StorageError> {
        let path = layout::shard_path(&self.disk.root, owner, key);
        let mut bytes = layout::read(&path)
            .map_err(step("a shard file could not be read"))?
            .ok_or(StorageError::Store {
                reason: "shard is not present on that node",
            })?;
        if bytes.is_empty() {
            return Err(StorageError::Store {
                reason: "shard is empty",
            });
        }
        let slot = offset % bytes.len();
        bytes[slot] ^= 0x01;
        std::fs::write(&path, &bytes).map_err(step("a shard file could not be rewritten"))
    }
}

#[async_trait]
impl ShardStore for FileShardStore {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        let lock = self.key_lock(key)?;
        let result = {
            let _held = lock.lock().await;
            let disk = Arc::clone(&self.disk);
            let (node, key, bytes) = (*node, *key, bytes.to_vec());
            tokio::task::spawn_blocking(move || disk.write(&node, &key, &bytes))
                .await
                .map_err(|_| StorageError::Internal {
                    reason: "the shard write task was cancelled before it finished",
                })?
        };
        self.release_key(key, &lock);
        result
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        _shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let disk = Arc::clone(&self.disk);
        let (node, key) = (*node, *key);
        let found = tokio::task::spawn_blocking(move || disk.read(&node, &key))
            .await
            .map_err(|_| StorageError::Internal {
                reason: "the shard read task was cancelled before it finished",
            })??;
        match found {
            Some(bytes) if expected.matches(&bytes) => Ok(Some(bytes)),
            // 截断、串写、位翻转：盘上这一段不是清单里那一片，读取路径必须按损坏处理。
            Some(_) => Err(StorageError::DigestMismatch { index: key.index }),
            None => Ok(None),
        }
    }

    fn survives_power_loss(&self) -> bool {
        // 分片文件本身写完之后 `sync_all`，进程重启这一档两台都做得到；签不出去的那一档是**断电**。
        // Unix 的发布路径以 `fsync 目录` 收尾，目录项确实落了盘，所以答真。
        //
        // Windows 上没有受支持的等价操作（`disk/layout.rs` 的 `sync_dir` 说明了原因），那边的目录
        // 项可能还在缓存里。既然 `durable` 的含义是「掉电之后还在」，那边就答假：Windows 节点因此在
        // 回执里签 `durable: false`，读这份声明的人（配额、修复、将来的放置）看到的都是它真实的
        // 能力，而不是它其实给不出的那个保证。来由见 `docs/PROJECT-CONSTRAINTS.md` B15。
        cfg!(unix)
    }

    fn held(&self, owner: &NodeId) -> Option<Held> {
        self.disk
            .lock()
            .ok()
            .map(|accounting| accounting.held(owner))
    }

    fn holds_durably(&self, owner: &NodeId, key: &ShardKey) -> bool {
        // 「还在」不够：这一片要算持久，仓库自己得先答得出「掉电之后还在」。
        self.survives_power_loss()
            && self
                .disk
                .lock()
                .map(|accounting| accounting.holds(owner, key))
                .unwrap_or(false)
    }
}
