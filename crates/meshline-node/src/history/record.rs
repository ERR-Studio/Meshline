// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条历史记录的线格式：定长头 + 显式长度前缀的正文。
//!
//! 版本字节放在最前面：以后换编码时，旧日志的解码器可以明确拒绝而不是猜。三种记录共用一套
//! 字节布局，读取方按 `kind` 分派——没有「未知 kind 就跳过」，出现未知 kind 说明日志被写坏了，
//! 读取到此为止。
//!
//! 这里不放会话标识：一个文件就是一个会话，文件名已经说明了它。

use meshline_core::{IdentityId, MessageId};
use meshline_message::MessageState;

use crate::error::NodeError;

/// 记录格式的版本。
pub(super) const VERSION: u8 = 1;

pub(super) const KIND_MESSAGE: u8 = 1;
pub(super) const KIND_HIDE: u8 = 2;
pub(super) const KIND_STATE: u8 = 3;

/// 一条消息是谁放进去的。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    /// 本端发出的。
    Outbound,
    /// 收到的。
    Inbound,
}

impl Direction {
    const fn tag(self) -> u8 {
        match self {
            Self::Outbound => 0,
            Self::Inbound => 1,
        }
    }

    const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Outbound),
            1 => Some(Self::Inbound),
            _ => None,
        }
    }
}

/// 日志里的一条记录。日志是追加写的，所以状态推进、软删除也都是新记录，不改旧记录。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Record {
    /// 一条消息进入历史。
    Message {
        /// 本文件内的单调序号。
        seq: u64,
        /// 消息编号。
        id: MessageId,
        /// 谁放进去的。
        direction: Direction,
        /// 发送方身份。本端发出的消息也是本端身份。
        sender: IdentityId,
        /// 创建时间（毫秒）。
        sent_at_ms: u64,
        /// 写入时的状态。
        state: MessageState,
        /// 正文。
        body: Vec<u8>,
    },
    /// 本端软删除：记录不删，只是不再展示。
    Hide {
        /// 本文件内的单调序号。
        seq: u64,
        /// 被隐藏的消息。
        id: MessageId,
    },
    /// 三态状态推进。
    State {
        /// 本文件内的单调序号。
        seq: u64,
        /// 推进的消息。
        id: MessageId,
        /// 推进后的状态。
        state: MessageState,
    },
}

impl Record {
    /// 这条记录的序号。
    #[must_use]
    pub const fn seq(&self) -> u64 {
        match self {
            Self::Message { seq, .. } | Self::Hide { seq, .. } | Self::State { seq, .. } => *seq,
        }
    }
}

pub(super) const fn state_tag(state: MessageState) -> u8 {
    match state {
        MessageState::LocalPendingChain => 0,
        MessageState::OnChainPendingDelivery => 1,
        MessageState::Delivered => 2,
    }
}

pub(super) fn state_of(tag: u8) -> Result<MessageState, NodeError> {
    match tag {
        0 => Ok(MessageState::LocalPendingChain),
        1 => Ok(MessageState::OnChainPendingDelivery),
        2 => Ok(MessageState::Delivered),
        _ => Err(NodeError::Malformed {
            what: "a history record carries an unknown message state",
        }),
    }
}

pub(super) fn take<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    len: usize,
) -> Result<&'a [u8], NodeError> {
    let end = cursor.checked_add(len).ok_or(NodeError::Malformed {
        what: "a history record declares a length past the end of the file",
    })?;
    let slice = bytes.get(*cursor..end).ok_or(NodeError::Malformed {
        what: "a history record is shorter than its own length fields",
    })?;
    *cursor = end;
    Ok(slice)
}

pub(super) fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], NodeError> {
    bytes.try_into().map_err(|_| NodeError::Malformed {
        what: "a history record field is not the width it claims",
    })
}

mod codec;

#[cfg(test)]
mod tests;
