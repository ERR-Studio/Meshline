// SPDX-License-Identifier: GPL-3.0-or-later
//! 链客户端接缝（规格「5. 激励层」「初始 coin 发行」）。
//!
//! 账本写在自建链上，而不是中心数据库；框架限定为 Substrate 或 Cosmos SDK 之一，二者选哪个
//! 见规格 §9 第 7 项。因此这里只有 trait：真实的链客户端在 P6 接入 `meshline-node`，本 crate
//! 不绑定任何一个框架的 SDK。

use meshline_core::{BlobId, MessageId};

use crate::{ContributionEvent, IncentiveError};

/// 一次上链被接受后的凭证。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChainReceipt {
    /// 链上的高度，用于之后对账。
    pub height: u64,
}

/// 需要上链留痕的软删除目标（规格 §3、§4：本端隐藏、链上留痕、不做服务端撤回）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TombstoneTarget {
    /// 一条消息。
    Message(MessageId),
    /// 一个已存放的对象。
    Blob(BlobId),
}

/// 自建链客户端。
pub trait ChainClient: Send + Sync {
    /// 把一条贡献事件写入账本。
    ///
    /// # Errors
    ///
    /// 节点未同步或事件被拒绝时返回错误。
    fn submit_contribution(
        &self,
        event: &ContributionEvent,
    ) -> Result<ChainReceipt, IncentiveError>;

    /// 为一次软删除留下链上标记。
    ///
    /// 这个标记只证明「本端隐藏了该内容」，不构成撤回：规格禁止服务端撤回与远程擦除。
    ///
    /// # Errors
    ///
    /// 节点未同步或标记被拒绝时返回错误。
    fn record_tombstone(&self, target: TombstoneTarget) -> Result<ChainReceipt, IncentiveError>;
}
