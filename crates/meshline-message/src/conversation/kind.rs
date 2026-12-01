// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话类型：规格只支持三种，不得新增（C-CONV-1）。

use std::fmt;

use crate::error::MessageError;

/// 规格支持的会话类型。恰好三种，不得新增（C-CONV-1）。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum ConversationKind {
    /// 一对一会话：双方都能发。
    Direct,
    /// 多成员会话：成员都能发，群主密钥管理成员与群名。
    Group,
    /// 单向广播会话：只有所有者能发，订阅者只收。
    Channel,
}

impl ConversationKind {
    /// 全部会话类型，顺序与规格列举一致。
    pub const ALL: [Self; 3] = [Self::Direct, Self::Group, Self::Channel];

    /// 线上标签。
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::Direct => 0,
            Self::Group => 1,
            Self::Channel => 2,
        }
    }

    /// 由线上标签还原。
    ///
    /// # Errors
    ///
    /// 标签不是三种之一时返回 [`MessageError::UnknownConversationKind`]。
    pub fn from_tag(tag: u8) -> Result<Self, MessageError> {
        match tag {
            0 => Ok(Self::Direct),
            1 => Ok(Self::Group),
            2 => Ok(Self::Channel),
            other => Err(MessageError::UnknownConversationKind { tag: other }),
        }
    }
}

impl fmt::Display for ConversationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Direct => "direct",
            Self::Group => "group",
            Self::Channel => "channel",
        };
        f.write_str(label)
    }
}
