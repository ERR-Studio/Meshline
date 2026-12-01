// SPDX-License-Identifier: GPL-3.0-or-later
//! 三种会话共用的一个模型，以及整个 crate 唯一的权限矩阵。
//!
//! 成员（私聊与群组）与订阅者（Channel）分开记录：订阅者不在成员之列，因此不会通过
//! 「是不是成员」这条路径拿到任何发布能力。判断集中在 [`Conversation::allows`] 一张表里。

use std::collections::BTreeSet;

use meshline_core::IdentityId;

use crate::error::MessageError;

pub mod kind;
pub mod permission;
pub mod scope;

pub use kind::ConversationKind;
pub use permission::{Permission, Publisher, Role};
pub use scope::ReceivedScope;

/// 一个会话：类型、所有者与参与者。
///
/// 三种会话共用这一个结构，成员与订阅者分开记录：订阅者不在成员之列，因此不会通过
/// 「是不是成员」这条路径拿到任何发布能力。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Conversation {
    kind: ConversationKind,
    owner: Option<IdentityId>,
    members: BTreeSet<IdentityId>,
    subscribers: BTreeSet<IdentityId>,
}

impl Conversation {
    /// 建立一个私聊会话。私聊没有所有者，管理动作一律不允许。
    #[must_use]
    pub fn direct(a: IdentityId, b: IdentityId) -> Self {
        Self {
            kind: ConversationKind::Direct,
            owner: None,
            members: [a, b].into_iter().collect(),
            subscribers: BTreeSet::new(),
        }
    }

    /// 建立一个群组会话。`owner` 是掌握群主密钥的身份，必须在成员之列。
    #[must_use]
    pub fn group(owner: IdentityId, members: impl IntoIterator<Item = IdentityId>) -> Self {
        let mut members: BTreeSet<_> = members.into_iter().collect();
        members.insert(owner);
        Self {
            kind: ConversationKind::Group,
            owner: Some(owner),
            members,
            subscribers: BTreeSet::new(),
        }
    }

    /// 建立一个 Channel 会话。订阅者只收不发。
    #[must_use]
    pub fn channel(owner: IdentityId, subscribers: impl IntoIterator<Item = IdentityId>) -> Self {
        Self {
            kind: ConversationKind::Channel,
            owner: Some(owner),
            members: [owner].into_iter().collect(),
            subscribers: subscribers.into_iter().collect(),
        }
    }

    /// 会话类型。
    #[must_use]
    pub const fn kind(&self) -> ConversationKind {
        self.kind
    }

    /// 会话所有者；私聊没有所有者。
    #[must_use]
    pub const fn owner(&self) -> Option<IdentityId> {
        self.owner
    }

    /// 遍历成员（Channel 场景下只有所有者）。
    pub fn members(&self) -> impl Iterator<Item = &IdentityId> {
        self.members.iter()
    }

    /// 遍历订阅者。
    pub fn subscribers(&self) -> impl Iterator<Item = &IdentityId> {
        self.subscribers.iter()
    }

    /// 一个身份在这个会话里的位置。
    #[must_use]
    pub fn role_of(&self, actor: &IdentityId) -> Role {
        if self.owner.as_ref() == Some(actor) {
            return Role::Owner;
        }
        if self.members.contains(actor) {
            return Role::Member;
        }
        if self.subscribers.contains(actor) {
            return Role::Subscriber;
        }
        Role::Outsider
    }

    /// **权限矩阵**：三种会话 × 三种动作 × 四种位置，就是这一张表。
    ///
    /// 表的每一行都对应规格里的一句话，行外的组合一律 `false`——没有隐藏的默认放行。
    #[must_use]
    pub fn allows(&self, actor: &IdentityId, permission: Permission) -> bool {
        let role = self.role_of(actor);
        match (self.kind, permission, role) {
            // 「私聊双方都可发送」；私聊没有管理动作。
            (ConversationKind::Direct, Permission::Publish, Role::Member) => true,
            (ConversationKind::Direct, Permission::Receive, Role::Member) => true,
            // 「群组成员可在群内发送」「群管理由群主密钥授权」。
            (ConversationKind::Group, Permission::Publish, Role::Member | Role::Owner) => true,
            (ConversationKind::Group, Permission::Manage, Role::Owner) => true,
            (ConversationKind::Group, Permission::Receive, Role::Member | Role::Owner) => true,
            // 「Channel 仅所有者可发布，订阅者没有回复入口」。
            (ConversationKind::Channel, Permission::Publish, Role::Owner) => true,
            (ConversationKind::Channel, Permission::Manage, Role::Owner) => true,
            (ConversationKind::Channel, Permission::Receive, Role::Owner | Role::Subscriber) => {
                true
            }
            _ => false,
        }
    }

    /// 该身份能否在这个会话里发布消息。
    #[must_use]
    pub fn may_publish(&self, actor: &IdentityId) -> bool {
        self.allows(actor, Permission::Publish)
    }

    /// 该身份能否执行管理动作。
    #[must_use]
    pub fn may_manage(&self, actor: &IdentityId) -> bool {
        self.allows(actor, Permission::Manage)
    }

    /// 按权限矩阵签发发布凭证。发送句柄只能由这份凭证构造。
    ///
    /// # Errors
    ///
    /// 权限矩阵不放行时返回 [`MessageError::NotPermitted`]。
    pub fn publisher(&self, actor: IdentityId) -> Result<Publisher, MessageError> {
        if !self.may_publish(&actor) {
            return Err(MessageError::NotPermitted {
                actor,
                kind: self.kind,
                action: Permission::Publish,
            });
        }
        Ok(Publisher::new(self.kind, actor))
    }

    /// 群组成员名单的直接视图，供测试与装配核对矩阵结果。
    #[must_use]
    pub fn is_member(&self, actor: &IdentityId) -> bool {
        self.members.contains(actor)
    }

    /// 会话内全部收件身份：成员加订阅者，不含所有者之外的特例。
    #[must_use]
    pub fn recipients(&self) -> Vec<IdentityId> {
        self.members
            .iter()
            .chain(self.subscribers.iter())
            .copied()
            .collect()
    }
}
