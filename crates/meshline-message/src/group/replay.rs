// SPDX-License-Identifier: GPL-3.0-or-later
//! 重放：把群主签发的记录流还原成一个群。成员加入时用它补齐状态。
//!
//! 重放不信任顺序之外的任何东西：群名必须派生出这个群标识，记录版本必须严格 +1，签名必须对得上。

use meshline_crypto::{GroupId, IdentityPublic};

use crate::error::MessageError;

use super::{
    Group,
    record::{GroupRecord, hex},
};

impl Group {
    /// 由群名与群主签发的一串记录重放出一个群。
    ///
    /// 群主把同一个群的记录交给成员时，接收方需要知道群名：群标识由群主公钥与群名派生，而记录
    /// 流里第一条就是「本地版本 + 1」，创建本身不是一条记录。因此群名单独给出，并在重放之前先核对
    /// 「这个名字确实派生出这个群标识」——名字与记录对不上就拒绝，而不是建出一个半成品群。
    ///
    /// # Errors
    ///
    /// 群名派生不出该群标识、记录版本不连续、签名不符或动作违反群规则时返回错误。
    pub fn replay(
        owner: &IdentityPublic,
        name: &str,
        records: &[GroupRecord],
    ) -> Result<Self, MessageError> {
        let mut group = Self::create(owner, name, []);
        let expected = GroupId::derive(owner, name);
        for record in records {
            if record.group() != expected {
                return Err(MessageError::WrongGroupOwner {
                    group: hex(&record.group()),
                    owner: owner.id(),
                    actor: owner.id(),
                });
            }
            group.apply(record, owner)?;
        }
        Ok(group)
    }
}
