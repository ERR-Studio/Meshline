// SPDX-License-Identifier: GPL-3.0-or-later
//! 两个内存替身：`InMemoryLedger` 与 `InMemoryBlobStore`。
//!
//! 它们不是网络、不是链、不是存储服务，只在装配与测试里顶替 [`super::LedgerPort`] 与
//! [`super::BlobPort`]。名字里带 `InMemory` 是为了让任何调用点一眼看出它不对应真实组件：
//! 生产装配必须换成链客户端与存储服务。
//!
//! 两者都会原样记下收到的字节，因此也可以当作「记录型替身」来断言账本与存储只见到密文。

use std::collections::BTreeMap;
use std::sync::Mutex;

use meshline_core::BlobId;
use meshline_crypto::digest;

use super::{
    BlobError, BlobPort, LedgerAnchor, LedgerError, LedgerPort, LedgerRecord, SealedBytes,
    TombstoneRecord,
};

/// 内存账本：把每条记录与墓碑按高度记下来。
#[derive(Debug, Default)]
pub struct InMemoryLedger {
    commits: Mutex<Vec<Vec<SealedBytes>>>,
    tombstones: Mutex<Vec<[u8; 32]>>,
}

impl InMemoryLedger {
    /// 建立一本空账本。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 已经落账的全部记录，按提交顺序；每条记录是它的若干段封好字节。
    #[must_use]
    pub fn commits(&self) -> Vec<Vec<SealedBytes>> {
        // 锁中毒只可能来自另一个线程的 panic，而它已经让测试失败；这里取回内部值即可。
        self.commits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// 已经落下的全部墓碑标记。
    #[must_use]
    pub fn tombstones(&self) -> Vec<[u8; 32]> {
        self.tombstones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl LedgerPort for InMemoryLedger {
    fn commit(&self, record: &LedgerRecord) -> Result<LedgerAnchor, LedgerError> {
        let mut commits = self
            .commits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        commits.push(record.frames().to_vec());
        Ok(LedgerAnchor::new(commits.len() as u64))
    }

    fn tombstone(&self, record: &TombstoneRecord) -> Result<LedgerAnchor, LedgerError> {
        let mut tombstones = self
            .tombstones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tombstones.push(*record.marker());
        Ok(LedgerAnchor::new(tombstones.len() as u64))
    }
}

/// 内存内容存放：按引用存封好的附件密文。
#[derive(Debug, Default)]
pub struct InMemoryBlobStore {
    blobs: Mutex<BTreeMap<BlobId, SealedBytes>>,
}

impl InMemoryBlobStore {
    /// 建立一个空存放。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 已经存进来的全部字节，按存放顺序。
    #[must_use]
    pub fn puts(&self) -> Vec<SealedBytes> {
        self.blobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }
}

impl BlobPort for InMemoryBlobStore {
    fn put(&self, ciphertext: &SealedBytes) -> Result<BlobId, BlobError> {
        // 引用由内容摘要决定：同一段密文重复存放落到同一个引用上。
        let id =
            BlobId::from_bytes(*digest("meshline.blob.id.v1", &[ciphertext.as_bytes()]).as_bytes());
        self.blobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, ciphertext.clone());
        Ok(id)
    }

    fn get(&self, id: &BlobId) -> Result<Option<SealedBytes>, BlobError> {
        Ok(self
            .blobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
            .cloned())
    }
}
