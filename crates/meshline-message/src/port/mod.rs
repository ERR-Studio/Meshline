// SPDX-License-Identifier: GPL-3.0-or-later
//! 服务接缝：账本与内容存放（规格「3. 消息层」「5. 激励层」「4. 存储层」）。
//!
//! 消息服务不查账本、不假设账本是能查询真相的服务器（C-SM-1）：它只提交记录、拿回凭证。
//! 两个 trait 的入参都是 [`SealedBytes`]——已经过端侧封装的字节。消息层不接明文参数，
//! 因此账本与存储实现从类型上就拿不到明文（C-MSG-3、C-SEC-3）。
//!
//! 真实实现由 `meshline-node` 装配时注入：链客户端实现 [`LedgerPort`]，存储服务实现
//! [`BlobPort`]。本模块同时提供两个内存替身，名字里带 `InMemory`，只用于装配与测试。

mod book;
mod memory;
pub mod types;

pub use book::DeviceBook;
pub use memory::{InMemoryBlobStore, InMemoryLedger};
pub use types::{LedgerAnchor, LedgerRecord, SealedBytes, TombstoneRecord};

use meshline_core::BlobId;

/// 账本接缝的失败原因。
#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    /// 链客户端还没有接上，附上欠账的决策来源。
    #[error("ledger is not wired up yet: pending {pending}")]
    Unavailable {
        /// 欠账的决策来源，例如 `spec §9 item 7`。
        pending: &'static str,
    },
    /// 链拒绝了这条记录。
    #[error("ledger rejected the record: {reason}")]
    Rejected {
        /// 拒绝原因，只能是静态描述。
        reason: &'static str,
    },
}

/// 内容存放接缝的失败原因。
#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    /// 存储服务还没有接上。
    #[error("content store is not wired up yet: pending {pending}")]
    Unavailable {
        /// 欠账的决策来源，例如 `spec §4 storage microservice`。
        pending: &'static str,
    },
    /// 存储服务拒绝了这次存放。
    #[error("content store rejected the blob: {reason}")]
    Rejected {
        /// 拒绝原因，只能是静态描述。
        reason: &'static str,
    },
}

/// 自建链客户端接缝。
///
/// 消息服务只用它做两件事：把封好的字节落账，以及为软删除留一条墓碑。它不做查询，
/// 因为状态机是本端事实，账本不是权威（C-SM-1）。
pub trait LedgerPort: Send + Sync {
    /// 提交一条消息记录，返回落账凭证。
    ///
    /// # Errors
    ///
    /// 节点未同步或链拒绝该记录时返回错误；此时消息停在「本地待上链」。
    fn commit(&self, record: &LedgerRecord) -> Result<LedgerAnchor, LedgerError>;

    /// 为一次软删除写墓碑。它不构成撤回，也不通知任何人删除副本。
    ///
    /// # Errors
    ///
    /// 节点未同步或链拒绝时返回错误。
    fn tombstone(&self, record: &TombstoneRecord) -> Result<LedgerAnchor, LedgerError>;
}

/// 内容存放接缝（附件）。
///
/// 与 `meshline_core::ContentStore` 同形，只是入参被收窄成[`SealedBytes`]：本 crate 不会
/// 把明文交给存储服务（C-STO-2、C-SEC-5）。分片与纠删编码属于 `meshline-storage`，这里只有一个引用。
pub trait BlobPort: Send + Sync {
    /// 存放一段封好的附件密文，返回引用。
    ///
    /// # Errors
    ///
    /// 存放失败时返回错误；实现方不得以明文回退。
    fn put(&self, ciphertext: &SealedBytes) -> Result<BlobId, BlobError>;

    /// 按引用取回附件密文。不存在时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 读取失败时返回错误。
    fn get(&self, id: &BlobId) -> Result<Option<SealedBytes>, BlobError>;
}
