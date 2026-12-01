// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条由群主签名的群管理记录：动作、群标识、签发时刻与签名。

use std::fmt;

use meshline_core::IdentityId;
use meshline_crypto::{GroupId, IdentityPublic};

use crate::conversation::Conversation;
use crate::error::MessageError;

/// 群管理动作。规格只允许这三类，多一层管理员或公开群发现不在本期范围（C-GRP-5）。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ManagementOp {
    /// 增加成员。
    Add(IdentityId),
    /// 删除成员。
    Remove(IdentityId),
    /// 修改群名。
    Rename(String),
}

impl ManagementOp {
    const fn tag(&self) -> u8 {
        match self {
            Self::Add(_) => 1,
            Self::Remove(_) => 2,
            Self::Rename(_) => 3,
        }
    }
}

/// 一条由群主签名后的群管理记录。
///
/// 记录带 `revision`：群主每签一条就写「当前版本 + 1」，应用方只接受正好是「本地版本 + 1」的
/// 记录。没有这个序号，一条旧的「加人」记录可以被无限重放，把已经移除的成员重新加回来——
/// 签名和群标识都还是对的。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GroupRecord {
    pub(super) group: GroupId,
    pub(super) revision: u64,
    pub(super) op: ManagementOp,
    pub(super) issued_at_ms: u64,
    pub(super) signature: [u8; 64],
}

impl GroupRecord {
    /// 组装一条尚未签名的记录。
    pub(crate) const fn unsigned(
        group: GroupId,
        revision: u64,
        op: ManagementOp,
        issued_at_ms: u64,
    ) -> Self {
        Self {
            group,
            revision,
            op,
            issued_at_ms,
            signature: [0; 64],
        }
    }

    /// 这条记录应用之后的群版本。
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// 写入群主签名。只有 [`crate::group::Group`] 在持有群主密钥时调用。
    pub(crate) const fn set_signature(&mut self, signature: [u8; 64]) {
        self.signature = signature;
    }

    /// 所属群。
    #[must_use]
    pub const fn group(&self) -> GroupId {
        self.group
    }

    /// 管理动作。
    #[must_use]
    pub const fn op(&self) -> &ManagementOp {
        &self.op
    }

    /// 签发时刻（端侧时钟，毫秒）。它是签名的一部分，但排序只认 [`Self::revision`]：
    /// 端侧时钟不可信，拿它排序等于把重放判据交给发送方。
    #[must_use]
    pub const fn issued_at_ms(&self) -> u64 {
        self.issued_at_ms
    }

    /// 用群主公钥校验签名。
    ///
    /// # Errors
    ///
    /// 签名与记录不符时返回 [`MessageError::Crypto`]；记录属于别的群时返回
    /// [`MessageError::WrongGroupOwner`]。
    pub fn verify(&self, owner: &IdentityPublic, group: GroupId) -> Result<(), MessageError> {
        if self.group != group {
            return Err(MessageError::WrongGroupOwner {
                group: hex(&group),
                owner: owner.id(),
                actor: owner.id(),
            });
        }
        owner.verify(&self.payload(), &self.signature)?;
        Ok(())
    }

    /// 待签名的规范编码：版本、群标识、动作标签、动作参数、签发时刻。
    pub(crate) fn payload(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(1);
        out.extend_from_slice(self.group.as_bytes());
        out.extend_from_slice(&self.revision.to_be_bytes());
        out.push(self.op.tag());
        match &self.op {
            ManagementOp::Add(member) | ManagementOp::Remove(member) => {
                out.extend_from_slice(member.as_bytes());
            }
            ManagementOp::Rename(name) => {
                let bytes = name.as_bytes();
                out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                out.extend_from_slice(bytes);
            }
        }
        out.extend_from_slice(&self.issued_at_ms.to_be_bytes());
        out
    }
}

pub(super) fn malformed(what: &'static str) -> MessageError {
    MessageError::Crypto(meshline_crypto::CryptoError::Malformed { what })
}

/// 在既有成员名单上增加或删除一个身份，其余不变。
pub(crate) fn conversation_with(
    conversation: &Conversation,
    add: Option<IdentityId>,
    remove: Option<IdentityId>,
) -> Conversation {
    let mut members: Vec<IdentityId> = conversation.members().copied().collect();
    if let Some(member) = add {
        members.push(member);
    }
    if let Some(member) = &remove {
        members.retain(|existing| existing != member);
    }
    let owner = conversation
        .owner()
        .unwrap_or_else(|| IdentityId::from_bytes([0; IdentityId::LEN]));
    Conversation::group(owner, members)
}

pub(crate) fn hex(id: &GroupId) -> String {
    let mut text = String::with_capacity(64);
    for byte in id.as_bytes() {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

impl fmt::Display for ManagementOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Add(member) => write!(f, "add {member}"),
            Self::Remove(member) => write!(f, "remove {member}"),
            Self::Rename(name) => write!(f, "rename to {name}"),
        }
    }
}
