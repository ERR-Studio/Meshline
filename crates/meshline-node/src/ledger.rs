// SPDX-License-Identifier: GPL-3.0-or-later
//! 账本接缝的当前实现：内存替身 + 观测记录。
//!
//! **这一整个文件就是替换点。** 自建链客户端还没合入（P6，ADR-0008），所以消息服务背后的
//! `LedgerPort` 接缝先由 `meshline-message` 自带的内存替身顶上。链客户端落地后，把这个文件换成
//! 对 `meshline-incentive` 的调用即可：trait 不变，消息服务、服务循环与端到端测试都不用改。
//!
//! 节点同时记下接缝看到过的每一段字节，端到端测试据此断言账本侧只有密文。

use std::sync::Mutex;

use meshline_message::{
    InMemoryLedger, LedgerAnchor, LedgerError, LedgerPort, LedgerRecord, TombstoneRecord,
};

/// 接在 [`LedgerPort`] 后面的内存账本，记录它看到的全部字节。
#[derive(Default)]
pub struct EmbeddedLedger {
    inner: InMemoryLedger,
    frames: Mutex<Vec<Vec<u8>>>,
    tombstones: Mutex<usize>,
}

impl EmbeddedLedger {
    /// 建一个空账本。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 接缝收到过的全部记录帧。
    #[must_use]
    pub fn observed_frames(&self) -> Vec<Vec<u8>> {
        self.frames
            .lock()
            .map(|frames| frames.clone())
            .unwrap_or_default()
    }

    /// 收过多少条墓碑记录。
    #[must_use]
    pub fn tombstone_count(&self) -> usize {
        self.tombstones.lock().map(|count| *count).unwrap_or(0)
    }
}

impl LedgerPort for EmbeddedLedger {
    fn commit(&self, record: &LedgerRecord) -> Result<LedgerAnchor, LedgerError> {
        if let Ok(mut frames) = self.frames.lock() {
            for frame in record.frames() {
                frames.push(frame.as_bytes().to_vec());
            }
        }
        self.inner.commit(record)
    }

    fn tombstone(&self, record: &TombstoneRecord) -> Result<LedgerAnchor, LedgerError> {
        if let Ok(mut count) = self.tombstones.lock() {
            *count += 1;
        }
        self.inner.tombstone(record)
    }
}

/// 递给消息服务的句柄：让节点自己也能看到接缝收到了什么。
pub struct LedgerHandle(pub std::sync::Arc<EmbeddedLedger>);

impl LedgerPort for LedgerHandle {
    fn commit(&self, record: &LedgerRecord) -> Result<LedgerAnchor, LedgerError> {
        self.0.commit(record)
    }

    fn tombstone(&self, record: &TombstoneRecord) -> Result<LedgerAnchor, LedgerError> {
        self.0.tombstone(record)
    }
}
