// SPDX-License-Identifier: GPL-3.0-or-later
//! 群：成员名单、群名，以及由群主密钥授权的三类管理动作。
//!
//! 授权不是「调用方说自己是谁」，而是「记录上带着群主密钥的签名」：管理动作先生成一条
//! [`GroupRecord`]，由群主身份密钥签名；任何一端应用它时都用群主公钥验签，并且记录里的群
//! 标识必须与本地群一致。成员拿不到群主密钥，因此签不出能通过校验的记录。

use meshline_core::IdentityId;
use meshline_crypto::{GroupId, Identity, IdentityPublic};

use crate::conversation::Conversation;
use crate::error::MessageError;

pub mod record;
mod replay;
mod wire;

pub use record::{GroupRecord, ManagementOp};

use record::{conversation_with, hex};

/// 一个群：标识、会话（成员名单在这里）与群名。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Group {
    id: GroupId,
    conversation: Conversation,
    name: String,
    revision: u64,
}

impl Group {
    /// 建立一个群。群标识由群主公钥与群名派生，群主自动成为成员。
    #[must_use]
    pub fn create(
        owner: &IdentityPublic,
        name: &str,
        members: impl IntoIterator<Item = IdentityId>,
    ) -> Self {
        Self {
            id: GroupId::derive(owner, name),
            conversation: Conversation::group(owner.id(), members),
            name: name.to_owned(),
            revision: 1,
        }
    }

    /// 群标识。
    #[must_use]
    pub const fn id(&self) -> GroupId {
        self.id
    }

    /// 群名。
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 当前版本。每应用一条管理记录加一。
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// 会话模型（成员名单与权限矩阵）。
    #[must_use]
    pub const fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    /// 群主身份。
    #[must_use]
    pub fn owner(&self) -> IdentityId {
        // 群组会话在构造时一定带所有者；这里不会落到 `None`。
        self.conversation
            .owner()
            .unwrap_or_else(|| IdentityId::from_bytes([0; IdentityId::LEN]))
    }

    /// 签发一条「增加成员」记录。只有群主密钥签得出能通过校验的记录。
    ///
    /// # Errors
    ///
    /// 交出的密钥不是群主时返回 [`MessageError::WrongGroupOwner`]。
    pub fn add_member(
        &self,
        owner: &Identity,
        member: IdentityId,
        issued_at_ms: u64,
    ) -> Result<GroupRecord, MessageError> {
        self.sign(owner, ManagementOp::Add(member), issued_at_ms)
    }

    /// 签发一条「删除成员」记录。
    ///
    /// # Errors
    ///
    /// 交出的密钥不是群主时返回 [`MessageError::WrongGroupOwner`]。
    pub fn remove_member(
        &self,
        owner: &Identity,
        member: IdentityId,
        issued_at_ms: u64,
    ) -> Result<GroupRecord, MessageError> {
        self.sign(owner, ManagementOp::Remove(member), issued_at_ms)
    }

    /// 签发一条「修改群名」记录。
    ///
    /// # Errors
    ///
    /// 交出的密钥不是群主时返回 [`MessageError::WrongGroupOwner`]。
    pub fn rename(
        &self,
        owner: &Identity,
        name: &str,
        issued_at_ms: u64,
    ) -> Result<GroupRecord, MessageError> {
        self.sign(owner, ManagementOp::Rename(name.to_owned()), issued_at_ms)
    }

    /// 应用一条管理记录：验签通过才改本端状态。
    ///
    /// 任何一端都可以调用它——群主自己、别的成员、或刚被拉进来的新成员。
    ///
    /// # Errors
    ///
    /// 记录不是群主签的、属于别的群，或动作违反群规则（例如删除群主）时返回错误。
    pub fn apply(
        &mut self,
        record: &GroupRecord,
        owner: &IdentityPublic,
    ) -> Result<(), MessageError> {
        if owner.id() != self.owner() {
            return Err(MessageError::WrongGroupOwner {
                group: self.group_label(),
                owner: self.owner(),
                actor: owner.id(),
            });
        }
        record.verify(owner, self.id)?;
        if record.revision() != self.revision + 1 {
            return Err(MessageError::StaleGroupRecord {
                group: self.group_label(),
                expected: self.revision + 1,
                got: record.revision(),
            });
        }
        match record.op() {
            ManagementOp::Add(member) => {
                self.conversation = conversation_with(&self.conversation, Some(*member), None);
            }
            ManagementOp::Remove(member) => {
                if *member == self.owner() {
                    return Err(MessageError::WrongGroupOwner {
                        group: self.group_label(),
                        owner: self.owner(),
                        actor: *member,
                    });
                }
                self.conversation = conversation_with(&self.conversation, None, Some(*member));
            }
            ManagementOp::Rename(name) => self.name = name.clone(),
        }
        self.revision = record.revision();
        Ok(())
    }

    fn group_label(&self) -> String {
        hex(&self.id)
    }

    fn sign(
        &self,
        owner: &Identity,
        op: ManagementOp,
        issued_at_ms: u64,
    ) -> Result<GroupRecord, MessageError> {
        if owner.id() != self.owner() {
            return Err(MessageError::WrongGroupOwner {
                group: self.group_label(),
                owner: self.owner(),
                actor: owner.id(),
            });
        }
        let mut record = GroupRecord::unsigned(self.id, self.revision + 1, op, issued_at_ms);
        record.set_signature(owner.sign(&record.payload()));
        Ok(record)
    }
}
