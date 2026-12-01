// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录型接缝：把内存账本与内容存放包一层，好让测试在事后读回它们看到了什么。

use std::sync::Arc;

use meshline_core::BlobId;
use meshline_message::{
    BlobError, BlobPort, InMemoryBlobStore, InMemoryLedger, LedgerAnchor, LedgerError, LedgerPort,
    LedgerRecord, SealedBytes, TombstoneRecord,
};

/// 共享账本：同一个 `InMemoryLedger` 既被服务用，也能在测试里读。
pub struct SharedLedger(pub Arc<InMemoryLedger>);

impl LedgerPort for SharedLedger {
    fn commit(&self, record: &LedgerRecord) -> Result<LedgerAnchor, LedgerError> {
        self.0.commit(record)
    }

    fn tombstone(&self, record: &TombstoneRecord) -> Result<LedgerAnchor, LedgerError> {
        self.0.tombstone(record)
    }
}

/// 共享内容存放。
pub struct SharedBlobs(pub Arc<InMemoryBlobStore>);

impl BlobPort for SharedBlobs {
    fn put(&self, ciphertext: &SealedBytes) -> Result<BlobId, BlobError> {
        self.0.put(ciphertext)
    }

    fn get(&self, id: &BlobId) -> Result<Option<SealedBytes>, BlobError> {
        self.0.get(id)
    }
}
