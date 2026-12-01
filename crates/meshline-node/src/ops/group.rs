// SPDX-License-Identifier: GPL-3.0-or-later
//! 群组：建群、增删成员、改群名、在群里发消息。管理动作一律由群主密钥签名。
//!
//! 授权不是「调用方说自己是谁」，而是「记录上带着群主密钥的签名」：这三种动作都是
//! [`meshline_message::Group`] 签出的 [`GroupRecord`]，签名用的是本端密钥与群主身份比对。不是群主
//! 的一方签不出能通过校验的记录，本地调用会在这里就失败——不等到对端拒收。
//!
//! 每签一条记录，群主就把它连同之前的整串记录广播给成员：记录很小，而「补齐状态」和「跟着走」
//! 用的是同一条路径，成员落后多少条都能追上。

mod key;
mod message;
mod state;
pub(super) mod wire;

use meshline_core::IdentityId;
use meshline_crypto::GroupId;
use meshline_message::{Group, GroupRecord};

use crate::error::NodeError;
use crate::hex;
use crate::node::groups::HeldGroup;
use crate::node::{Node, now_ms};

impl Node {
    /// 建一个群，并把成员逐个加进来。
    ///
    /// 群先建成「只有群主」，再加成员签名——这样成员拿到的记录流就是完整的真相，重放即可重现
    /// 群状态（见 [`meshline_message::Group::replay`]）。
    ///
    /// # Errors
    ///
    /// 某个成员不是联系人、或广播记录时通道发不出去时返回错误。群在本端已经建好，重试不会建出
    /// 第二个群（群标识由群主公钥与群名派生）。
    pub async fn create_group(
        &self,
        name: &str,
        members: Vec<IdentityId>,
    ) -> Result<GroupId, NodeError> {
        let owner = *self.keystore.identity().public();
        let group = Group::create(&owner, name, []);
        let id = group.id();
        let key = meshline_crypto::SenderKey::generate(id, 0)?;
        let mut groups = self.groups.lock().await;
        // 同名同群的标识是派生的，所以「再建一次」不是新建，而是同一个群。绝不覆盖它——那会换掉
        // 版本号与发送链，成员那边会拒绝后面的记录。已经在本地就把它当成「补上这次要加的成员」，
        // 这样广播中途失败（某个成员当时够不着）之后重试能接着走，而不是被 DuplicateGroup 挡住。
        if groups.contains_key(&id) {
            drop(groups);
            // 上一次可能停在半路：成员进了内存名单但没写进盘、成员门没换、链也没发出去。重试要把
            // 这三样都补齐，而不是只看名单里有没有这个人。
            self.publish_group_state(id).await?;
            let mut first_error = None;
            for member in members {
                if !self.is_group_member(id, member).await {
                    if let Err(error) = self.add_group_member(id, member).await {
                        first_error.get_or_insert(error);
                        continue;
                    }
                } else if let Err(error) = self.broadcast_log(id, None).await {
                    first_error.get_or_insert(error);
                }
                if member != self.identity() {
                    if let Err(error) = self.share_chain(id, member).await {
                        first_error.get_or_insert(error);
                    }
                }
            }
            return first_error.map_or(Ok(id), Err);
        }
        groups.insert(
            id,
            HeldGroup {
                group,
                owner,
                anchor: name.to_owned(),
                records: Vec::new(),
                key: Some(key),
                epoch: 0,
            },
        );
        drop(groups);
        self.publish_group_state(id).await?;
        let mut first_error = None;
        for member in members {
            // 一个人够不着不该让后面的人进不来；错误照旧报上去。
            if let Err(error) = self.add_group_member(id, member).await {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(id), Err)
    }

    /// 本端认为这个群此刻有没有这个人。
    pub(crate) async fn is_group_member(&self, id: GroupId, member: IdentityId) -> bool {
        self.groups
            .lock()
            .await
            .get(&id)
            .is_some_and(|held| held.group.conversation().members().any(|m| *m == member))
    }

    /// 把一个人加进群。只有群主签得出这条记录。
    ///
    /// # Errors
    ///
    /// 本端不是群主、群不在本端、或广播时通道发不出去时返回错误。
    pub async fn add_group_member(&self, id: GroupId, member: IdentityId) -> Result<(), NodeError> {
        self.sign_and_apply(id, |group| {
            group.add_member(self.keystore.identity(), member, now_ms())
        })
        .await?;
        self.share_chain(id, member).await
    }

    /// 把一个人从群里移除。
    ///
    /// # Errors
    ///
    /// 本端不是群主、群不在本端、或广播时通道发不出去时返回错误。
    pub async fn remove_group_member(
        &self,
        id: GroupId,
        member: IdentityId,
    ) -> Result<(), NodeError> {
        self.sign_and_apply(id, |group| {
            group.remove_member(self.keystore.identity(), member, now_ms())
        })
        .await
        .map(|_revision| ())
    }

    /// 改群名。
    ///
    /// # Errors
    ///
    /// 本端不是群主、群不在本端、或广播时通道发不出去时返回错误。
    pub async fn rename_group(&self, id: GroupId, name: &str) -> Result<(), NodeError> {
        self.sign_and_apply(id, |group| {
            group.rename(self.keystore.identity(), name, now_ms())
        })
        .await
        .map(|_revision| ())
    }

    /// 本端持有的一个群。
    pub async fn group(&self, id: GroupId) -> Option<crate::node::groups::GroupView> {
        self.groups.lock().await.get(&id).map(HeldGroup::view)
    }

    /// 本端持有的全部群，按群标识排序。
    pub async fn groups(&self) -> Vec<crate::node::groups::GroupView> {
        self.groups
            .lock()
            .await
            .values()
            .map(HeldGroup::view)
            .collect()
    }

    /// 签一条管理记录、应用到本端、然后广播给成员。
    async fn sign_and_apply(
        &self,
        id: GroupId,
        sign: impl FnOnce(&Group) -> Result<GroupRecord, meshline_message::MessageError>,
    ) -> Result<u64, NodeError> {
        let (revision, removed) = {
            let mut groups = self.groups.lock().await;
            let held = groups.get_mut(&id).ok_or_else(|| NodeError::UnknownGroup {
                group: hex::encode(id.as_bytes()),
            })?;
            let record = sign(&held.group)?;
            let removed = match record.op() {
                meshline_message::ManagementOp::Remove(member) => Some(*member),
                meshline_message::ManagementOp::Add(_)
                | meshline_message::ManagementOp::Rename(_) => None,
            };
            held.group.apply(&record, &held.owner)?;
            held.records.push(record);
            (held.group.revision(), removed)
        };
        // 先落盘、先换门，再广播：记录已经在本端应用了，广播失败（某个成员够不着）不能让盘上与
        // 成员门停在改动之前——那会让被移出的人继续通过本端的检查。
        self.publish_group_state(id).await?;
        // 被移出的人也要收到这条记录：他得知道自己已经不在群里，否则会继续往群里发。
        self.broadcast_log(id, removed).await?;
        Ok(revision)
    }
}
