// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话内的位置、可做的动作，以及发布凭证。

use meshline_core::IdentityId;

use super::ConversationKind;

/// 一个身份在当前会话里的位置。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// 掌握会话所有者密钥的一方（群主或 Channel 所有者）。
    Owner,
    /// 私聊或群组的成员。
    Member,
    /// Channel 的订阅者：能收，不在成员之列。
    Subscriber,
    /// 与会话无关的身份。
    Outsider,
}

/// 会话内可以做的动作。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Permission {
    /// 发布消息。
    Publish,
    /// 执行群管理（增删成员、改群名）或 Channel 的订阅管理。
    Manage,
    /// 接收消息。
    Receive,
}

/// 发布凭证：字段私有，只能由 [`Conversation::publisher`] 按权限矩阵签发。
///
/// 发送句柄（[`crate::Outbound`]）要求先有这份凭证，所以「谁能发」在类型上就固定成了
/// 「谁能拿到凭证」，而凭证的唯一来源是那张权限矩阵。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Publisher {
    kind: ConversationKind,
    actor: IdentityId,
}

impl Publisher {
    /// 按权限矩阵签发的凭证只能这样构造。
    pub(crate) const fn new(kind: ConversationKind, actor: IdentityId) -> Self {
        Self { kind, actor }
    }

    /// 凭证对应的会话类型。
    #[must_use]
    pub const fn kind(&self) -> ConversationKind {
        self.kind
    }

    /// 凭证对应的发布者。
    #[must_use]
    pub const fn actor(&self) -> IdentityId {
        self.actor
    }
}
