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

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use meshline_core::NodeId;

use super::{accounting::Accounting, layout, scan};
use crate::{
    MAX_SHARD_BYTES, StorageError,
    shard::ShardDigest,
    store::{Held, ShardKey, ShardStore},
};

/// 目录与账本；`Arc` 让阻塞操作能挪到阻塞线程池上。
struct Disk {
    root: PathBuf,
    accounting: Mutex<Accounting>,
}

impl Disk {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Accounting>, StorageError> {
        self.accounting.lock().map_err(|_| StorageError::Internal {
            reason: "the shard accounting lock is poisoned",
        })
    }

    fn write(&self, owner: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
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
        layout::publish(&path, bytes).map_err(step(
            "a shard file could not be written and fsynced into place",
        ))?;
        self.lock()?.record(owner, key, bytes.len() as u64);
        Ok(())
    }

    fn read(&self, owner: &NodeId, key: &ShardKey) -> Result<Option<Vec<u8>>, StorageError> {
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

    fn lose(&self, owner: &NodeId, key: &ShardKey) -> Result<bool, StorageError> {
        let path = layout::shard_path(&self.root, owner, key);
        let removed = layout::remove(&path).map_err(step("a shard file could not be removed"))?;
        self.lock()?.forget(owner, key);
        Ok(removed)
    }
}

/// 一次盘上失败：说出是哪一步坏了，而不是把它混进「对端拒绝」。
fn step(what: &'static str) -> impl Fn(std::io::Error) -> StorageError {
    move |_| StorageError::Disk { reason: what }
}

/// 落盘的分片仓库。
pub struct FileShardStore {
    disk: Arc<Disk>,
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
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(step("the shard directory could not be created"))?;
        scan::sweep_temps(&root).map_err(step("the shard directory could not be swept"))?;
        let accounting =
            Accounting::open(&root).map_err(step("the shard directory could not be read"))?;
        Ok(Self {
            disk: Arc::new(Disk {
                root,
                accounting: Mutex::new(accounting),
            }),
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
        let disk = Arc::clone(&self.disk);
        let (node, key, bytes) = (*node, *key, bytes.to_vec());
        tokio::task::spawn_blocking(move || disk.write(&node, &key, &bytes))
            .await
            .map_err(|_| StorageError::Internal {
                reason: "the shard write task was cancelled before it finished",
            })?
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

    fn survives_restart(&self) -> bool {
        true
    }

    fn held(&self, owner: &NodeId) -> Option<Held> {
        self.disk
            .lock()
            .ok()
            .map(|accounting| accounting.held(owner))
    }

    fn holds_durably(&self, owner: &NodeId, key: &ShardKey) -> bool {
        self.disk
            .lock()
            .map(|accounting| accounting.holds(owner, key))
            .unwrap_or(false)
    }
}
