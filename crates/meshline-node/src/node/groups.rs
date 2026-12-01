// SPDX-License-Identifier: GPL-3.0-or-later
//! 群在本端的样子：群状态、群主公钥、群主签发过的全部记录，以及本端自己的发送链。
//!
//! 记录是群的唯一真相：群主每签一条就广播一条，成员按版本号接上。把整串记录留着有两个用处——
//! 新成员加入时补齐状态，以及让「同一条记录被转发两次」变成幂等的跳过而不是错。

use meshline_core::IdentityId;
use meshline_crypto::{GroupId, IdentityPublic, SenderKey};
use meshline_message::{Group, GroupRecord};

/// 本端持有的一个群。
pub(crate) struct HeldGroup {
    /// 群状态：群名、成员名单与版本。
    pub(crate) group: Group,
    /// 群主公钥。记录一律用它验签，成员名单也一样。
    pub(crate) owner: IdentityPublic,
    /// 建群时的群名。群标识由群主公钥与它派生，改名之后标识不变——广播记录时要带上的是这个名字，
    /// 不是当前群名，否则接收方按新名字派生出另一个标识，记录会被当成「属于别的群」。
    pub(crate) anchor: String,
    /// 群主签发过的记录，按版本升序。
    pub(crate) records: Vec<GroupRecord>,
    /// 本端的发送链。发送时借出去，发完放回来。
    pub(crate) key: Option<SenderKey>,
    /// 这条发送链的纪元。链本身不落盘，纪元落盘：重启之后要发一条**更大**纪元的新链，否则成员那边
    /// 按「只接受前进」的规则把同号的新链当旧的丢掉。
    pub(crate) epoch: u32,
}

/// 一个群的对外快照。界面据此显示群名、成员数与本端是不是群主。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GroupView {
    /// 群标识。
    pub id: GroupId,
    /// 群名。
    pub name: String,
    /// 当前版本。
    pub revision: u64,
    /// 群主身份。
    pub owner: IdentityId,
    /// 成员身份，含群主。
    pub members: Vec<IdentityId>,
}

impl HeldGroup {
    /// 对外快照。
    pub(crate) fn view(&self) -> GroupView {
        GroupView {
            id: self.group.id(),
            name: self.group.name().to_owned(),
            revision: self.group.revision(),
            owner: self.owner.id(),
            members: self.group.conversation().members().copied().collect(),
        }
    }
}
